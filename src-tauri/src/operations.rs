use crate::{
    model::{Location, Operation, RenameRule},
    search::normalize,
    store::Engine,
    transfer::{self, Conflict},
    trash,
    undo::{self, Change, Log},
};
use chrono::{Datelike, Timelike};
use image::{imageops::FilterType, GenericImageView, ImageDecoder, ImageFormat};
use regex::RegexBuilder;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Instant, UNIX_EPOCH},
};
use unicode_normalization::UnicodeNormalization;
use uuid::Uuid;
use walkdir::WalkDir;
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

// 앱이 내부에서 쓰는 이름(앱 휴지통, 작업 중인 임시 항목)인지 본다.
fn internal_name(name: &str) -> bool {
    name == trash::FOLDER || name.starts_with(".ed-work-")
}
// 새로 짓는 이름은 두 운영체제에서 모두 쓸 수 있는 것만 허용한다.
pub fn validate_name(name: &str) -> Result<(), String> {
    fits(name)?;
    let lower = name.to_lowercase();
    let stem = lower.split('.').next().unwrap_or("");
    if name.is_empty()
        || name.chars().any(|c| c < ' ' || "<>:\"/\\|?*".contains(c))
        || name.ends_with(['.', ' '])
        || ["con", "prn", "aux", "nul", "conin$", "conout$"].contains(&stem)
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.chars().count() == 4
            && matches!(stem.chars().nth(3), Some('1'..='9' | '¹' | '²' | '³')))
        || internal_name(name)
    {
        return Err("파일명에 사용할 수 없는 문자 또는 예약 이름이 있습니다.".into());
    }
    Ok(())
}
// 두 운영체제 모두 이름 하나에 255자까지 쓸 수 있다.
fn fits(name: &str) -> Result<(), String> {
    if name.encode_utf16().count() > 255 { Err("이름이 너무 깁니다. 확장자까지 255자 안으로 줄여 주세요.".into()) } else { Ok(()) }
}
// 이미 있는 이름에 번호 등을 붙여 만든 이름을 검사한다.
pub(crate) fn derived_name(name: &str) -> Result<(), String> {
    keep_name(name).and_then(|()| fits(name))
}
// 이미 있는 항목의 이름은 운영체제가 받아 준 것이므로 그대로 쓴다. 앱이 내부에서 쓰는 이름만 막는다.
pub(crate) fn keep_name(name: &str) -> Result<(), String> {
    if name.is_empty() || internal_name(name) { Err(format!("앱이 내부에서 쓰는 이름입니다: {name}")) } else { Ok(()) }
}
// 심볼릭 링크는 가리키는 곳이 고른 폴더 밖일 수 있어 다루지 않는다. 어느 항목인지 함께 알린다. action은 ‘복사할’처럼 적는다.
pub(crate) fn link_error(path: &Path, action: &str) -> String {
    let place = path.parent().and_then(Path::file_name).map_or(String::new(), |folder| format!("{}/", folder.to_string_lossy()));
    format!("링크(다른 위치를 가리키는 항목)는 {action} 수 없습니다: {place}{}. 이 항목을 빼고 다시 시도해 주세요.", path.file_name().unwrap_or_default().to_string_lossy())
}
// 기존 파일이나 링크를 덮어쓰지 않도록 검사한다.
pub fn unused(path: &Path) -> Result<(), String> {
    if fs::symlink_metadata(path).is_ok() {
        Err(format!("이미 존재하는 이름입니다: {}", path.display()))
    } else {
        Ok(())
    }
}
// 이름을 확장자(점 포함) 앞에서 나눈다. 폴더 이름은 나누지 않는다.
fn name_parts(path: &Path) -> Option<(String, String)> {
    let name = path.file_name()?.to_string_lossy();
    let extension = path.extension().filter(|_| path.is_file()).map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    Some((name[..name.len() - extension.len()].to_owned(), extension))
}
// 파일 확장자와 폴더 이름을 보존하고 디스크 및 이번 작업의 예약 이름을 모두 확인한다.
pub(crate) fn copy_target(
    source: &Path,
    destination: &Path,
    reserved: &mut HashSet<String>,
) -> Result<PathBuf, String> {
    let (stem, extension) = name_parts(source).ok_or("드라이브 전체는 복사할 수 없습니다.")?;
    keep_name(&format!("{stem}{extension}"))?;
    for number in 0..=99999 {
        let candidate = if number == 0 {
            format!("{stem}{extension}")
        } else {
            format!("{stem} ({number}){extension}")
        };
        let target = destination.join(&candidate);
        if reserved.contains(&normalize(&candidate)) {
            continue;
        }
        match fs::symlink_metadata(&target) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        reserved.insert(normalize(&candidate));
        return Ok(target);
    }
    Err("사용할 수 있는 사본 이름이 없습니다.".into())
}
// 링크와 표기 차이를 풀어 낸 실제 경로. 없는 항목이면 받은 경로를 그대로 쓴다.
pub(crate) fn real(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.into())
}
// 같은 드라이브 안에서 옮긴다. 운영체제의 배타적 이동으로 검사 이후에 생긴 파일도 덮어쓰지 않는다.
pub(crate) fn rename_new(source: &Path, target: &Path) -> std::io::Result<()> {
    // 대소문자나 한글 조합 방식만 바꾸면 자기 자신이 보인다. 그때는 그대로 진행한다.
    if fs::symlink_metadata(target).is_ok() && real(source) != real(target) {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    #[cfg(target_os = "macos")]
    {
        if unsafe { libc::renamex_np(c_path(source)?.as_ptr(), c_path(target)?.as_ptr(), libc::RENAME_EXCL) } == 0 {
            return Ok(());
        }
        let error = std::io::Error::last_os_error();
        // USB 메모리(exFAT·FAT)는 배타적 이동을 지원하지 않는다. 빈자리인지는 위에서 확인했으므로 일반 이동을 쓴다.
        if error.raw_os_error() == Some(libc::ENOTSUP) { fs::rename(source, target) } else { Err(error) }
    }
    #[cfg(target_os = "windows")]
    {
        crate::windows_file_ops::rename(source, target)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        fs::rename(source, target)
    }
}
// 파일을 옮기지 못한 까닭을 사용자가 할 일을 알 수 있는 말로 바꾼다.
pub(crate) fn explain(error: std::io::Error, source: &Path, target: &Path) -> String {
    let name = source.file_name().unwrap_or_default().to_string_lossy();
    // 32·33: Windows에서 다른 프로그램이 파일을 열고 있을 때의 오류 번호
    if cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33)) {
        let user = crate::document::editor(source).map_or(String::new(), |user| format!(" (편집 중: {user})"));
        return format!("다른 프로그램에서 열려 있습니다: {name}{user}. 그 프로그램에서 파일을 닫은 뒤 다시 시도해 주세요.");
    }
    match error.kind() {
        std::io::ErrorKind::AlreadyExists => format!("이미 존재하는 이름입니다: {}", target.display()),
        std::io::ErrorKind::PermissionDenied => format!("권한이 없어 처리하지 못했습니다: {name}. 폴더라면 안에 열려 있는 파일이 있는지도 확인해 주세요."),
        std::io::ErrorKind::NotFound => format!("항목을 찾을 수 없습니다: {name}. 이름이 바뀌었거나 옮겨졌는지 확인해 주세요."),
        std::io::ErrorKind::StorageFull => format!("저장 공간이 부족합니다: {name}. 대상 드라이브를 비운 뒤 다시 시도해 주세요."),
        std::io::ErrorKind::ReadOnlyFilesystem => format!("읽기 전용 드라이브라 바꿀 수 없습니다: {}", target.display()),
        std::io::ErrorKind::InvalidFilename | std::io::ErrorKind::InvalidInput => {
            format!("이 드라이브에서 쓸 수 없는 이름입니다: {}. 이름이 너무 길거나 \\ / : * ? \" < > | 문자가 있는지 확인해 주세요.", target.file_name().unwrap_or_default().to_string_lossy())
        }
        _ => format!("{name}: {error}"),
    }
}
// 기존 파일을 덮어쓰지 않고 옮긴다. Windows에서는 백신이 막 만든 파일을 검사하느라 잠깐 잡고 있을 수 있어, 조금 기다려 다시 해 본다.
pub(crate) fn move_unused(source: &Path, target: &Path) -> Result<(), String> {
    let waits: &[u64] = if cfg!(windows) { &[50, 100, 200, 400] } else { &[] };
    let mut result = rename_new(source, target);
    for wait in waits {
        // 5: 접근 거부, 32·33: 다른 프로그램이 열고 있음
        if !matches!(&result, Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 33))) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(*wait));
        result = rename_new(source, target);
    }
    result.map_err(|error| explain(error, source, target))
}
// 운영체제 함수에 넘길 경로
#[cfg(target_os = "macos")]
fn c_path(path: &Path) -> std::io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    Ok(std::ffi::CString::new(path.as_os_str().as_bytes())?)
}
// macOS는 태그를 담지 못하는 드라이브(USB 메모리 등)에서 파일의 태그를 ‘._이름’ 파일에 적고, 원래 파일을 복사하거나 옮기면 알아서 함께 옮긴다.
// path가 그런 파일이면 원래 파일의 경로를 돌려준다. 원래 파일과 함께 다룰 때는 건너뛰어야 이미 있거나 이미 옮겨진 파일 때문에 멈추지 않는다.
#[cfg(target_os = "macos")]
pub(crate) fn tag_owner(path: &Path, destination: &Path) -> Option<PathBuf> {
    let owner = path.with_file_name(path.file_name()?.to_str()?.strip_prefix("._")?);
    (owner.exists() && !(keeps_tags(path) && keeps_tags(destination))).then_some(owner)
}
#[cfg(not(target_os = "macos"))]
pub(crate) fn tag_owner(_path: &Path, _destination: &Path) -> Option<PathBuf> {
    None
}
// 드라이브가 파일의 태그를 직접 담을 수 있는지 묻는다. 알 수 없으면 담는다고 본다.
#[cfg(target_os = "macos")]
fn keeps_tags(path: &Path) -> bool {
    #[repr(C, packed(4))]
    struct Answer {
        _size: u32,
        volume: libc::vol_capabilities_attr_t,
    }
    let Ok(path) = c_path(path) else { return true };
    let mut question: libc::attrlist = unsafe { std::mem::zeroed() };
    question.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    question.volattr = libc::ATTR_VOL_INFO | libc::ATTR_VOL_CAPABILITIES;
    let mut answer: Answer = unsafe { std::mem::zeroed() };
    let result = unsafe { libc::getattrlist(path.as_ptr(), (&raw mut question).cast(), (&raw mut answer).cast(), std::mem::size_of::<Answer>(), 0) };
    let volume = answer.volume;
    let index = libc::VOL_CAPABILITIES_INTERFACES;
    result != 0 || volume.valid[index] & !volume.capabilities[index] & libc::VOL_CAP_INT_EXTENDED_ATTR == 0
}
// 새 버전은 이어서 고칠 파일이므로 읽기 전용 표시를 풀고, 가장 최근 파일로 보이게 수정한 날짜를 지금으로 바꾼다.
fn freshen(file: &Path) {
    if let Ok(metadata) = fs::metadata(file) {
        let mut permissions = metadata.permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(permissions.mode() | 0o200);
        }
        #[cfg(windows)]
        permissions.set_readonly(false);
        let _ = fs::set_permissions(file, permissions);
    }
    let _ = File::options().write(true).open(file).and_then(|file| file.set_modified(std::time::SystemTime::now()));
}
// 새 자리에 파일을 복사한다. 있던 파일은 덮어쓰지 않고, 수정한 날짜와 속성도 원본과 같게 둔다.
fn copy_file(source: &Path, target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let result = {
        use std::os::windows::ffi::OsStrExt;
        let from: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
        let to: Vec<u16> = target.as_os_str().encode_wide().chain(Some(0)).collect();
        // Let Windows optimize local/SMB copies and preserve metadata, without replacement.
        match unsafe { windows_sys::Win32::Storage::FileSystem::CopyFileW(from.as_ptr(), to.as_ptr(), 1) } {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        }
    };
    #[cfg(not(windows))]
    let result = copy_bytes(source, target);
    result.map_err(|error| explain(error, source, target))
}
// 내용을 옮긴 뒤 날짜·실행 권한·Finder 태그를 붙인다. 태그 등을 붙이지 못하는 드라이브에서도 내용은 온전하므로 실패로 보지 않는다.
#[cfg(not(windows))]
fn copy_bytes(source: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        // 아직 내려받지 않은 iCloud 파일은 읽어야 내려받으므로 복제하지 않는다.
        const NOT_DOWNLOADED: u32 = 0x4000_0000;
        let flags = fs::metadata(source)?.st_flags();
        // 같은 드라이브(APFS)에서는 내용을 다시 쓰지 않고 복제해 큰 파일도 바로 끝난다. 날짜·권한·태그도 함께 온다.
        if flags & NOT_DOWNLOADED == 0 && unsafe { libc::clonefile(c_path(source)?.as_ptr(), c_path(target)?.as_ptr(), 0) } == 0 {
            // Finder에서 잠근 파일은 사본도 잠겨 제자리로 옮길 수 없으므로 사본의 잠금만 푼다.
            let locked = libc::UF_IMMUTABLE | libc::UF_APPEND;
            if flags & locked != 0 {
                unsafe { libc::chflags(c_path(target)?.as_ptr(), flags & !locked) };
            }
            return Ok(());
        }
    }
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new().write(true).create_new(true).open(target)?;
    std::io::copy(&mut input, &mut output)?;
    let metadata = input.metadata()?;
    copy_tags(source, target);
    let _ = output.set_permissions(metadata.permissions());
    let _ = metadata.modified().and_then(|time| output.set_modified(time));
    Ok(())
}
// Finder 태그처럼 파일에 딸린 정보를 붙인다.
#[cfg(not(windows))]
fn copy_tags(_source: &Path, _target: &Path) {
    #[cfg(target_os = "macos")]
    if let (Ok(from), Ok(to)) = (c_path(_source), c_path(_target)) {
        unsafe { libc::copyfile(from.as_ptr(), to.as_ptr(), std::ptr::null_mut(), libc::COPYFILE_XATTR) };
    }
}
// 파일 작업을 하나씩 차례로 실행한다. 중간에 실패해도 실제로 바뀐 만큼은 색인에 반영하고 되돌릴 수 있게 적는다.
pub fn perform(engine: &Arc<Engine>, work: impl FnOnce(&mut Log) -> Result<Value, String>) -> Result<Value, String> {
    let started = Instant::now();
    let _operation = engine.operations.lock().unwrap();
    let acquired = Instant::now();
    let mut log = Log::default();
    let result = work(&mut log);
    let worked = Instant::now();
    let refreshed = if log.touched.is_empty() { Ok(()) } else { engine.refresh(&log.touched) };
    let undoable = !log.changes.is_empty();
    let id = undoable.then(|| engine.history.lock().unwrap().record(log.label.clone(), log.changes, log.contents));
    // 일부만 끝나고 멈췄으면 끝난 부분을 되돌릴 수 있다고 함께 알린다.
    let mut result = result.map_err(crate::file_clipboard::plain_error).map_err(|error| if undoable { format!("{error} · 먼저 끝난 항목은 실행 취소로 되돌릴 수 있습니다.") } else { error })?;
    refreshed?;
    if let Some(object) = result.as_object_mut() {
        // 화면은 이 이름이 있을 때 ‘실행 취소’ 버튼을 보여 주고, 누르면 이 번호의 작업을 되돌린다.
        if let Some(id) = id {
            object.insert("undo".into(), json!(log.label));
            object.insert("undoId".into(), json!(id));
        }
        // 휴지통이 없는 드라이브라 되살릴 수 없게 지워진 항목 수
        if log.lost > 0 {
            object.insert("lost".into(), json!(log.lost));
        }
        object.insert(
            "timings".into(),
            json!({
                "queueMs": (acquired - started).as_secs_f64() * 1000.0,
                "fileMs": (worked - acquired).as_secs_f64() * 1000.0,
                "indexMs": worked.elapsed().as_secs_f64() * 1000.0,
            }),
        );
    }
    Ok(result)
}
// 한 번에 다룰 수 있는 항목 수. 검색 결과 수십만 개를 실수로 한꺼번에 옮기는 일을 막는다.
pub const MAX_ITEMS: usize = 5000;

// 고른 항목 수가 알맞은지 확인한다.
pub(crate) fn check_count(count: usize) -> Result<(), String> {
    match count {
        0 => Err("파일이나 폴더를 선택해 주세요.".into()),
        1..=MAX_ITEMS => Ok(()),
        _ => Err(format!("한 번에 {MAX_ITEMS}개까지 처리할 수 있습니다. 지금 {count}개를 골랐으니 나누어 진행해 주세요.")),
    }
}

// 고른 항목에서 중복과, 이미 고른 폴더 안에 든 항목과, 원래 파일과 함께 고른 태그 파일을 뺀다.
fn outermost(paths: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let selected: Vec<PathBuf> = paths.into_iter().filter(|path| seen.insert(path.clone())).collect();
    let covered = |path: &Path| path.ancestors().skip(1).any(|parent| seen.contains(parent)) || tag_owner(path, path).is_some_and(|owner| seen.contains(&owner));
    selected.iter().filter(|path| !covered(path)).cloned().collect()
}
// 다른 프로그램에서 복사하거나 끌어온 파일을 가져온다. 이름이 겹치면 고른 방법대로 처리한다.
pub fn paste_external(engine: &Arc<Engine>, paths: &[PathBuf], location: &Location, conflict: &Conflict) -> Result<Value, String> {
    check_count(paths.len())?;
    perform(engine, |log| {
        let destination = engine.resolve(location)?;
        if !destination.is_dir() {
            return Err("붙여넣을 폴더를 선택해 주세요.".into());
        }
        let mut sources = vec![];
        for path in paths {
            if fs::symlink_metadata(path).map_err(|error| explain(error, path, path))?.file_type().is_symlink() {
                return Err(link_error(path, "붙여넣을"));
            }
            sources.push(path.canonicalize().map_err(|error| error.to_string())?);
        }
        let sources = outermost(sources);
        log.label = undo::label(&sources, "붙여넣기");
        let mut result = transfer::run(engine, &sources, &destination, false, conflict, log)?;
        result["cut"] = json!(false);
        Ok(result)
    })
}

// 클립보드의 그림이나 글을 폴더에 새 파일로 만든다. 같은 이름이 있으면 번호를 붙인다.
pub fn paste_content(engine: &Arc<Engine>, name: &str, content: &[u8], location: &Location) -> Result<Value, String> {
    perform(engine, |log| {
        let destination = engine.resolve(location)?;
        if !destination.is_dir() {
            return Err("붙여넣을 폴더를 선택해 주세요.".into());
        }
        let staging = tempfile::Builder::new().prefix(".ed-work-").tempdir_in(&destination).map_err(|e| e.to_string())?;
        let output = staging.path().join(name);
        fs::write(&output, content).map_err(|e| e.to_string())?;
        let target = copy_target(&output, &destination, &mut HashSet::new())?;
        move_unused(&output, &target)?;
        let name = target.file_name().unwrap().to_string_lossy().into_owned();
        log.label = undo::label(std::slice::from_ref(&target), "붙여넣기");
        log.add(Change::Created(target));
        Ok(json!({"count":1, "names":[name], "cut":false, "created":true}))
    })
}

// 선택한 파일을 저장 창에서 고른 경로에 사본으로 저장한다.
pub fn save_copy(engine: &Engine, location: &Location, destination: &Path) -> Result<(), String> {
    let source = engine.resolve(location)?;
    if !source.is_file() {
        return Err("사본으로 저장할 파일을 골라 주세요.".into());
    }
    transfer::save(engine, destination, |output| copy_file(&source, output))
}
// 심볼릭 링크 없이 파일 또는 디렉터리 트리를 복사한다.
pub(crate) fn copy_node(source: &Path, target: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        crate::windows_file_ops::transfer(&[(source.into(), target.into())], false)
    }
    #[cfg(not(windows))]
    {
        let failed = |error| explain(error, source, target);
        let kind = fs::symlink_metadata(source).map_err(failed)?.file_type();
        if kind.is_symlink() {
            return Err(link_error(source, "복사할"));
        }
        if kind.is_file() {
            return copy_file(source, target);
        }
        if !kind.is_dir() {
            return Err(format!("일반 파일과 폴더만 처리할 수 있습니다: {}", source.display()));
        }
        fs::create_dir(target).map_err(failed)?;
        for item in fs::read_dir(source).map_err(failed)? {
            let item = item.map_err(failed)?;
            if tag_owner(&item.path(), target).is_none() {
                copy_node(&item.path(), &target.join(item.file_name()))?;
            }
        }
        // 안의 항목을 넣느라 바뀐 날짜를 원본 폴더와 같게 돌린다. 쓰기 금지 폴더는 옮길 수 없으므로 권한은 따라 하지 않는다.
        copy_tags(source, target);
        let _ = fs::metadata(source).and_then(|metadata| metadata.modified()).and_then(|time| File::open(target)?.set_modified(time));
        Ok(())
    }
}

// 등록된 루트·탐색 위치(드라이브·홈)와 그 상위 항목을 보호한다.
pub(crate) fn protect(engine: &Engine, paths: &[PathBuf]) -> Result<(), String> {
    let kept: Vec<PathBuf> = engine.roots().into_iter().chain(crate::volumes::places()).map(|root| root.absolute_path.into()).collect();
    if paths.iter().any(|path| kept.iter().any(|root| root.starts_with(path))) {
        return Err("연결 폴더 자체와 다른 연결 폴더의 상위 항목은 변경할 수 없습니다.".into());
    }
    Ok(())
}
// 이름 변경 규칙을 미리 계산하고 중복을 검사한다.
pub fn rename_names(sources: &[PathBuf], rule: &RenameRule) -> Result<Vec<String>, String> {
    if rule.find.len() > 512
        || rule.replace.len() > 240
        || rule.start > 1_000_000
        || !(1..=8).contains(&rule.padding)
    {
        return Err("이름 변경 규칙이 올바르지 않습니다.".into());
    }
    let pattern = if rule.find.is_empty() {
        None
    } else {
        Some(
            RegexBuilder::new(&if rule.regex {
                rule.find.clone()
            } else {
                regex::escape(&rule.find)
            })
            .case_insensitive(!rule.case_sensitive)
            .size_limit(4_000_000)
            .build()
            .map_err(|e| format!("정규식 오류: {e}"))?,
        )
    };
    let mut names = vec![];
    let mut unique = HashSet::new();
    for (i, source) in sources.iter().enumerate() {
        let name = source.file_name().unwrap().to_string_lossy();
        let dot = if source.is_file() && rule.preserve_extension {
            name.rfind('.').filter(|i| *i > 0)
        } else {
            None
        };
        let (stem, extension) = dot.map_or((name.as_ref(), ""), |i| name.split_at(i));
        let replaced = pattern.as_ref().map_or_else(
            || stem.to_string(),
            |p| {
                if rule.regex {
                    p.replace_all(stem, rule.replace.as_str()).to_string()
                } else {
                    p.replace_all(stem, regex::NoExpand(&rule.replace))
                        .to_string()
                }
            },
        );
        let sequence = if rule.number {
            format!("{:0width$}", rule.start + i, width = rule.padding)
        } else {
            String::new()
        };
        let name = format!(
            "{}{replaced}{}{sequence}{extension}",
            rule.prefix, rule.suffix
        );
        validate_name(&name).map_err(|error| format!("{name}: {error}"))?;
        if !unique.insert(normalize(&name)) {
            return Err(format!("변경 후 이름이 중복됩니다: {name}"));
        }
        names.push(name);
    }
    Ok(names)
}
// 목록으로 받은 새 이름이 고른 항목과 하나씩 짝이 맞고 겹치지 않는지 확인한다.
fn listed_names(sources: &[PathBuf], names: &[String]) -> Result<Vec<String>, String> {
    if names.len() != sources.len() {
        return Err(format!("고른 항목은 {}개인데 새 이름은 {}개입니다.", sources.len(), names.len()));
    }
    let mut unique = HashSet::new();
    for name in names {
        validate_name(name).map_err(|error| format!("{name}: {error}"))?;
        if !unique.insert(normalize(name)) {
            return Err(format!("변경 후 이름이 중복됩니다: {name}"));
        }
    }
    Ok(names.to_vec())
}
// 목록에 적은 폴더를 한 번에 만든다. ‘상위/하위’는 차례로 만들고 이미 있는 폴더는 그대로 둔다.
fn make_folders(destination: &Path, names: &[String], log: &mut Log) -> Result<Value, String> {
    if names.is_empty() || names.len() > 1000 {
        return Err("만들 폴더를 1~1,000개 적어 주세요.".into());
    }
    // 하나라도 만들 수 없으면 시작하기 전에 알린다.
    let mut paths: Vec<PathBuf> = vec![];
    let mut seen = HashSet::new();
    for name in names {
        let mut path = destination.to_path_buf();
        for part in name.split('/') {
            validate_name(part).map_err(|error| format!("{name}: {error}"))?;
            path.push(part);
            if fs::symlink_metadata(&path).is_ok_and(|metadata| !metadata.is_dir()) {
                return Err(format!("{name}: 같은 이름의 파일이 이미 있습니다."));
            }
            if seen.insert(path.clone()) {
                paths.push(path.clone());
            }
        }
    }
    let mut created = vec![];
    let result = paths.iter().filter(|path| !path.is_dir()).try_for_each(|path| {
        fs::create_dir(path).map_err(|error| explain(error, path, path))?;
        log.add(Change::Folder(path.clone()));
        created.push(path.clone());
        Ok::<_, String>(())
    });
    log.label = undo::label(&created, "폴더 만들기");
    result?;
    // 화면에서 고를 수 있게 지금 폴더 바로 아래에 만든 이름을 돌려준다.
    let top: Vec<_> = created.iter().filter(|path| path.parent() == Some(destination)).map(|path| path.file_name().unwrap().to_string_lossy()).collect();
    Ok(json!({"count":created.len(), "existing":paths.len() - created.len(), "names":top}))
}
// 옮기다 멈춘 까닭과 지금 상태
pub(crate) struct Stuck {
    pub error: String,
    // 제자리로 돌리지 못해 옮겨진 채 남은 항목: (원래 자리, 지금 자리)
    pub moved: Vec<(PathBuf, PathBuf)>,
    // 다른 드라이브라 이름 바꾸기로는 옮길 수 없다. 이때는 아무것도 바뀌지 않았다. Windows에서만 쓴다.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub far: bool,
}
impl From<String> for Stuck {
    fn from(error: String) -> Self {
        Self { error, moved: vec![], far: false }
    }
}
// 이름을 맞바꾸는 동안 한 항목이 잠시 쓰는 이름. 도중에 멈춰도 무슨 파일인지 알 수 있게 원래 이름을 남긴다.
fn aside(source: &Path) -> PathBuf {
    let (stem, extension) = name_parts(source).unwrap_or_default();
    let stem: String = stem.chars().take(120).collect();
    source.with_file_name(format!("{stem} (이름 바꾸는 중 {:.8}){extension}", Uuid::new_v4().simple()))
}
// 여러 항목을 한꺼번에 옮기거나 이름을 바꾼다. 하나라도 실패하면 모두 제자리로 돌린다.
// 빈자리부터 바로 옮기므로 도중에 전원이나 네트워크가 끊겨도 파일은 원래 이름이나 새 이름으로 남는다.
pub(crate) fn relocate(pairs: &[(PathBuf, PathBuf)]) -> Result<(), Stuck> {
    let owners: HashMap<PathBuf, usize> = pairs.iter().enumerate().map(|(number, (source, _))| (real(source), number)).collect();
    // 항목마다, 옮길 자리에 지금 있어서 먼저 비켜 줘야 하는 다른 항목
    let mut blockers = vec![];
    for (number, (_, target)) in pairs.iter().enumerate() {
        blockers.push(match unused(target) {
            Ok(()) => None,
            Err(error) => match owners.get(&real(target)) {
                Some(other) => Some(*other).filter(|other| *other != number),
                None => return Err(error.into()),
            },
        });
        if let Some(parent) = target.parent() {
            // 되돌릴 때 원래 폴더가 없어졌으면 다시 만든다.
            fs::create_dir_all(parent).map_err(|error| format!("원래 폴더를 만들지 못했습니다: {}. 드라이브나 네트워크가 연결되어 있는지 확인해 주세요. ({error})", parent.display()))?;
        }
    }
    // 옮길 차례: (항목 번호, 옮길 자리)
    let mut steps = vec![];
    let mut waiting = vec![true; pairs.len()];
    for first in 0..pairs.len() {
        let mut chain = vec![];
        let mut next = Some(first);
        while let Some(number) = next.filter(|number| waiting[*number]) {
            waiting[number] = false;
            chain.push(number);
            next = blockers[number];
        }
        // 따라가다 처음으로 돌아오면 서로 맞바꾸는 묶음이다. 첫 항목만 잠시 비켜 둔다.
        if chain.len() > 1 && next == Some(first) {
            steps.push((first, aside(&pairs[first].0)));
        }
        steps.extend(chain.into_iter().rev().map(|number| (number, pairs[number].1.clone())));
    }
    let mut now: Vec<PathBuf> = pairs.iter().map(|(source, _)| source.clone()).collect();
    // 지나온 자리. 실패하면 거꾸로 따라간다.
    let mut trail: Vec<(usize, PathBuf)> = vec![];
    for (number, target) in steps {
        if let Err(error) = rename_new(&now[number], &target) {
            let far = pairs.len() == 1 && error.kind() == std::io::ErrorKind::CrossesDevices;
            let mut error = explain(error, &now[number], &target);
            for (number, back) in trail.into_iter().rev() {
                if rename_new(&now[number], &back).is_ok() {
                    now[number] = back;
                }
            }
            let moved: Vec<_> = pairs.iter().zip(now).filter(|((source, _), now)| source != now).map(|((source, _), now)| (source.clone(), now)).collect();
            if !moved.is_empty() {
                error += &format!(" 먼저 바꾼 {}개는 제자리로 돌리지 못했습니다.", moved.len());
            }
            return Err(Stuck { error, moved, far });
        }
        trail.push((number, std::mem::replace(&mut now[number], target)));
    }
    Ok(())
}
// ZIP에 적을 수정한 날짜. ZIP은 현지 시각을 1980~2107년 사이에서만 적을 수 있다.
fn zip_time(metadata: &fs::Metadata) -> zip::DateTime {
    let Ok(time) = metadata.modified().map(chrono::DateTime::<chrono::Local>::from) else { return zip::DateTime::default() };
    let year = time.year().clamp(0, i32::from(u16::MAX)) as u16;
    zip::DateTime::from_date_and_time(year, time.month() as u8, time.day() as u8, time.hour() as u8, time.minute() as u8, time.second() as u8).unwrap_or_default()
}
// ZIP을 생성하면서 링크와 특수 파일을 거부한다. 여러 폴더에서 고른 항목의 이름이 겹치면 번호를 붙인다.
// 받는 사람의 Windows에서 글자가 풀어져 보이지 않게 한글은 모아 쓴 이름으로 적는다.
pub(crate) fn zip_sources(sources: &[PathBuf], output: &Path) -> Result<(), String> {
    let mut writer = ZipWriter::new(File::create(output).map_err(|e| e.to_string())?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut names = HashSet::new();
    let mut tops = HashSet::new();
    for source in sources {
        let (stem, extension) = name_parts(source).ok_or("원본 경로가 올바르지 않습니다.")?;
        let mut top = format!("{stem}{extension}");
        let mut number = 1;
        while !tops.insert(normalize(&top)) {
            top = format!("{stem} ({number}){extension}");
            number += 1;
        }
        for item in WalkDir::new(source)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| {
                !e.path().components().any(|p| {
                    p.as_os_str() == ".every-directory-trash"
                        || p.as_os_str().to_string_lossy().starts_with(".ed-work-")
                })
            })
        {
            let item = item.map_err(|e| e.to_string())?;
            if item.file_type().is_symlink() {
                return Err(link_error(item.path(), "압축할"));
            }
            if item.file_name() == ".every-directory-trash" || tag_owner(item.path(), item.path()).is_some() {
                continue;
            }
            let inside = item.path().strip_prefix(source).unwrap().to_string_lossy().replace('\\', "/");
            let name: String = if inside.is_empty() { top.clone() } else { format!("{top}/{inside}") }.nfc().collect();
            if !names.insert(name.to_lowercase()) {
                return Err(format!("압축할 이름이 중복됩니다: {name}"));
            }
            let metadata = item.metadata().map_err(|e| e.to_string())?;
            let options = options.last_modified_time(zip_time(&metadata)).large_file(metadata.len() >= u64::from(u32::MAX));
            if item.file_type().is_dir() {
                writer
                    .add_directory(format!("{name}/"), options)
                    .map_err(|e| e.to_string())?;
            } else if item.file_type().is_file() {
                writer
                    .start_file(name, options)
                    .map_err(|e| e.to_string())?;
                std::io::copy(
                    &mut File::open(item.path()).map_err(|e| e.to_string())?,
                    &mut writer,
                )
                .map_err(|e| e.to_string())?;
            } else {
                return Err("일반 파일만 압축할 수 있습니다.".into());
            }
        }
    }
    writer.finish().map_err(|e| e.to_string())?;
    Ok(())
}
// 경로 탈출·링크·과도한 압축 해제를 제한한다.
fn unzip(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir(destination).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(File::open(source).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    if archive.len() > 10000 {
        return Err("ZIP 항목 수가 10,000개를 초과합니다.".into());
    }
    let mut bytes = 0u64;
    let mut names = HashSet::new();
    for i in 0..archive.len() {
        let mut item = archive.by_index(i).map_err(|e| e.to_string())?;
        let relative = PathBuf::from(crate::document::zip_name(&item));
        if item.unix_mode().is_some_and(|m| m & 0o170000 == 0o120000) {
            return Err("ZIP에 허용하지 않는 링크가 있습니다.".into());
        }
        for part in relative.components() {
            match part {
                std::path::Component::Normal(s) => validate_name(&s.to_string_lossy()).map_err(|error| format!("{}: {error}", relative.display()))?,
                _ => return Err("ZIP에 폴더 밖을 가리키는 경로가 있습니다.".into()),
            }
        }
        if !names.insert(
            relative
                .to_string_lossy()
                .trim_end_matches('/')
                .to_lowercase(),
        ) {
            return Err("ZIP 항목 이름이 중복됩니다.".into());
        }
        bytes = bytes.checked_add(item.size()).ok_or("ZIP 크기 한도 초과")?;
        if bytes > 500_000_000 {
            return Err("압축 해제 크기는 500MB까지 지원합니다.".into());
        }
        let target = destination.join(relative);
        if item.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else {
            fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut out = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&target)
                .map_err(|e| e.to_string())?;
            let expected = item.size();
            let copied = std::io::copy(&mut item.by_ref().take(expected + 1), &mut out)
                .map_err(|e| e.to_string())?;
            if copied != expected {
                return Err("ZIP 항목 크기가 올바르지 않습니다.".into());
            }
            // 버전을 최신순으로 볼 수 있게 ZIP에 적힌 수정한 날짜를 되살린다. 날짜를 적지 않은 ZIP은 1980년으로 나온다.
            let time = item.last_modified().filter(|time| time.year() > 1980).and_then(|time| {
                let day = chrono::NaiveDate::from_ymd_opt(time.year().into(), time.month().into(), time.day().into())?;
                day.and_hms_opt(time.hour().into(), time.minute().into(), time.second().into())?.and_local_timezone(chrono::Local).earliest()
            });
            if let Some(time) = time {
                let _ = out.set_modified(time.into());
            }
        }
    }
    Ok(())
}
// 이미지 크기와 형식을 바꾼 사본을 새 폴더에 저장한다.
fn resize(
    sources: &[PathBuf],
    destination: &Path,
    name: &str,
    options: &crate::model::ImageOptions,
) -> Result<Value, String> {
    if sources.is_empty()
        || sources.len() > 50
        || options.width == 0
        || options.height == 0
        || options.width > 8192
        || options.height > 8192
        || u64::from(options.width) * u64::from(options.height) > 40_000_000
        || !["inside", "cover", "fill"].contains(&options.fit.as_str())
    {
        return Err("이미지 크기 또는 처리 개수가 올바르지 않습니다.".into());
    }
    let format = match options.format.as_str() {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::WebP,
        _ => return Err("지원하지 않는 출력 형식입니다.".into()),
    };
    let target = destination.join(name);
    unused(&target)?;
    let staging = tempfile::Builder::new()
        .prefix(".ed-work-")
        .tempdir_in(destination)
        .map_err(|e| e.to_string())?;
    let output = staging.path().join("result");
    fs::create_dir(&output).map_err(|e| e.to_string())?;
    let mut names = HashSet::new();
    let mut results = vec![];
    for source in sources {
        if fs::metadata(source).map_err(|e| e.to_string())?.len() > 50_000_000 {
            return Err("이미지는 파일당 50MB까지 지원합니다.".into());
        }
        let named = |error: image::ImageError| format!("읽을 수 없는 이미지입니다: {} ({error})", source.file_name().unwrap_or_default().to_string_lossy());
        let mut decoder = image::ImageReader::open(source)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .into_decoder()
            .map_err(named)?;
        let (w, h) = decoder.dimensions();
        if u64::from(w) * u64::from(h) > 40_000_000 {
            return Err("이미지는 4천만 화소까지 지원합니다.".into());
        }
        // 휴대폰 사진은 눕혀 저장하고 돌릴 방향만 따로 적는다. 새 파일에는 그 정보가 없으므로 미리 바로 세운다.
        let orientation = decoder.orientation().map_err(named)?;
        let mut image = image::DynamicImage::from_decoder(decoder).map_err(named)?;
        image.apply_orientation(orientation);
        let (w, h) = image.dimensions();
        let (width, height) = if options.enlarge {
            (options.width, options.height)
        } else {
            (options.width.min(w), options.height.min(h))
        };
        let image = match options.fit.as_str() {
            "fill" => image.resize_exact(width, height, FilterType::Lanczos3),
            "cover" => image.resize_to_fill(width, height, FilterType::Lanczos3),
            _ => image.resize(width, height, FilterType::Lanczos3),
        };
        let filename = format!(
            "{}.{}",
            source.file_stem().unwrap().to_string_lossy(),
            options.format
        );
        keep_name(&filename)?;
        if !names.insert(normalize(&filename)) {
            return Err(format!("변환 후 파일 이름이 중복됩니다: {filename}"));
        }
        let (width, height) = image.dimensions();
        let image = if format == ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(image.to_rgb8())
        } else {
            image
        };
        image
            .save_with_format(output.join(&filename), format)
            .map_err(|e| e.to_string())?;
        results.push(json!({"name":filename,"width":width,"height":height}));
    }
    move_unused(&output, &target)?;
    Ok(json!({"count":results.len(),"files":results,"directory":target}))
}
// 폴더 속성은 인덱스에서 즉시 계산하고 파일 해시는 요청할 때만 읽는다.
fn properties(engine: &Engine, request: &Operation) -> Result<Value, String> {
    check_count(request.entries.len())?;
    let sources = request
        .entries
        .iter()
        .map(|location| engine.resolve(location))
        .collect::<Result<Vec<_>, _>>()?;
    if request.action == "hash" && (sources.len() != 1 || !sources[0].is_file()) {
        return Err("해시를 계산할 파일 하나를 선택해 주세요.".into());
    }
    // 다른 선택 항목 안에 든 항목은 두 번 세지 않는다.
    let counted: HashSet<PathBuf> = outermost(sources.iter().cloned()).into_iter().collect();
    let (mut files, mut directories, mut bytes, mut modified) = (0usize, 0usize, 0u64, 0);
    let mut folders = vec![];
    for (location, source) in request.entries.iter().zip(&sources) {
        let metadata = fs::metadata(source).map_err(|e| e.to_string())?;
        modified = modified.max(
            metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |time| time.as_millis() as u64),
        );
        if !counted.contains(source) {
            continue;
        }
        if metadata.is_dir() {
            directories += 1;
            folders.push((location, source));
        } else {
            files += 1;
            bytes = bytes.saturating_add(metadata.len());
        }
    }
    if !folders.is_empty() {
        engine.wait_ready()?;
    }
    let mut indexed_at: Option<u64> = None;
    let mut partial = false;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    for (location, source) in folders {
        let store = engine.store.lock().unwrap();
        // 색인한 폴더는 저장된 정보로 바로 센다.
        if let Some(table) = store.index.table(&location.root_id).filter(|table| table.folder_id(&location.path).is_some()) {
            let inside = table.inside(&[&location.path]);
            for record in table.records.iter().filter(|record| inside[record.folder as usize]) {
                if record.directory() {
                    directories += 1;
                } else {
                    files += 1;
                    bytes = bytes.saturating_add(record.size);
                }
            }
            indexed_at = Some(indexed_at.map_or(table.root.last_indexed, |time| time.min(table.root.last_indexed)));
            continue;
        }
        drop(store);
        // 색인에 없는 폴더(드라이브·방금 만든 폴더·제외 폴더)는 디스크에서 센다. 너무 크면 10초까지만 센다.
        for item in walkdir::WalkDir::new(source).min_depth(1).into_iter().flatten() {
            if std::time::Instant::now() > deadline {
                partial = true;
                break;
            }
            if item.file_type().is_dir() {
                directories += 1;
            } else if item.file_type().is_file() {
                files += 1;
                bytes = bytes.saturating_add(item.metadata().map_or(0, |metadata| metadata.len()));
            }
        }
    }
    let hash = if request.action == "hash" {
        let mut input = File::open(&sources[0]).map_err(|e| e.to_string())?;
        let mut digest = Sha256::new();
        let mut buffer = [0; 65536];
        loop {
            let count = input.read(&mut buffer).map_err(|e| e.to_string())?;
            if count == 0 {
                break;
            }
            digest.update(&buffer[..count]);
        }
        Some(format!("{:x}", digest.finalize()))
    } else {
        None
    };
    // 파일 하나를 볼 때는 지금 편집 중인 사람도 알려 준다.
    let editor = (sources.len() == 1 && sources[0].is_file()).then(|| crate::document::editor(&sources[0])).flatten();
    Ok(
        json!({"path":crate::file_clipboard::path_text(&sources[0]),"files":files,"directories":directories,"bytes":bytes,"modified":modified,"sha256":hash,"cached":indexed_at.is_some(),"indexedAt":indexed_at,"partial":partial,"editor":editor}),
    )
}

// 셸 문자열 없이 운영체제의 기본 앱 또는 탐색기를 실행한다.
pub(crate) fn native_open(path: &Path, reveal: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("/usr/bin/open");
        if reveal {
            command.arg("-R");
        }
        command.arg(path);
        check_opener(&mut command)?;
    }
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::{
            System::Com::{
                CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
                COINIT_DISABLE_OLE1DDE,
            },
            UI::{
                Shell::{SHOpenFolderAndSelectItems, SHParseDisplayName, ShellExecuteW},
                WindowsAndMessaging::SW_SHOWNORMAL,
            },
        };
        let display = crate::file_clipboard::path_text(path);
        let file: Vec<u16> = display.encode_utf16().chain(Some(0)).collect();
        let initialized = unsafe {
            CoInitializeEx(
                std::ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        // 이미 초기화된 스레드도 사용할 수 있지만 성공한 초기화만 정리한다.
        if initialized < 0 && initialized != 0x80010106u32 as i32 {
            return Err(format!(
                "파일 실행 환경을 초기화하지 못했습니다: {initialized:#x}"
            ));
        }
        let result = if reveal && !path.is_dir() {
            // 명령행의 쉼표·따옴표 해석 없이 실제 파일을 선택한 탐색기를 연다.
            let mut item = std::ptr::null_mut();
            let parsed = unsafe {
                SHParseDisplayName(
                    file.as_ptr(),
                    std::ptr::null_mut(),
                    &mut item,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if parsed < 0 {
                Err(format!("탐색기 경로를 읽지 못했습니다: {parsed:#x}"))
            } else {
                let opened = unsafe { SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0) };
                unsafe {
                    CoTaskMemFree(item.cast());
                }
                if opened < 0 {
                    Err(format!("파일 위치를 열지 못했습니다: {opened:#x}"))
                } else {
                    Ok(())
                }
            }
        } else {
            let verb: Vec<u16> = "open\0".encode_utf16().collect();
            let opened = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    verb.as_ptr(),
                    file.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                )
            } as isize;
            if opened <= 32 {
                Err(format!("기본 앱 또는 폴더를 열지 못했습니다 (Windows 오류 {opened}). 파일 연결과 접근 권한을 확인해 주세요."))
            } else {
                Ok(())
            }
        };
        if initialized >= 0 {
            unsafe {
                CoUninitialize();
            }
        }
        result?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        check_opener(Command::new("xdg-open").arg(if reveal {
            path.parent().unwrap_or(path)
        } else {
            path
        }))?;
    }
    Ok(())
}
// 앱 정보의 프로젝트·의존성 원본 링크만 브라우저에서 연다.
pub fn open_external_link(value: &str) -> Result<(), String> {
    let url = tauri::Url::parse(value).map_err(|_| "올바른 링크가 아닙니다.")?;
    if url.scheme() != "https"
        || !matches!(
            url.host_str(),
            Some("github.com" | "crates.io" | "registry.npmjs.org")
        )
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("허용되지 않은 외부 링크입니다.".into());
    }
    native_open(Path::new(url.as_str()), false)
}

// 기본 앱 전달 명령의 종료 상태와 오류 메시지를 확인한다.
#[cfg(not(target_os = "windows"))]
fn check_opener(command: &mut Command) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|e| format!("기본 앱을 실행하지 못했습니다: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let detail = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(format!(
        "기본 앱으로 열지 못했습니다. {}",
        if detail.is_empty() {
            "파일 연결과 접근 권한을 확인해 주세요.".to_owned()
        } else {
            detail.chars().take(500).collect()
        }
    ))
}
// 검증된 연결 폴더 안에서 파일 작업을 직렬 실행한다.
pub fn operate(engine: &Arc<Engine>, request: Operation) -> Result<Value, String> {
    if ["properties", "hash"].contains(&request.action.as_str()) {
        return properties(engine, &request);
    }
    if request.action == "terminal" {
        let path = engine.resolve(
            request
                .destination
                .as_ref()
                .ok_or("폴더를 선택해 주세요.")?,
        )?;
        if !path.is_dir() {
            return Err("터미널은 폴더에서 열 수 있습니다.".into());
        }
        #[cfg(target_os = "macos")]
        check_opener(
            Command::new("/usr/bin/open")
                .args(["-a", "Terminal"])
                .arg(&path),
        )?;
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            Command::new("powershell.exe")
                .args(["-NoLogo", "-NoProfile", "-NoExit", "-Command"])
                .arg(windows_terminal_script(&path))
                .creation_flags(0x00000010)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Command::new("x-terminal-emulator")
                .current_dir(&path)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        return Ok(json!({"count":1}));
    }
    // 읽기 전용 실행은 긴 복사나 인덱스 갱신의 작업 잠금을 기다리지 않는다.
    if ["open", "reveal"].contains(&request.action.as_str()) {
        if request.entries.len() != 1 {
            return Err("항목 하나를 선택해 주세요.".into());
        }
        let path = engine.resolve(&request.entries[0])?;
        native_open(&path, request.action == "reveal")?;
        #[cfg(feature = "smoke-test")]
        if request.action == "open" {
            let filename = engine.data.join("native-opens.json");
            let mut opened: Vec<Value> = fs::read(&filename)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            opened.push(json!({"path":path,"accepted":true}));
            fs::write(
                filename,
                serde_json::to_vec_pretty(&opened).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
        return Ok(json!({"count":1}));
    }
    perform(engine, |log| change(engine, &request, log))
}

// 파일을 바꾸는 작업을 실행하고, 무엇이 바뀌었는지 log에 적는다.
fn change(engine: &Engine, request: &Operation, log: &mut Log) -> Result<Value, String> {
    let action = request.action.as_str();
    if ["undo", "redo"].contains(&action) {
        return undo::run(engine, action == "undo", request.undo_id, log);
    }
    if ["skipUndo", "skipRedo"].contains(&action) {
        return undo::skip(engine, action == "skipUndo", request.undo_id);
    }
    if action == "restore" {
        let kept = trash::find(engine, request.trash_id.as_deref().ok_or("복구 항목을 선택해 주세요.")?)?;
        trash::restore(&kept)?;
        log.label = undo::label(std::slice::from_ref(&kept.original), "복원");
        log.add(Change::Created(kept.original));
        return Ok(json!({"count":1}));
    }
    if !["mkdir", "mkdirs", "mkfile"].contains(&action) {
        check_count(request.entries.len())?;
    }
    let sources = outermost(request.entries.iter().map(|location| engine.resolve(location)).collect::<Result<Vec<_>, _>>()?);
    if ["move", "trash", "rename", "batchRename", "duplicate", "nextVersion"].contains(&action) {
        protect(engine, &sources)?;
    }
    if ["duplicate", "nextVersion"].contains(&action) {
        let version = action == "nextVersion";
        log.label = undo::label(&sources, if version { "새 버전 만들기" } else { "사본 만들기" });
        let mut names = vec![];
        for source in &sources {
            let parent = source.parent().ok_or("상위 폴더가 없습니다.")?;
            let target = if version {
                parent.join(crate::versions::next_name(source, chrono::Local::now().date_naive())?)
            } else {
                duplicate_target(source, parent)?
            };
            let staging = tempfile::Builder::new().prefix(".ed-work-").tempdir_in(parent).map_err(|e| e.to_string())?;
            let output = staging.path().join("result");
            copy_node(source, &output)?;
            if version && output.is_file() {
                freshen(&output);
            }
            move_unused(&output, &target)?;
            names.push(target.file_name().unwrap().to_string_lossy().to_string());
            log.add(Change::Created(target));
        }
        return Ok(json!({"count":names.len(), "names":names}));
    }
    if action == "trash" {
        log.label = undo::label(&sources, "삭제");
        // 탐색 전용 위치에는 앱 휴지통 폴더를 만들지 않고 운영체제 휴지통(Windows 휴지통·macOS 휴지통)으로 보낸다.
        if request.entries.iter().all(|location| location.root_id.starts_with(crate::volumes::PLACE_PREFIX)) {
            let (kept, result) = trash::put_system(&sources);
            kept.into_iter().for_each(|kept| log.add(Change::Trashed(kept)));
            return result.map(|()| json!({"count":sources.len(),"records":[]}));
        }
        let mut records = vec![];
        for source in &sources {
            let kept = trash::put(engine, source)?;
            records.extend(kept.item.clone());
            log.add(Change::Trashed(kept));
        }
        return Ok(json!({"count":sources.len(),"records":records}));
    }
    if ["rename", "batchRename"].contains(&action) {
        let names = if action == "rename" {
            if sources.len() != 1 {
                return Err("이름을 바꿀 항목 하나를 선택해 주세요.".into());
            }
            vec![request.name.clone().ok_or("새 이름을 입력해 주세요.")?]
        } else if request.names.is_empty() {
            rename_names(&sources, request.rule.as_ref().ok_or("이름 변경 규칙이 없습니다.")?)?
        } else {
            listed_names(&sources, &request.names)?
        };
        for name in &names {
            validate_name(name)?;
        }
        let pairs: Vec<_> = sources.iter().zip(&names).map(|(source, name)| (source.clone(), source.with_file_name(name))).filter(|(source, target)| source != target).collect();
        log.label = undo::label(&sources, "이름 변경");
        if let Err(stuck) = relocate(&pairs) {
            // 끊긴 네트워크처럼 제자리로 돌리지도 못했으면, 실제로 바뀐 항목을 적어 나중에 되돌릴 수 있게 한다.
            if !stuck.moved.is_empty() {
                log.add(Change::Moved(stuck.moved));
            }
            return Err(stuck.error);
        }
        if !pairs.is_empty() {
            log.add(Change::Moved(pairs));
        }
        return Ok(json!({"count":sources.len(),"names":names}));
    }
    let destination = engine.resolve(request.destination.as_ref().ok_or("대상 폴더를 선택해 주세요.")?)?;
    if !destination.is_dir() {
        return Err("대상은 폴더여야 합니다.".into());
    }
    if ["copy", "move"].contains(&action) {
        let moving = action == "move";
        log.label = undo::label(&sources, if moving { "이동" } else { "복사" });
        return transfer::run(engine, &sources, &destination, moving, &request.conflict, log);
    }
    if action == "mkdirs" {
        return make_folders(&destination, &request.names, log);
    }
    if !["mkdir", "mkfile", "zip", "unzip", "resizeImages"].contains(&action) {
        return Err("지원하지 않는 파일 작업입니다.".into());
    }
    let name = request.name.as_deref().ok_or("이름을 입력해 주세요.")?;
    validate_name(name)?;
    let target = destination.join(name);
    unused(&target)?;
    if sources.iter().any(|source| target.starts_with(source)) {
        return Err("원본 내부에 결과를 만들 수 없습니다.".into());
    }
    let mut result = json!({"count":sources.len().max(1)});
    let kind = match action {
        "mkdir" => {
            fs::create_dir(&target).map_err(|error| explain(error, &target, &target))?;
            "폴더 만들기"
        }
        "mkfile" => {
            OpenOptions::new().write(true).create_new(true).open(&target).map_err(|error| explain(error, &target, &target))?;
            "파일 만들기"
        }
        "resizeImages" => {
            result = resize(&sources, &destination, name, request.image.as_ref().ok_or("이미지 옵션이 없습니다.")?)?;
            "이미지 변환"
        }
        _ => {
            let staging = tempfile::Builder::new().prefix(".ed-work-").tempdir_in(&destination).map_err(|e| e.to_string())?;
            let output = staging.path().join("result");
            if action == "zip" {
                if !name.to_lowercase().ends_with(".zip") {
                    return Err("압축 파일 이름은 .zip으로 끝나야 합니다.".into());
                }
                zip_sources(&sources, &output)?;
            } else {
                if sources.len() != 1 {
                    return Err("ZIP 파일 하나를 선택해 주세요.".into());
                }
                unzip(&sources[0], &output)?;
            }
            move_unused(&output, &target)?;
            if action == "zip" { "압축" } else { "압축 풀기" }
        }
    };
    log.label = undo::label(std::slice::from_ref(&target), kind);
    log.add(if action == "mkdir" { Change::Folder(target) } else { Change::Created(target) });
    Ok(result)
}

// ‘이름 사본’, ‘이름 사본 2’처럼 비어 있는 사본 이름을 찾는다.
fn duplicate_target(source: &Path, parent: &Path) -> Result<PathBuf, String> {
    let file = source.is_file();
    let extension = source.extension().filter(|_| file).map(|extension| format!(".{}", extension.to_string_lossy())).unwrap_or_default();
    let stem = (if file { source.file_stem() } else { source.file_name() }).ok_or("파일명이 없습니다.")?.to_string_lossy();
    let target = (1..=9999)
        .map(|number| parent.join(format!("{stem} 사본{}{extension}", if number == 1 { String::new() } else { format!(" {number}") })))
        .find(|target| fs::symlink_metadata(target).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound))
        .ok_or("사본 이름을 만들 수 없습니다.")?;
    derived_name(&target.file_name().unwrap().to_string_lossy())?;
    Ok(target)
}

// LiteralPath와 작은따옴표 이스케이프로 UNC·공백·대괄호·따옴표가 든 경로를 연다.
pub fn windows_terminal_script(path: &Path) -> String {
    format!(
        "Set-Location -LiteralPath '{}'",
        crate::file_clipboard::path_text(path).replace('\'', "''")
    )
}

#[cfg(all(test, not(target_os = "windows")))]
mod opener_tests {
    use super::*;
    // 프로세스 생성 성공과 파일 연결 명령 성공을 구분한다.
    #[test]
    fn reports_launcher_exit_failure() {
        let error = check_opener(
            Command::new("/bin/sh").args(["-c", "printf 'no application' >&2; exit 1"]),
        )
        .unwrap_err();
        assert!(error.contains("no application"));
        assert!(check_opener(&mut Command::new("/usr/bin/true")).is_ok());
    }
}

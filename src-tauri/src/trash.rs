// 휴지통. 연결 폴더의 항목은 그 폴더 안 앱 휴지통에, 색인하지 않은 위치의 항목은 운영체제 휴지통에 보관한다.
use crate::{
    model::{Root, TrashItem},
    operations::{move_unused, real},
    store::{now, Engine},
};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

pub(crate) const FOLDER: &str = ".every-directory-trash";

// 휴지통에 보관한 항목 하나. 되돌릴 때 원래 자리로 옮기고 기록 파일을 지운다.
#[derive(Clone, Debug)]
pub struct Kept {
    pub original: PathBuf,
    pub stored: PathBuf,
    pub record: Option<PathBuf>,
    // 앱 휴지통에 넣었으면 화면에 보여 줄 정보
    pub item: Option<TrashItem>,
}
impl Kept {
    // 휴지통이 없는 드라이브(네트워크·USB)라 완전히 지워졌거나, 휴지통 안의 자리를 알 수 없어 앱에서 되살릴 수 없는지
    pub fn lost(&self) -> bool {
        self.stored.as_os_str().is_empty()
    }
}

// 루트 안에 앱 휴지통을 안전하게 생성한다.
fn folder(root: &Path) -> Result<PathBuf, String> {
    let path = root.join(FOLDER);
    if !path.exists() {
        fs::create_dir(&path).map_err(|e| e.to_string())?;
    }
    if fs::symlink_metadata(&path).map_err(|e| e.to_string())?.file_type().is_symlink() || !path.is_dir() {
        return Err("휴지통 경로가 올바르지 않습니다.".into());
    }
    Ok(path)
}

// 경로가 든 연결 폴더 가운데 가장 안쪽 것을 찾는다.
fn root_of(engine: &Engine, path: &Path) -> Option<Root> {
    engine.roots().into_iter().filter(|root| path.starts_with(&root.absolute_path)).max_by_key(|root| root.absolute_path.len())
}

// 항목을 휴지통으로 옮긴다. 폴더를 버릴 때는 먼저 operations::protect로 연결 폴더가 들어 있지 않은지 확인한다.
pub fn put(engine: &Engine, path: &Path) -> Result<Kept, String> {
    // ‘Plan.txt’로 ‘plan.txt’를 바꿀 때처럼 표기만 다른 이름으로 가리켰어도, 디스크에 적힌 이름으로 보관해 그대로 되돌린다.
    let path = &if path.is_symlink() { path.into() } else { real(path).file_name().map_or(path.into(), |name| path.with_file_name(name)) };
    let Some(root) = root_of(engine, path) else {
        let (mut kept, result) = put_system(&[path.into()]);
        return result.and_then(|()| kept.pop().ok_or_else(|| "휴지통으로 옮기지 못했습니다.".into()));
    };
    let directory = folder(Path::new(&root.absolute_path))?;
    let relative = path.strip_prefix(&root.absolute_path).map_err(|e| e.to_string())?;
    let id = Uuid::new_v4().to_string();
    let item = TrashItem {
        id: id.clone(),
        root_id: root.id,
        path: relative.to_string_lossy().replace('\\', "/"),
        name: path.file_name().ok_or("파일명이 없습니다.")?.to_string_lossy().into_owned(),
        deleted_at: now(),
    };
    // 복구 정보를 먼저 기록한 다음 원본을 옮긴다. 파일마다 디스크 동기화를 기다리면 수백 개를 지울 때 몇 초씩 걸린다.
    let record = directory.join(format!("{id}.json"));
    fs::write(&record, serde_json::to_vec(&item).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let stored = directory.join(&id);
    if let Err(error) = move_unused(path, &stored) {
        let _ = fs::remove_file(&record);
        return Err(error);
    }
    Ok(Kept { original: path.into(), stored, record: Some(record), item: Some(item) })
}

// 보관한 항목을 원래 자리로 되돌린다. 원래 폴더가 없어졌으면 다시 만든다.
pub fn restore(kept: &Kept) -> Result<(), String> {
    if kept.lost() {
        return Err("운영체제 휴지통에서 직접 복원해 주세요.".into());
    }
    if fs::symlink_metadata(&kept.stored).map_err(|_| "휴지통에서 이미 비웠거나 복원한 항목입니다.")?.file_type().is_symlink() {
        return Err("링크는 복구할 수 없습니다.".into());
    }
    if let Some(parent) = kept.original.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    move_unused(&kept.stored, &kept.original)?;
    if let Some(record) = &kept.record {
        let _ = fs::remove_file(record);
    }
    Ok(())
}

// 앱 휴지통 항목을 되돌릴 수 있는 정보로 바꾼다.
pub fn find(engine: &Engine, id: &str) -> Result<Kept, String> {
    Uuid::parse_str(id).map_err(|_| "휴지통 번호가 올바르지 않습니다.")?;
    let item = list(engine)?.into_iter().find(|item| item.id == id).ok_or("휴지통 항목이 없습니다.")?;
    let root = engine.root_by_id(&item.root_id).ok_or("연결 폴더가 없습니다.")?;
    let relative = Path::new(&item.path);
    // 휴지통 기록은 다른 프로그램도 고칠 수 있으므로 연결 폴더 밖을 가리키면 거부한다.
    if item.path.is_empty() || item.path.contains('\\') || relative.components().any(|part| !matches!(part, std::path::Component::Normal(_))) {
        return Err("복구 경로가 올바르지 않습니다.".into());
    }
    let original = Path::new(&root.absolute_path).join(relative);
    crate::operations::keep_name(&original.file_name().ok_or("복구 파일명이 없습니다.")?.to_string_lossy())?;
    // 원래 폴더(없어졌으면 남아 있는 가장 가까운 상위 폴더)가 링크를 거쳐 밖으로 나가지 않는지 확인한다.
    let nearest = relative.ancestors().skip(1).find(|parent| fs::symlink_metadata(Path::new(&root.absolute_path).join(parent)).is_ok()).unwrap_or(Path::new(""));
    engine.resolve(&crate::model::Location { root_id: root.id.clone(), path: nearest.to_string_lossy().replace('\\', "/") })?;
    let directory = folder(Path::new(&root.absolute_path))?;
    Ok(Kept { original, stored: directory.join(id), record: Some(directory.join(format!("{id}.json"))), item: Some(item) })
}

// 복구할 수 있는 앱 휴지통 항목만 반환한다.
pub fn list(engine: &Engine) -> Result<Vec<TrashItem>, String> {
    let mut result = vec![];
    for root in engine.roots() {
        let directory = Path::new(&root.absolute_path).join(FOLDER);
        let Ok(metadata) = fs::symlink_metadata(&directory) else { continue };
        if metadata.file_type().is_symlink() {
            continue;
        }
        for item in fs::read_dir(&directory).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            if let Ok(item) = serde_json::from_slice::<TrashItem>(&fs::read(&path).map_err(|e| e.to_string())?) {
                if Uuid::parse_str(&item.id).is_ok() && item.root_id == root.id && directory.join(&item.id).exists() {
                    result.push(item);
                }
            }
        }
    }
    result.sort_by_key(|item| std::cmp::Reverse(item.deleted_at));
    Ok(result)
}

// 여러 항목을 운영체제 휴지통으로 옮긴다. 중간에 멈추면 이미 옮긴 항목과 이유를 함께 돌려준다.
#[cfg(target_os = "macos")]
pub fn put_system(paths: &[PathBuf]) -> (Vec<Kept>, Result<(), String>) {
    use objc2_foundation::{NSFileManager, NSString, NSURL};
    let mut kept = vec![];
    for path in paths {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let mut stored = None;
        if let Err(error) = NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, Some(&mut stored)) {
            return (kept, Err(format!("휴지통으로 옮기지 못했습니다: {}", error.localizedDescription())));
        }
        let stored = stored.and_then(|url| url.path()).map(|path| PathBuf::from(path.to_string()));
        kept.push(Kept { original: path.clone(), stored: stored.unwrap_or_default(), record: None, item: None });
    }
    (kept, Ok(()))
}

#[cfg(windows)]
pub fn put_system(paths: &[PathBuf]) -> (Vec<Kept>, Result<(), String>) {
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW};
    // \\?\ 접두사는 셸 작업이 받지 않으므로 떼고, 경로마다 0을 붙이고 목록 끝에 0을 하나 더 붙인다.
    let plain: Vec<String> = paths.iter().map(|path| crate::file_clipboard::path_text(path)).collect();
    let wide: Vec<u16> = plain.iter().flat_map(|path| path.encode_utf16().chain([0])).chain([0]).collect();
    let started = std::time::SystemTime::now() - std::time::Duration::from_secs(5);
    let mut operation: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    operation.wFunc = FO_DELETE;
    operation.pFrom = wide.as_ptr();
    // 휴지통이 없는 네트워크 드라이브에서는 묻지 않고 영구 삭제하지 않도록 Windows가 먼저 확인을 받게 한다.
    operation.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI | FOF_SILENT) as u16;
    let code = unsafe { SHFileOperationW(&mut operation) };
    let result = match code {
        0 if operation.fAnyOperationsAborted != 0 => Err("삭제를 멈췄습니다.".into()),
        0 => Ok(()),
        _ => Err(format!("휴지통으로 옮기지 못했습니다(오류 {code}). 다른 프로그램에서 열려 있는지 확인해 주세요.")),
    };
    // 중간에 멈췄어도 이미 옮겨진 항목은 되돌릴 수 있게 찾아 둔다.
    let mut found = recycled(&plain, started);
    let kept = paths
        .iter()
        .zip(&plain)
        .filter(|(path, _)| fs::symlink_metadata(path).is_err())
        .map(|(path, plain)| {
            let (record, stored) = found.remove(&plain.to_lowercase()).map_or((None, PathBuf::new()), |(_, record, stored)| (Some(record), stored));
            Kept { original: path.clone(), stored, record, item: None }
        })
        .collect();
    (kept, result)
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn put_system(_paths: &[PathBuf]) -> (Vec<Kept>, Result<(), String>) {
    (vec![], Err("이 운영체제에서는 휴지통을 쓸 수 없습니다.".into()))
}

// 휴지통 기록 파일($I…)에서 원래 경로를 읽는다. 버전 1은 260자 고정, 버전 2는 길이가 앞에 있다.
#[cfg(any(windows, test))]
fn recycled_path(bytes: &[u8]) -> Option<String> {
    let start = match bytes.first()? {
        1 => 24,
        2 => 28,
        _ => return None,
    };
    let text: Vec<u16> = bytes.get(start..)?.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16(&text).ok()
}

// 방금 버린 항목의 기록($I…)과 실제 파일($R…)을 드라이브 휴지통에서 한 번에 찾는다: 소문자 원래 경로 → (버린 시각, 기록, 실제 파일)
#[cfg(windows)]
fn recycled(paths: &[String], started: std::time::SystemTime) -> std::collections::HashMap<String, (std::time::SystemTime, PathBuf, PathBuf)> {
    use std::collections::{HashMap, HashSet};
    let wanted: HashSet<String> = paths.iter().map(|path| path.to_lowercase()).collect();
    let drives: HashSet<&Path> = paths.iter().filter_map(|path| Path::new(path).ancestors().last()).collect();
    let mut found: HashMap<String, (std::time::SystemTime, PathBuf, PathBuf)> = HashMap::new();
    // 다른 사용자의 휴지통은 열리지 않으므로 건너뛴다.
    for user in drives.into_iter().flat_map(|drive| fs::read_dir(drive.join("$Recycle.Bin"))).flatten().flatten() {
        for item in fs::read_dir(user.path()).into_iter().flatten().flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("$I") else { continue };
            let Some(time) = item.metadata().ok().and_then(|metadata| metadata.modified().ok()).filter(|time| *time >= started) else { continue };
            let Some(path) = fs::read(item.path()).ok().and_then(|bytes| recycled_path(&bytes)).map(|path| path.to_lowercase()).filter(|path| wanted.contains(path)) else { continue };
            let stored = user.path().join(format!("$R{rest}"));
            if stored.exists() && found.get(&path).is_none_or(|(last, ..)| time >= *last) {
                found.insert(path, (time, item.path(), stored));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    // Windows 휴지통 기록의 두 형식에서 원래 경로를 읽는지 확인한다.
    #[test]
    fn reads_both_recycle_bin_record_versions() {
        let path = "C:\\업무\\보고서 [1].hwp";
        let text: Vec<u8> = path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        let mut first = vec![1, 0, 0, 0, 0, 0, 0, 0];
        first.resize(24, 0);
        first.extend(&text);
        first.resize(24 + 520, 0);
        let mut second = vec![2, 0, 0, 0, 0, 0, 0, 0];
        second.resize(24, 0);
        second.extend((path.encode_utf16().count() as u32 + 1).to_le_bytes());
        second.extend(&text);
        assert_eq!(recycled_path(&first).as_deref(), Some(path));
        assert_eq!(recycled_path(&second).as_deref(), Some(path));
        assert_eq!(recycled_path(&[9; 40]), None);
        assert_eq!(recycled_path(&[]), None);
    }
}

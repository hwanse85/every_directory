// 본문 검색: 설정에서 켜면 연결 폴더의 문서 글자를 뽑아 메모리 색인에 두고,
// 앱 데이터의 content-index-2.bin에 압축해 저장한다. 끄면 색인과 파일을 지운다.
use crate::{document, store::Engine};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    io::{BufReader, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

// 글자를 그대로 읽는 형식
pub(crate) const TEXT_TYPES: &[&str] = &[
    "txt", "md", "markdown", "csv", "tsv", "log", "json", "xml", "html", "htm", "css", "js", "jsx", "ts", "tsx", "py", "rs", "go", "java", "kt",
    "swift", "c", "h", "cpp", "hpp", "cs", "sh", "bat", "ps1", "yml", "yaml", "ini", "toml", "sql", "rtf",
];
// 파일 하나의 최대 크기와 뽑아 둘 최대 글자 바이트
const MAX_FILE: u64 = 20 * 1024 * 1024;
const MAX_TEXT: usize = 64 * 1024;
// 표 하나에서 읽을 최대 줄 수
const MAX_ROWS: usize = 50_000;
// 전체 본문 색인 한도(메모리). 넘으면 오래된 문서부터 뺀다.
const MAX_TOTAL: usize = 256 * 1024 * 1024;
// 새 문서를 넣는 동안 잠시 한도를 넘어도 되는 크기
const MARGIN: usize = 16 * 1024 * 1024;
// 열지 못한 문서를 다시 읽어 보는 간격
const RETRY: Duration = Duration::from_secs(5 * 60);

// 본문 색인 대상 확장자인지 확인한다.
pub fn supported(extension: &str) -> bool {
    TEXT_TYPES.contains(&extension) || document::office(extension) || extension == "pdf"
}

// UTF-8·UTF-16(BOM)·CP949(완성형 한글) 순서로 바이트를 글자로 바꾼다.
pub fn decode(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let units: Vec<u16> = bytes[2..].chunks(2).filter(|p| p.len() == 2).map(|p| if little { u16::from_le_bytes([p[0], p[1]]) } else { u16::from_be_bytes([p[0], p[1]]) }).collect();
        return String::from_utf16_lossy(&units);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        // 잘린 끝(여러 바이트 글자의 중간)만 틀렸으면 UTF-8로 본다.
        Err(error) if error.error_len().is_none() => String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned(),
        Err(_) => cp949(bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned()),
    }
}

// 운영체제 변환기로 CP949(EUC-KR 확장) 바이트를 바꾼다.
#[cfg(target_os = "macos")]
pub(crate) fn cp949(bytes: &[u8]) -> Option<String> {
    use objc2::AllocAnyThread;
    use objc2_foundation::{NSData, NSString};
    // kCFStringEncodingDOSKorean(0x0422)을 NSStringEncoding으로 바꾼 값
    const KOREAN: usize = 0x8000_0422;
    let data = NSData::with_bytes(bytes);
    let text = NSString::initWithData_encoding(NSString::alloc(), &data, KOREAN)?;
    Some(text.to_string())
}

#[cfg(windows)]
pub(crate) fn cp949(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;
    if bytes.is_empty() || bytes.len() > i32::MAX as usize {
        return None;
    }
    // SAFETY: 길이를 함께 넘기고, 첫 호출로 구한 크기만큼 버퍼를 만든다.
    unsafe {
        let size = MultiByteToWideChar(949, 0, bytes.as_ptr(), bytes.len() as i32, std::ptr::null_mut(), 0);
        if size <= 0 {
            return None;
        }
        let mut wide = vec![0u16; size as usize];
        MultiByteToWideChar(949, 0, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), size);
        Some(String::from_utf16_lossy(&wide))
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn cp949(_bytes: &[u8]) -> Option<String> {
    None
}

// 파일 하나의 본문을 검색용(소문자·NFC)으로 뽑는다. 너무 크면 앞부분만 둔다.
pub fn extract(path: &Path, extension: &str) -> Result<String, String> {
    let text = if extension == "pdf" {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        document::guarded(|| crate::pdf_text::extract(&bytes, MAX_TEXT))??
    } else {
        let document = document::guarded(|| document::read(path, extension, MAX_TEXT * 2, MAX_ROWS))?.map_err(|e| e.to_string())?;
        match document.notice {
            Some(reason) if document.blocks.is_empty() => return Err(reason),
            _ => document::plain(&document.blocks),
        }
    };
    // 연속 공백을 하나로 줄여 색인 크기를 줄인다.
    let mut compact = String::with_capacity(text.len().min(MAX_TEXT));
    for word in text.split_whitespace() {
        if compact.len() + word.len() + 1 > MAX_TEXT {
            break;
        }
        if !compact.is_empty() {
            compact.push(' ');
        }
        compact.push_str(word);
    }
    Ok(crate::search::normalize(&compact))
}

// 클라우드에만 있고 이 PC에는 내려받지 않은 파일인지 확인한다. 읽으면 내려받게 되므로 본문 색인에서 뺀다.
fn online_only(path: &Path) -> bool {
    let Ok(metadata) = std::fs::symlink_metadata(path) else { return false };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_OFFLINE · RECALL_ON_OPEN · RECALL_ON_DATA_ACCESS
        metadata.file_attributes() & (0x1000 | 0x4_0000 | 0x40_0000) != 0
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        // SF_DATALESS
        metadata.st_flags() & 0x4000_0000 != 0
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = metadata;
        false
    }
}

// 저장 파일에 이어 적는 문서 하나: 항목 id, 수정 시각, 크기, 본문, 읽지 못했는지
#[derive(Serialize, Deserialize)]
struct Saved {
    id: String,
    modified: u64,
    size: u64,
    text: String,
    #[serde(default)]
    failed: bool,
}

// 한 번 읽은 문서. 수정 시각과 크기가 같으면 다시 읽지 않는다.
#[derive(Clone, Copy)]
struct Known {
    modified: u64,
    size: u64,
    // 암호·손상 등으로 글을 읽지 못했는지
    failed: bool,
    // 다른 프로그램이 잠갔거나 온라인에만 있어 열지 못한 문서를 다시 읽을 시각.
    // 저장하지 않으므로 앱을 다시 켜면 바로 다시 읽는다.
    retry: Option<Instant>,
}

// 본문 색인 작업 상태
#[derive(Default)]
pub struct ContentState {
    pub enabled: AtomicBool,
    running: AtomicBool,
    // 색인한 항목 id → 읽은 문서. store와 함께 잠글 때는 store를 먼저 잠근다.
    known: Mutex<HashMap<String, Known>>,
    // 저장한 본문을 불러오고 무엇을 더 읽을지 정하는 중인지
    loading: AtomicBool,
    pub pending: AtomicUsize,
    // 한도를 넘어 색인하지 않은 오래된 문서 수
    skipped: AtomicUsize,
    // 색인한 원본 파일 크기 합
    source_bytes: AtomicUsize,
    wake: Mutex<bool>,
    signal: std::sync::Condvar,
}

// 저장 파일 위치. 글을 뽑는 방식이 크게 바뀌면 번호를 올려 처음부터 다시 만든다.
fn saved_path(engine: &Engine) -> std::path::PathBuf {
    engine.data.join("content-index-2.bin")
}

// 본문 색인을 켜거나 끈다. 끄면 메모리와 저장 파일을 지운다.
pub fn set_enabled(engine: &Arc<Engine>, enabled: bool) {
    let state = &engine.content;
    let before = state.enabled.swap(enabled, Ordering::SeqCst);
    if before != enabled {
        state.loading.store(enabled, Ordering::SeqCst);
    }
    if !enabled {
        state.known.lock().unwrap().clear();
        state.source_bytes.store(0, Ordering::SeqCst);
        state.pending.store(0, Ordering::SeqCst);
        state.skipped.store(0, Ordering::SeqCst);
        engine.store.lock().unwrap().index.set_content(HashMap::new());
        let _ = std::fs::remove_file(saved_path(engine));
        wake(engine);
        return;
    }
    if !before && !state.running.swap(true, Ordering::SeqCst) {
        let engine = engine.clone();
        let _ = std::thread::Builder::new().name("content-index".into()).spawn(move || worker(engine));
    } else {
        wake(engine);
    }
}

// 작업 스레드를 바로 깨워 변경을 반영한다.
pub fn wake(engine: &Engine) {
    *engine.content.wake.lock().unwrap() = true;
    engine.content.signal.notify_all();
}

// 다른 프로그램이 잠가 열지 못한 문서를 기다리지 않고 지금 다시 읽는다. 폴더를 다시 색인할 때 부른다.
pub fn retry_now(engine: &Engine) {
    for known in engine.content.known.lock().unwrap().values_mut() {
        known.retry = known.retry.map(|_| Instant::now());
    }
    wake(engine);
}

// 저장해 둔 본문 색인을 문서 하나씩 읽어 메모리 색인에 넣는다.
fn load(engine: &Engine) {
    let Ok(file) = std::fs::File::open(saved_path(engine)) else { return };
    let (mut stamps, mut texts) = (HashMap::new(), HashMap::new());
    let mut bytes = 0usize;
    for item in serde_json::Deserializer::from_reader(BufReader::new(ZlibDecoder::new(file))).into_iter::<Saved>() {
        // 끝이 잘린 파일은 읽은 데까지만 쓰고 나머지는 다시 뽑는다.
        let Ok(item) = item else { break };
        bytes += item.size as usize;
        stamps.insert(item.id.clone(), Known { modified: item.modified, size: item.size, failed: item.failed, retry: None });
        texts.insert(item.id, item.text);
    }
    let mut store = engine.store.lock().unwrap();
    let mut known = engine.content.known.lock().unwrap();
    // 읽는 동안 본문 검색을 껐으면 넣지 않는다.
    if !engine.content.enabled.load(Ordering::SeqCst) {
        return;
    }
    *known = stamps;
    engine.content.source_bytes.store(bytes, Ordering::SeqCst);
    store.index.set_content(texts);
}

// 메모리 색인을 압축해 저장한다. 검색을 막거나 메모리를 두 배로 쓰지 않도록 문서 하나씩 꺼내 적는다.
fn save(engine: &Engine) -> Result<(), String> {
    let known: Vec<(String, Known)> = engine.content.known.lock().unwrap().iter().filter(|(_, known)| known.retry.is_none()).map(|(id, known)| (id.clone(), *known)).collect();
    let mut file = tempfile::NamedTempFile::new_in(&engine.data).map_err(|e| e.to_string())?;
    let mut encoder = ZlibEncoder::new(std::io::BufWriter::new(file.as_file_mut()), Compression::default());
    for (id, Known { modified, size, failed, .. }) in known {
        let Some(text) = engine.store.lock().unwrap().index.content.get(&id).cloned() else { continue };
        serde_json::to_writer(&mut encoder, &Saved { id, modified, size, text, failed }).map_err(|e| e.to_string())?;
    }
    encoder.finish().map_err(|e| e.to_string())?.flush().map_err(|e| e.to_string())?;
    file.persist(saved_path(engine)).map_err(|e| e.to_string())?;
    Ok(())
}

// 새로 뽑을 문서 하나: 항목 id, 파일 경로, 확장자, 수정 시각, 크기
type Document = (String, std::path::PathBuf, String, u64, u64);

// 이번에 할 일: 새로 뽑을 문서, 지난번에 열지 못해 다시 읽어 볼 문서, 지울 문서, 한도를 넘어 빼 둔 문서 수
#[derive(Default)]
struct Plan {
    todo: Vec<Document>,
    again: Vec<Document>,
    removed: Vec<String>,
    skipped: usize,
}

// 색인 항목과 본문 색인을 비교한다. 최근에 고친 문서부터 담고, 한도를 넘기는 오래된 문서는 뺀다.
fn plan(engine: &Engine, limit: usize) -> Plan {
    let now = Instant::now();
    let store = engine.store.lock().unwrap();
    let known = engine.content.known.lock().unwrap();
    let mut documents: Vec<_> = store
        .index
        .tables
        .iter()
        .flat_map(|table| table.records.iter().map(move |record| (table, record)))
        .filter(|(_, record)| !record.directory() && record.size <= MAX_FILE && supported(record.extension()))
        .collect();
    documents.sort_unstable_by_key(|(_, record)| Reverse(record.modified));
    let mut plan = Plan::default();
    let mut kept = HashSet::new();
    let mut used = 0;
    for (table, record) in documents {
        if used > limit {
            plan.skipped += 1;
            continue;
        }
        let id = table.id(record);
        let document = || (id.clone(), table.file(record), record.extension().to_owned(), record.modified, record.size);
        match known.get(&id).filter(|known| (known.modified, known.size) == (record.modified, record.size)) {
            None => plan.todo.push(document()),
            Some(known) if known.retry.is_some_and(|time| time <= now) => plan.again.push(document()),
            Some(_) => used += store.index.content.get(&id).map_or(0, String::len),
        }
        kept.insert(id);
    }
    plan.removed = known.keys().filter(|id| !kept.contains(id.as_str())).cloned().collect();
    plan
}

// 사라졌거나 한도를 넘은 문서를 본문 색인에서 뺀다.
fn forget(engine: &Engine, removed: &[String]) {
    let mut store = engine.store.lock().unwrap();
    let mut known = engine.content.known.lock().unwrap();
    for id in removed {
        if let Some(old) = known.remove(id) {
            engine.content.source_bytes.fetch_sub(old.size as usize, Ordering::SeqCst);
        }
    }
    store.index.update_content(removed, vec![]);
}

// 문서 묶음의 본문을 뽑아 색인에 넣고, 저장할 것이 생겼는지 돌려준다.
fn read_documents(engine: &Engine, documents: &[Document]) -> bool {
    let mut read = vec![];
    for (id, path, extension, modified, size) in documents {
        let text = if online_only(path) { None } else { extract(path, extension).ok() };
        // 암호가 걸렸거나 손상된 문서는 고칠 때까지 다시 읽지 않는다. 열 수조차 없으면 나중에 다시 읽는다.
        let later = text.is_none() && (online_only(path) || std::fs::File::open(path).is_err());
        let known = Known { modified: *modified, size: *size, failed: text.is_none(), retry: later.then(|| Instant::now() + RETRY) };
        read.push((id.clone(), known, text.unwrap_or_default()));
    }
    // 뽑는 동안 본문 검색을 껐으면 넣지 않는다.
    let mut store = engine.store.lock().unwrap();
    let mut all = engine.content.known.lock().unwrap();
    if !engine.content.enabled.load(Ordering::SeqCst) {
        return false;
    }
    let mut changed = false;
    let mut added = vec![];
    for (id, known, text) in read {
        changed |= known.retry.is_none();
        if let Some(old) = all.insert(id.clone(), known) {
            engine.content.source_bytes.fetch_sub(old.size as usize, Ordering::SeqCst);
        }
        engine.content.source_bytes.fetch_add(known.size as usize, Ordering::SeqCst);
        added.push((id, text));
    }
    store.index.update_content(&[], added);
    changed
}

// 바뀐 문서를 한 차례 반영한다. 저장할 것이 생겼는지와, 한도에 닿아 바로 한 번 더 해야 하는지를 돌려준다.
fn refresh(engine: &Engine, limit: usize) -> (bool, bool) {
    let state = &engine.content;
    let plan = plan(engine, limit);
    // 다시 읽어 보는 문서는 남은 문서로 세지 않는다.
    state.pending.store(plan.todo.len(), Ordering::SeqCst);
    state.skipped.store(plan.skipped, Ordering::SeqCst);
    state.loading.store(false, Ordering::SeqCst);
    let mut changed = !plan.removed.is_empty();
    if changed {
        forget(engine, &plan.removed);
    }
    let mut again = false;
    // 100개씩 뽑아 넣어서 진행 중에도 검색할 수 있게 한다.
    for (done, documents) in plan.todo.chunks(100).chain(plan.again.chunks(100)).enumerate() {
        if !state.enabled.load(Ordering::SeqCst) {
            break;
        }
        // 한도에 닿으면 멈추고, 다음 차례에 오래된 문서를 뺀 뒤 이어 간다.
        if done > 0 && engine.store.lock().unwrap().index.content_size().1 > limit + MARGIN {
            again = true;
            break;
        }
        changed |= read_documents(engine, documents);
        state.pending.store(plan.todo.len().saturating_sub((done + 1) * 100), Ordering::SeqCst);
    }
    if !again {
        state.pending.store(0, Ordering::SeqCst);
    }
    (changed, again)
}

// 본문 색인 작업 스레드: 처음에 저장본을 읽고, 이후 변경을 주기적으로 반영한다.
fn worker(engine: Arc<Engine>) {
    let _ = engine.wait_ready();
    let _ = std::fs::remove_file(engine.data.join("content-index.bin"));
    if engine.content.enabled.load(Ordering::SeqCst) {
        load(&engine);
    }
    let mut unsaved = false;
    let mut last_save: Option<Instant> = None;
    // 마지막으로 살펴본 색인의 버전. 바뀐 것이 없으면 문서 목록을 다시 훑지 않는다.
    let mut seen = None;
    loop {
        if engine.content.enabled.load(Ordering::SeqCst) {
            let version = engine.store.lock().unwrap().version;
            let due = || engine.content.known.lock().unwrap().values().any(|known| known.retry.is_some_and(|time| time <= Instant::now()));
            if seen != Some(version) || engine.content.loading.load(Ordering::SeqCst) || due() {
                let (changed, again) = refresh(&engine, MAX_TOTAL);
                unsaved |= changed;
                seen = (!again).then_some(version);
                if again {
                    continue;
                }
            }
            // 처음 색인을 마치면 바로, 이후에는 30초에 한 번까지만 저장한다.
            if unsaved && last_save.is_none_or(|time| time.elapsed() > Duration::from_secs(30)) {
                let _ = save(&engine);
                unsaved = false;
                last_save = Some(Instant::now());
            }
        }
        // 15초마다 또는 깨울 때까지 기다린다.
        let guard = engine.content.wake.lock().unwrap();
        let (mut guard, _) = engine.content.signal.wait_timeout_while(guard, Duration::from_secs(15), |woken| !*woken).unwrap();
        *guard = false;
    }
}

// 설정 화면에 보여 줄 본문 색인 상태
pub fn status(engine: &Engine) -> Value {
    let (documents, text_bytes) = engine.store.lock().unwrap().index.content_size();
    let failed = engine.content.known.lock().unwrap().values().filter(|known| known.failed).count();
    let disk = std::fs::metadata(saved_path(engine)).map(|m| m.len()).unwrap_or(0);
    json!({
        "enabled": engine.content.enabled.load(Ordering::SeqCst),
        "documents": documents,
        "textBytes": text_bytes,
        "diskBytes": disk,
        "sourceBytes": engine.content.source_bytes.load(Ordering::SeqCst),
        "loading": engine.content.loading.load(Ordering::SeqCst),
        "pending": engine.content.pending.load(Ordering::SeqCst),
        "failed": failed,
        "skipped": engine.content.skipped.load(Ordering::SeqCst),
        "limitBytes": MAX_TOTAL,
    })
}

// macOS Spotlight(mdfind)로 연결 폴더 안에서 본문이 일치하는 파일 경로를 찾는다.
#[cfg(target_os = "macos")]
pub fn spotlight(roots: &[String], term: &str) -> Vec<std::path::PathBuf> {
    let term: String = term.chars().filter(|c| !matches!(c, '"' | '\\' | '*')).collect();
    if term.trim().is_empty() {
        return vec![];
    }
    let mut found = vec![];
    for root in roots {
        let Ok(output) = std::process::Command::new("/usr/bin/mdfind")
            .arg("-onlyin")
            .arg(root)
            .arg(format!("kMDItemTextContent == \"*{term}*\"cd"))
            .output()
        else {
            continue;
        };
        found.extend(String::from_utf8_lossy(&output.stdout).lines().filter(|line| !line.is_empty()).map(std::path::PathBuf::from).take(5000));
    }
    found
}

#[cfg(not(target_os = "macos"))]
pub fn spotlight(_roots: &[String], _term: &str) -> Vec<std::path::PathBuf> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    use zip::write::SimpleFileOptions;

    // 압축 안에 XML 하나를 넣은 시험 문서를 만든다.
    fn office_file(dir: &Path, name: &str, inner: &str, xml: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        writer.start_file(inner, SimpleFileOptions::default()).unwrap();
        writer.write_all(xml.as_bytes()).unwrap();
        writer.finish().unwrap();
        path
    }

    #[test]
    fn extracts_searchable_text() {
        let dir = tempfile::tempdir().unwrap();
        let docx = office_file(dir.path(), "a.docx", "word/document.xml", r#"<w:document><w:body><w:p><w:r><w:t>계약 </w:t></w:r><w:r><w:t>해지</w:t></w:r></w:p><w:p><w:r><w:t>조건 &amp; 위약금</w:t></w:r></w:p></w:body></w:document>"#);
        assert_eq!(extract(&docx, "docx").unwrap(), "계약 해지 조건 & 위약금");
        let hwpx = office_file(dir.path(), "a.hwpx", "Contents/section0.xml", r#"<hs:sec><hp:p><hp:run><hp:t>설계 검토</hp:t></hp:run></hp:p></hs:sec>"#);
        assert_eq!(extract(&hwpx, "hwpx").unwrap(), "설계 검토");
        let text = dir.path().join("a.txt");
        std::fs::write(&text, "  여러   줄\n\n본문\n").unwrap();
        assert_eq!(extract(&text, "txt").unwrap(), "여러 줄 본문");
    }

    #[test]
    fn keeps_newest_documents_within_the_limit() {
        let (data, files) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (name, day) in [("오래된.txt", 1), ("중간.txt", 2), ("최근.txt", 3)] {
            let path = files.path().join(name);
            std::fs::write(&path, format!("{name} {}", "가 ".repeat(1000))).unwrap();
            let time = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + day * 86400);
            std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(time).unwrap();
        }
        let engine = Engine::start(data.path().to_path_buf(), false).unwrap();
        engine.wait_ready().unwrap();
        engine.scan(&json!({ "absolutePath": files.path().to_string_lossy() })).unwrap();
        engine.content.enabled.store(true, Ordering::SeqCst);
        // 본문 하나가 약 4KB이므로 두 개를 담으면 한도를 넘어 가장 오래된 문서를 뺀다.
        let limit = 5000;
        assert!(refresh(&engine, limit).0);
        assert!(refresh(&engine, limit).0);
        assert_eq!(refresh(&engine, limit), (false, false), "더 바뀔 것이 없어야 한다");
        let names = |engine: &Engine| {
            let mut names: Vec<String> = engine.store.lock().unwrap().index.content.values().map(|text| text.split(' ').next().unwrap().to_owned()).collect();
            names.sort();
            names
        };
        assert_eq!(names(&engine), ["중간.txt", "최근.txt"]);
        assert_eq!(status(&engine)["skipped"], 1);
        // 저장한 본문 색인을 다시 읽으면 그대로 돌아온다.
        save(&engine).unwrap();
        engine.content.known.lock().unwrap().clear();
        engine.store.lock().unwrap().index.set_content(HashMap::new());
        load(&engine);
        assert_eq!(names(&engine), ["중간.txt", "최근.txt"]);
        assert_eq!(refresh(&engine, limit), (false, false));
    }

    // 문서 폴더를 색인하고 본문 검색을 켠 엔진
    fn engine(data: &Path, files: &Path) -> Arc<Engine> {
        let engine = Engine::start(data.to_path_buf(), false).unwrap();
        engine.wait_ready().unwrap();
        engine.scan(&json!({ "absolutePath": files.to_string_lossy() })).unwrap();
        engine.content.enabled.store(true, Ordering::SeqCst);
        engine
    }

    // 본문에서 찾은 문서 수
    fn found(engine: &Engine, word: &str) -> u64 {
        let options = serde_json::from_value(json!({ "query": format!("content:{word}") })).unwrap();
        engine.store.lock().unwrap().index.search(&options).unwrap().total as u64
    }

    #[test]
    fn documents_that_could_not_be_opened_are_read_again() {
        let (data, files) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let locked = files.path().join("잠긴 문서.txt");
        std::fs::write(&locked, "위약금 조항").unwrap();
        std::fs::write(files.path().join("깨진 문서.docx"), "PK\u{3}\u{4}깨진 파일").unwrap();
        let engine = engine(data.path(), files.path());
        {
            // 다른 프로그램이 잠갔거나 권한이 없어 열 수 없는 동안
            #[cfg(windows)]
            let _lock = std::os::windows::fs::OpenOptionsExt::share_mode(std::fs::OpenOptions::new().read(true), 0).open(&locked).unwrap();
            #[cfg(unix)]
            std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
            assert_eq!(refresh(&engine, MAX_TOTAL), (true, false));
            assert_eq!((status(&engine)["failed"].as_u64(), found(&engine, "위약금")), (Some(2), 0));
            assert_eq!(refresh(&engine, MAX_TOTAL), (false, false), "다시 읽을 때가 아니면 그대로 둔다");
        }
        #[cfg(unix)]
        std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
        // 폴더를 다시 색인하면 정해 둔 때를 기다리지 않고 바로 다시 읽는다.
        assert_eq!(plan(&engine, MAX_TOTAL).again.len(), 0);
        engine.scan(&json!({ "id": engine.roots()[0].id })).unwrap();
        assert_eq!(plan(&engine, MAX_TOTAL).again.len(), 1);
        // 앱을 다시 켜면 열지 못한 문서만 바로 다시 읽는다. 깨진 문서는 다시 읽지 않지만 수는 그대로 알린다.
        save(&engine).unwrap();
        load(&engine);
        assert_eq!(plan(&engine, MAX_TOTAL).todo.len(), 1);
        assert_eq!(status(&engine)["failed"], 1);
        // 켜 둔 채로도 때가 되면 다시 읽는다.
        for retry in [None, Some(Instant::now())] {
            if let Some(time) = retry {
                let mut known = engine.content.known.lock().unwrap();
                known.values_mut().filter(|known| !known.failed).for_each(|known| known.retry = Some(time));
                drop(known);
                std::fs::write(&locked, "위약금 조건").unwrap();
                assert_eq!(plan(&engine, MAX_TOTAL).again.len(), 1);
            }
            assert_eq!(refresh(&engine, MAX_TOTAL), (true, false));
            assert_eq!((status(&engine)["failed"].as_u64(), found(&engine, "위약금")), (Some(1), 1));
        }
        assert_eq!(found(&engine, "조건"), 1);
    }

    #[test]
    fn says_it_is_loading_until_the_saved_text_is_ready() {
        let (data, files) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::write(files.path().join("보고.txt"), "분기 실적").unwrap();
        {
            let engine = engine(data.path(), files.path());
            refresh(&engine, MAX_TOTAL);
            save(&engine).unwrap();
        }
        // 다시 켠 앱: 본문을 다 불러올 때까지는 불러오는 중이라고 알린다.
        let engine = Engine::new(data.path().to_path_buf()).unwrap();
        let hold = engine.store.lock().unwrap();
        set_enabled(&engine, true);
        assert!(engine.content.loading.load(Ordering::SeqCst));
        drop(hold);
        let limit = Instant::now() + Duration::from_secs(10);
        while status(&engine)["loading"] == true {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!((found(&engine, "실적"), status(&engine)["pending"].as_u64()), (1, Some(0)));
        // 끄면 불러오는 중으로 남지 않는다.
        set_enabled(&engine, false);
        assert_eq!((status(&engine)["loading"].as_bool(), found(&engine, "실적")), (Some(false), 0));
    }

    // 온라인 전용 표시는 Windows에서만 직접 붙여 볼 수 있다.
    #[cfg(windows)]
    #[test]
    fn files_kept_only_online_are_not_downloaded() {
        let (data, files) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let path = files.path().join("보고.txt");
        std::fs::write(&path, "분기 실적").unwrap();
        let mark = |flag: &str| assert!(std::process::Command::new("attrib").arg(flag).arg(&path).status().unwrap().success());
        mark("+O");
        let engine = engine(data.path(), files.path());
        refresh(&engine, MAX_TOTAL);
        assert_eq!((found(&engine, "실적"), status(&engine)["failed"].as_u64()), (0, Some(1)));
        // 이 PC에 내려받으면 다음에 다시 읽는다.
        mark("-O");
        engine.content.known.lock().unwrap().values_mut().for_each(|known| known.retry = Some(Instant::now()));
        refresh(&engine, MAX_TOTAL);
        assert_eq!((found(&engine, "실적"), status(&engine)["failed"].as_u64()), (1, Some(0)));
    }

    #[test]
    fn decodes_utf16_and_cp949() {
        let utf16: Vec<u8> = [0xff, 0xfe].into_iter().chain("계약".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        assert_eq!(decode(&utf16), "계약");
        // "계약 해지"의 CP949 바이트
        let korean = [0xb0, 0xe8, 0xbe, 0xe0, 0x20, 0xc7, 0xd8, 0xc1, 0xf6];
        if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(decode(&korean), "계약 해지");
        }
    }
}

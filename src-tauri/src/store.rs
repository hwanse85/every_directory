use crate::{
    index_file,
    journal::{Journal, Mutation, COMPACT_BYTES},
    model::{Entry, Location, Root},
    search::{normalize, Index},
    table::{Record, Table, DIRECTORY, HIDDEN, READONLY},
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufWriter, Write},
    path::{Component, Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc, Arc, Condvar, Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use walkdir::WalkDir;

// 이전 형식의 연결 폴더 하나. 항목이 없으면 새 형식의 폴더 목록이다.
#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub root: Root,
    pub entries: Vec<Entry>,
}
// 0.13 이하와 로컬 웹 서버가 항목까지 통째로 저장한 index.json의 형식이다.
#[derive(Serialize, Deserialize)]
pub struct DiskIndex {
    pub format: u8,
    pub snapshots: Vec<Snapshot>,
    #[serde(default)]
    pub generation: String,
    #[serde(default)]
    pub sequence: u64,
}
// 연결 폴더 정보와 검색 색인을 짧은 잠금 안에서 공유한다.
#[derive(Default)]
pub struct Store {
    pub index: Index,
    pub version: u64,
}
impl Store {
    // 연결 폴더 정보를 고친다(감시 상태·다시 확인하는 간격).
    fn root_mut(&mut self, id: &str) -> Option<&mut Root> {
        self.index.table_mut(id).map(|table| &mut table.root)
    }
}
// 다시 읽은 결과. 다시 읽은 상대 경로와 그 아래 항목만 든 표.
type Gathered = Vec<(Vec<String>, Table)>;

// 연결 폴더 전체를 디스크에서 읽는 작업 하나. 읽는 동안에도 파일 작업을 할 수 있게,
// 그사이 바뀐 경로를 모아 두었다가 결과를 반영한 뒤 그곳만 다시 읽는다.
struct Reading {
    number: u64,
    base: PathBuf,
    changed: HashSet<PathBuf>,
}

// 앱을 켠 뒤 첫 화면이 뜰 시간을 주고, 꺼져 있던 동안 바뀐 파일을 찾기 시작할 때까지의 시간
const START_DELAY: Duration = Duration::from_secs(3);
// 변경 알림을 한데 모으는 시간. 알림이 이만큼 끊기거나, 계속 이어져도 최대 시간이 지나면 반영한다.
const QUIET: Duration = Duration::from_millis(180);
const LONGEST: Duration = Duration::from_secs(1);

// 시작 단계. 연결 폴더 목록을 읽으면 탐색창을, 색인까지 읽으면 검색을 쓸 수 있다.
#[derive(Default)]
struct Startup {
    roots: bool,
    index: Option<Result<(), String>>,
    // 연결 폴더 목록이나 즐겨찾기가 손상되어 처음 상태로 시작했을 때 메인 창에 알릴 말
    notice: Option<String>,
}

// 파일 엔진과 진행 상태를 데스크톱 명령 사이에서 공유한다.
pub struct Engine {
    pub data: PathBuf,
    pub store: Mutex<Store>,
    pub operations: Mutex<()>,
    // 되돌리기와 다시 실행 목록
    pub history: Mutex<crate::undo::History>,
    pub quick_access: Mutex<()>,
    pub quick_search_epoch: AtomicU64,
    pub progress: Mutex<Option<Value>>,
    pub busy: AtomicUsize,
    pub analysis_busy: AtomicBool,
    pub analysis_cancel: AtomicBool,
    pub analysis_progress: Mutex<Value>,
    journal: Mutex<Journal>,
    checkpoint_write: Mutex<()>,
    watchers: Mutex<HashMap<String, RecommendedWatcher>>,
    // 주기 확인 스레드가 돌고 있는 네트워크 연결 폴더 id. 다시 색인해도 스레드를 하나만 둔다.
    pollers: Mutex<HashSet<String>>,
    // 새로 색인하기는 한 번에 하나씩만 한다.
    scans: Mutex<()>,
    // 지금 폴더 전체를 읽고 있는 작업들
    readings: Mutex<Vec<Reading>>,
    next_reading: AtomicU64,
    pub instance: String,
    // 색인을 읽는 동안 바뀐 경로. 다 읽으면 None이 되고, 그 뒤로는 바로 반영한다.
    waiting: Mutex<Option<Vec<PathBuf>>>,
    startup: Mutex<Startup>,
    startup_complete: Condvar,
    startup_started: Instant,
    startup_elapsed_ms: AtomicU64,
    // 본문 검색 색인 작업 상태
    pub content: crate::content::ContentState,
}

// 유닉스 기준 밀리초를 화면에서 사용하는 시각으로 변환한다.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
// 내부 상태 폴더와 심볼릭 링크를 인덱싱에서 제외한다.
pub fn excluded(path: &Path, data: &Path) -> bool {
    path.starts_with(data)
        || path.components().any(|p| match p {
            Component::Normal(s) => {
                let s = s.to_string_lossy();
                [".git", "node_modules", ".every-directory-trash"].contains(&s.as_ref())
                    || s.starts_with(".ed-work-")
            }
            _ => false,
        })
}

pub fn user_excluded(root:&Root,path:&Path)->bool {
    let Ok(relative)=path.strip_prefix(Path::new(&root.absolute_path)) else{return false};
    let relative=relative.to_string_lossy().replace('\\',"/");
    #[cfg(windows)]
    let relative=relative.to_lowercase();
    root.excluded_paths.iter().any(|rule|{
        #[cfg(windows)] let rule=rule.to_lowercase();
        relative==rule.as_str()||relative.strip_prefix(rule.as_str()).is_some_and(|tail|tail.starts_with('/'))
    })
}

// 운영체제의 숨김 표시를 읽는다. Windows는 숨김 속성, macOS는 점(.) 이름과 Finder 숨김 플래그(UF_HIDDEN)를 본다.
pub(crate) fn native_hidden(name:&str,metadata:&fs::Metadata)->bool{
    #[cfg(windows)]{use std::os::windows::fs::MetadataExt;let _=name;metadata.file_attributes()&2!=0}
    #[cfg(target_os="macos")]{use std::os::macos::fs::MetadataExt;name.starts_with('.')||metadata.st_flags()&0x8000!=0}
    #[cfg(not(any(windows,target_os="macos")))]{let _=metadata;name.starts_with('.')}
}
// 파일 시각을 유닉스 밀리초로 바꾼다.
pub(crate) fn millis(time: std::io::Result<SystemTime>) -> Option<u64> {
    time.ok()?.duration_since(UNIX_EPOCH).ok().map(|time| time.as_millis() as u64)
}
// 디스크에서 읽은 정보로 화면에 보낼 항목을 만든다.
pub(crate) fn entry_metadata(root:&Root,path:&Path,metadata:&fs::Metadata)->Option<Entry>{
    let relative=path.strip_prefix(&root.absolute_path).ok()?.to_string_lossy().replace('\\',"/");
    let name=path.file_name()?.to_string_lossy().into_owned();let directory=metadata.is_dir();
    let timestamp=millis;
    let hidden=native_hidden(&name,metadata);
    Some(Entry{id:format!("{}:{relative}",root.id),root_id:root.id.clone(),name,parent:relative.rsplit_once('/').map_or("",|(parent,_)|parent).into(),path:relative,kind:if directory{"directory"}else{"file"}.into(),extension:if directory{String::new()}else{path.extension().map_or(String::new(),|ext|ext.to_string_lossy().to_lowercase())},size:if directory{None}else{Some(metadata.len())},modified:timestamp(metadata.modified()).unwrap_or(0),created:timestamp(metadata.created()),accessed:timestamp(metadata.accessed()),readonly:metadata.permissions().readonly(),hidden})
}
// 임시 파일을 완성한 뒤 교체해 저장 중 손상을 방지한다.
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let parent = path.parent().ok_or("저장 경로가 올바르지 않습니다.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    {
        // JSON emits many tiny fragments; buffer them instead of issuing a syscall per token.
        let mut writer = BufWriter::with_capacity(256 * 1024, file.as_file_mut());
        serde_json::to_writer(&mut writer, value).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    file.as_file().sync_all().map_err(|e| e.to_string())?;
    file.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

// 네트워크 폴더인지 확인한다. 디스크에 접근하지 않으므로 끊긴 폴더에서도 멈추지 않는다.
pub(crate) fn remote(root: &Root) -> bool {
    crate::volumes::is_remote(&root.volume) || crate::volumes::looks_remote(&root.absolute_path)
}

impl Engine {
    // 별도 앱 데이터 폴더에서 인덱스를 복원하고, 끝날 때까지 기다린다.
    pub fn new(data: PathBuf) -> Result<Arc<Self>, String> {
        let engine = Self::prepare(data)?;
        engine.load()?;
        Ok(engine)
    }

    // 창을 띄우는 동안 뒤에서 색인을 읽고, 앱이 꺼져 있던 사이의 변경을 맞춘다.
    pub fn start(data: PathBuf, import_legacy: bool) -> Result<Arc<Self>, String> {
        let engine = Self::prepare(data)?;
        let worker = engine.clone();
        std::thread::Builder::new().name("index-startup".into()).spawn(move || {
            if import_legacy { crate::import_legacy(&worker.data); }
            if worker.load().is_err() { return; }
            std::thread::sleep(START_DELAY);
            for root in worker.roots() {
                if !remote(&root) { worker.reread(&root); }
            }
        }).map_err(|error| error.to_string())?;
        Ok(engine)
    }

    fn prepare(data: PathBuf) -> Result<Arc<Self>, String> {
        fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        let data = data.canonicalize().map_err(|e| e.to_string())?;
        Ok(Arc::new(Self {
            data,
            store: Mutex::new(Store::default()),
            operations: Mutex::new(()),
            history: Default::default(),
            quick_access: Mutex::new(()),
            quick_search_epoch: AtomicU64::new(0),
            progress: Mutex::new(None),
            busy: AtomicUsize::new(0),
            analysis_busy: AtomicBool::new(false),
            analysis_cancel: AtomicBool::new(false),
            analysis_progress: Mutex::new(Value::Null),
            journal: Mutex::new(Journal::empty()),
            checkpoint_write: Mutex::new(()),
            watchers: Mutex::new(HashMap::new()),
            pollers: Mutex::new(HashSet::new()),
            scans: Mutex::new(()),
            readings: Mutex::default(),
            next_reading: AtomicU64::new(0),
            instance: Uuid::new_v4().to_string(),
            waiting: Mutex::new(Some(vec![])),
            startup: Mutex::default(),
            startup_complete: Condvar::new(),
            startup_started: Instant::now(),
            startup_elapsed_ms: AtomicU64::new(0),
            content: Default::default(),
        }))
    }

    // 저장된 색인을 읽고, 읽는 사이에 밀린 변경을 반영한다.
    fn load(self: &Arc<Self>) -> Result<(), String> {
        let restored = self.restore();
        self.startup_elapsed_ms.store(self.startup_started.elapsed().as_millis() as u64, Ordering::Relaxed);
        self.startup.lock().unwrap().index = Some(restored.as_ref().map(|_| ()).map_err(String::clone));
        self.startup_complete.notify_all();
        let damaged = restored?;
        let waiting = self.waiting.lock().unwrap().take().unwrap_or_default();
        if damaged {
            // 색인 파일이 망가졌으면 연결 폴더 목록으로 처음부터 다시 색인한다.
            for root in self.roots() {
                let _ = self.scan(&json!({"id": root.id}));
            }
        } else if !waiting.is_empty() {
            let _operation = self.operations.lock().unwrap();
            let _ = self.refresh(&waiting);
        }
        self.schedule_checkpoint();
        Ok(())
    }

    // 저장 파일을 읽어 색인을 되살린다. 색인 파일이 망가져 다시 색인해야 하면 true를 돌려준다.
    fn restore(self: &Arc<Self>) -> Result<bool, String> {
        index_file::remove_leftovers(&self.data);
        let mut listed = index_file::listed_roots(&self.data);
        let legacy = if listed.is_none() { index_file::legacy_roots(&self.data) } else { None };
        if listed.is_none() && legacy.is_none() {
            index_file::repair(&self.data).into_iter().for_each(|notice| self.tell(&notice));
            listed = index_file::listed_roots(&self.data);
        }
        let current = listed.is_some();
        // 항목을 읽기 전에 연결 폴더부터 알려 탐색창을 바로 쓰게 한다.
        if let Some(roots) = listed.or(legacy) {
            self.open_roots(roots);
        }
        let read = if current { index_file::read(&self.data) } else { index_file::read_legacy(&self.data) };
        let joined = read.and_then(|saved| {
            let (journal, changes) = Journal::load(&self.data, &saved.generation, saved.sequence)?;
            Ok((saved.tables, journal, changes))
        });
        let (tables, journal, changes) = match joined {
            Ok(joined) => joined,
            Err(_) if current => return Ok(true),
            Err(error) => return Err(format!("저장된 색인을 읽지 못했습니다. 앱 데이터 폴더의 index.json을 확인해 주세요. ({error})")),
        };
        if !self.startup.lock().unwrap().roots {
            self.open_roots(tables.iter().map(|table| table.root.clone()).collect());
        }
        let mut index = Index { tables, ..Default::default() };
        index.update(&changes.removed, &changes.entries);
        for root in changes.roots {
            if let Some(table) = index.table_mut(&root.id) {
                table.root.last_indexed = root.last_indexed;
            }
        }
        *self.journal.lock().unwrap() = journal;
        let mut store = self.store.lock().unwrap();
        // 먼저 알린 폴더 정보(감시 상태 등)는 두고 색인에서 정해지는 값만 옮긴다.
        for table in &mut index.tables {
            if let Some(shown) = store.root_mut(&table.root.id) {
                table.root = Root { count: table.records.len(), last_indexed: table.root.last_indexed, skipped: table.root.skipped, ..shown.clone() };
            }
        }
        store.index.tables = index.tables;
        store.version += 1;
        drop(store);
        if !current && self.data.join("index.json").exists() {
            // 이전 형식은 한 번만 읽고 작은 새 형식으로 바꿔 둔다. 실패하면 다음 시작 때 다시 한다.
            let _ = self.replace_table("", None);
        }
        Ok(false)
    }

    // 연결 폴더 목록을 알리고 변경 감시를 시작한다. 이때부터 탐색창과 파일 작업을 쓸 수 있다.
    fn open_roots(self: &Arc<Self>, mut roots: Vec<Root>) {
        for root in &mut roots {
            // 웹 버전/이전 버전의 일반 Windows 경로도 내부 canonical 경로와 맞춘다.
            // 끊긴 네트워크 경로를 확인하느라 시작이 멈추지 않도록 원격 경로는 저장된 값을 그대로 쓴다.
            if !remote(root) {
                if let Ok(path) = Path::new(&root.absolute_path).canonicalize() {
                    root.absolute_path = path.to_string_lossy().into_owned();
                }
            }
            root.name = crate::file_clipboard::path_text(Path::new(&root.name));
        }
        self.store.lock().unwrap().index.set_roots(roots);
        self.startup.lock().unwrap().roots = true;
        self.startup_complete.notify_all();
        for root in self.roots() {
            self.watch(&root);
        }
    }

    // 연결 폴더 목록을 읽을 때까지 기다린다. 탐색창과 파일 작업은 색인을 기다리지 않는다.
    pub fn wait_roots(&self) -> Result<(), String> {
        let state = self.startup_complete.wait_while(self.startup.lock().unwrap(), |state| !state.roots && state.index.is_none()).unwrap();
        if state.roots { Ok(()) } else { state.index.clone().unwrap() }
    }

    // 색인까지 읽을 때까지 기다린다. 검색과 다시 색인하기에 쓴다.
    pub fn wait_ready(&self) -> Result<(), String> {
        let state = self.startup_complete.wait_while(self.startup.lock().unwrap(), |state| state.index.is_none()).unwrap();
        state.index.clone().unwrap()
    }

    // 메인 창에 한 번 알릴 말을 더한다. 어느 창이 먼저 읽었든 상태로 전하므로, 숨은 빠른 검색 창이 받아 사라지지 않는다.
    pub fn tell(&self, notice: &str) {
        let mut startup = self.startup.lock().unwrap();
        startup.notice = Some(startup.notice.take().map_or(notice.into(), |old| format!("{old} {notice}")));
    }

    // 등록된 연결 폴더만 반환한다.
    pub fn roots(&self) -> Vec<Root> {
        self.store.lock().unwrap().index.tables.iter().map(|table| table.root.clone()).collect()
    }
    // 인덱싱 진행 상태와 버전을 전달한다.
    pub fn status(&self) -> Value {
        let startup = self.startup.lock().unwrap();
        let ready = startup.index.as_ref().is_some_and(|result| result.is_ok());
        let error = startup.index.as_ref().and_then(|result| result.as_ref().err());
        let history = self.history.lock().unwrap();
        let (undo, redo) = history.labels();
        json!({"ready":ready,"undo":undo,"redo":redo,"startupError":error,"startupNotice":startup.notice,"startupElapsedMs":self.startup_elapsed_ms.load(Ordering::Relaxed),
        "instanceId":self.instance,"roots":self.roots(),"version":self.store.lock().unwrap().version,
        "scanning":self.busy.load(Ordering::SeqCst)>0,"progress":self.progress.lock().unwrap().clone(),"runtime":"tauri"})
    }
    // 표 하나를 새 표로 바꾸거나(없으면 더하고) None이면 뺀다. 저장에 성공했을 때만 화면에 반영한다.
    fn replace_table(&self, id: &str, table: Option<Table>) -> Result<(), String> {
        let _write = self.checkpoint_write.lock().unwrap();
        let generation = Uuid::new_v4().to_string();
        let (bytes, roots) = {
            let store = self.store.lock().unwrap();
            let mut tables: Vec<&Table> = store.index.tables.iter().filter_map(|old| if old.root.id == id { table.as_ref() } else { Some(old) }).collect();
            if store.index.table(id).is_none() {
                tables.extend(table.as_ref());
            }
            (index_file::encode(&tables, &generation, 0), tables.iter().map(|table| table.root.clone()).collect())
        };
        index_file::write(&self.data, &bytes, roots)?;
        let mut store = self.store.lock().unwrap();
        self.journal.lock().unwrap().reset(&self.data, generation);
        let place = store.index.tables.iter().position(|old| old.root.id == id);
        let old = match (place, table) {
            (Some(at), Some(new)) => Some(std::mem::replace(&mut store.index.tables[at], new)),
            (Some(at), None) => Some(store.index.tables.remove(at)),
            (None, Some(new)) => { store.index.tables.push(new); None }
            (None, None) => None,
        };
        store.version += 1;
        drop(store);
        // 큰 표를 지우는 동안 검색이 기다리지 않게 잠금을 놓은 뒤에 지운다.
        drop(old);
        Ok(())
    }

    // Fold a large journal into a checkpoint while new operations keep appending durable records.
    fn schedule_checkpoint(self: &Arc<Self>) {
        let generation = {
            let mut journal = self.journal.lock().unwrap();
            if journal.bytes < COMPACT_BYTES || journal.pending.is_some() {
                return;
            }
            let generation = journal.generation.clone();
            journal.pending = Some(generation.clone());
            generation
        };
        let weak = Arc::downgrade(self);
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_secs(2));
            let Some(engine) = weak.upgrade() else {
                return;
            };
            let write = engine.checkpoint_write.lock().unwrap();
            let (bytes, roots, sequence) = {
                let store = engine.store.lock().unwrap();
                let journal = engine.journal.lock().unwrap();
                if journal.generation != generation {
                    return;
                }
                if journal.changed.elapsed() < Duration::from_secs(2) {
                    continue;
                }
                let tables: Vec<&Table> = store.index.tables.iter().collect();
                let roots = tables.iter().map(|table| table.root.clone()).collect();
                (index_file::encode(&tables, &generation, journal.sequence), roots, journal.sequence)
            };
            let result = index_file::write(&engine.data, &bytes, roots);
            drop(bytes);
            {
                let mut journal = engine.journal.lock().unwrap();
                if journal.generation == generation {
                    if result.is_ok() {
                        let _ = journal.compact(&engine.data, sequence);
                    }
                    journal.pending = None;
                }
            }
            drop(write);
            // A failed checkpoint leaves the durable journal intact; retry on a later change.
            if result.is_ok() {
                engine.schedule_checkpoint();
            }
            return;
        });
    }

    // 폴더 전체를 읽기 시작한다고 적는다. 같은 폴더를 먼저 읽던 작업에는 폴더 전체가 바뀐 것으로 남긴다.
    fn start_reading(&self, base: &Path) -> u64 {
        let number = self.next_reading.fetch_add(1, Ordering::SeqCst);
        let mut readings = self.readings.lock().unwrap();
        for other in readings.iter_mut().filter(|other| other.base == base) {
            other.changed.insert(base.into());
        }
        readings.push(Reading { number, base: base.into(), changed: HashSet::new() });
        number
    }

    // 폴더 전체 읽기를 마치고, 읽는 동안 바뀐 경로를 돌려준다.
    fn end_reading(&self, number: u64) -> HashSet<PathBuf> {
        let mut readings = self.readings.lock().unwrap();
        let place = readings.iter().position(|reading| reading.number == number);
        place.map(|at| readings.swap_remove(at).changed).unwrap_or_default()
    }

    // 바뀐 경로를 그 폴더를 읽고 있는 작업에 알린다.
    fn note(&self, paths: &[PathBuf]) {
        for reading in self.readings.lock().unwrap().iter_mut() {
            reading.changed.extend(paths.iter().filter(|path| path.starts_with(&reading.base)).cloned());
        }
    }

    // 진행 표시를 지운다. 새로 색인하는 폴더가 있으면 그 표시를 남긴다.
    fn clear_progress(&self) {
        if self.busy.load(Ordering::SeqCst) == 0 {
            *self.progress.lock().unwrap() = None;
        }
    }

    // 폴더를 순회하며 표에 항목을 더하고, 읽지 못했거나 링크라서 건너뛴 수를 돌려준다.
    fn collect(&self, table: &mut Table, start: &Path) -> usize {
        let root = table.root.clone();
        let base = Path::new(&root.absolute_path);
        let mut skipped = 0;
        for item in WalkDir::new(start)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !excluded(e.path(), &self.data)&&!user_excluded(&root,e.path()))
        {
            let Ok(item) = item else {
                skipped += 1;
                continue;
            };
            if item.path() == base {
                continue;
            }
            let kind = item.file_type();
            let metadata = if kind.is_file() || kind.is_dir() { item.metadata().ok() } else { None };
            let Some(metadata) = metadata else {
                skipped += 1;
                continue;
            };
            let Ok(relative) = item.path().strip_prefix(base) else { continue };
            let relative = relative.to_string_lossy().replace('\\', "/");
            let (parent, name) = crate::table::split(&relative);
            let folder = table.folder(parent);
            let stored = if kind.is_dir() { DIRECTORY } else { 0 }
                | if native_hidden(name, &metadata) { HIDDEN } else { 0 }
                | if metadata.permissions().readonly() { READONLY } else { 0 };
            let size = if kind.is_dir() { 0 } else { metadata.len() };
            let time = |time: std::io::Result<SystemTime>| millis(time).unwrap_or(0);
            table.push_record(Record::new(name, folder, stored, size, time(metadata.modified()), time(metadata.created()), time(metadata.accessed())));
            if table.records.len() % 512 == 0 {
                *self.progress.lock().unwrap() = Some(
                    json!({"rootId":root.id,"count":table.records.len(),"directory":item.path().to_string_lossy()}),
                );
            }
        }
        table.settle();
        skipped
    }

    // 폴더 전체를 새로 색인한다. 오래 걸릴 수 있으므로 읽는 동안에는 파일 작업을 막지 않는다.
    pub fn scan(self: &Arc<Self>, payload: &Value) -> Result<Root, String> {
        let _scan = self.scans.lock().unwrap();
        self.busy.fetch_add(1, Ordering::SeqCst);
        let result = self.scan_folder(payload);
        self.busy.fetch_sub(1, Ordering::SeqCst);
        self.clear_progress();
        crate::content::retry_now(self);
        result
    }
    // 폴더를 처음부터 읽어 색인을 만들고, 다 읽은 결과만 반영한다.
    fn scan_folder(self: &Arc<Self>, payload: &Value) -> Result<Root, String> {
        let existing = payload
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| self.roots().into_iter().find(|r| r.id == id));
        let requested = existing
            .as_ref()
            .map(|r| r.absolute_path.as_str())
            .or_else(|| payload.get("absolutePath").and_then(Value::as_str))
            .ok_or("폴더 경로를 선택해 주세요.")?;
        if !Path::new(requested).is_absolute() {
            return Err("폴더의 절대 경로가 필요합니다.".into());
        }
        let absolute = crate::volumes::real_path(Path::new(requested))
            .map_err(|e| format!("폴더를 열 수 없습니다: {e}. 네트워크 드라이브는 운영체제에서 연결(로그인)된 상태인지 확인해 주세요."))?;
        if !absolute.is_dir() || excluded(&absolute, &self.data) {
            return Err("연결할 수 없는 폴더입니다.".into());
        }
        let old = self
            .roots()
            .into_iter()
            .find(|r| Path::new(&r.absolute_path) == absolute);
        let connected = old.is_some();
        let excluded_paths=if let Some(rules)=payload.get("excludedPaths"){
            let rules:Vec<String>=serde_json::from_value(rules.clone()).map_err(|_|"제외 폴더 목록이 올바르지 않습니다.")?;
            if rules.len()>128{return Err("제외 폴더는 연결 폴더당 128개까지 지정할 수 있습니다.".into());}
            let mut normalized=vec![];
            for rule in rules{
                let rule=rule.trim().replace('\\',"/").trim_end_matches('/').to_owned();
                if rule.is_empty()||rule.contains(':')||rule.starts_with('/')||rule.len()>32760||rule.split('/').any(|part|part.is_empty()||part=="."||part=="..") {return Err("연결 폴더 안의 상대 폴더 경로를 입력하세요. 상위 경로(..)는 사용할 수 없습니다.".into());}
                if !normalized.contains(&rule){normalized.push(rule);}
            }
            normalized
        }else{old.as_ref().map_or_else(Vec::new,|root|root.excluded_paths.clone())};
        let mut root = Root {
            id: old.map_or_else(|| Uuid::new_v4().to_string(), |r| r.id),
            name: absolute.file_name().map_or_else(
                || crate::file_clipboard::path_text(&absolute),
                |v| v.to_string_lossy().to_string(),
            ),
            absolute_path: absolute.to_string_lossy().to_string(),
            count: 0,
            last_indexed: now(),
            skipped: 0,
            watch_error: None,
            excluded_paths,
            volume: crate::volumes::kind(&absolute).into(),
            refresh_minutes: None,
            browse: false,
        };
        if crate::volumes::is_remote(&root.volume) {
            root.refresh_minutes = Some(crate::volumes::NETWORK_REFRESH_MINUTES);
        }
        *self.progress.lock().unwrap() =
            Some(json!({"rootId":root.id,"count":0,"directory":root.name}));
        // 감시를 먼저 시작해야 읽는 동안 바뀐 파일도 알 수 있다.
        let reading = self.start_reading(&absolute);
        self.watch(&root);
        // 드라이브 전체를 연결했고 관리자 권한이 있으면 NTFS MFT를 한 번에 읽고, 아니면 폴더를 순회한다.
        let fast = if crate::ntfs::eligible(&absolute) {
            let data = self.data.clone();
            let progress = |count: usize| *self.progress.lock().unwrap() = Some(json!({"rootId":root.id,"count":count,"directory":"NTFS 파일 표 읽는 중"}));
            crate::ntfs::collect(&root, &absolute, &|path| excluded(path, &data) || user_excluded(&root, path), &progress)
        } else {
            None
        };
        let mut table = Table::new(root.clone());
        root.skipped = match fast {
            Some((entries, skipped)) => {
                entries.iter().for_each(|entry| table.push(entry));
                table.settle();
                skipped
            }
            None => self.collect(&mut table, &absolute),
        };
        root.count = table.records.len();
        table.root = root.clone();
        self.land(table, connected, reading)?;
        Ok(root)
    }

    // 다 읽은 표에 읽는 동안 바뀐 곳을 반영해 색인에 넣는다. 파일 작업은 이때만 잠깐 기다린다.
    fn land(self: &Arc<Self>, mut table: Table, connected: bool, reading: u64) -> Result<(), String> {
        let root = table.root.clone();
        let operation = self.operations.lock().unwrap();
        let mut changed = self.end_reading(reading);
        // 알림이 넘쳐 무엇이 바뀌었는지 모를 때는 아는 곳만 맞춰 넣고, 뒤에서 전체를 한 번 더 읽는다.
        let again = changed.remove(Path::new(&root.absolute_path));
        // 읽는 동안 연결을 해제했으면 되살리지 않는다.
        let landed = if connected && self.root_by_id(&root.id).is_none() {
            Err("색인하는 동안 연결이 해제되었습니다.".into())
        } else {
            self.catch_up(&mut table, &changed);
            self.replace_table(&root.id, Some(table))
        };
        if let Err(error) = landed {
            // 연결되지 않은 폴더면 미리 시작한 감시·주기 확인을 거둔다.
            if self.root_by_id(&root.id).is_none() {
                self.watchers.lock().unwrap().remove(&root.id);
                self.pollers.lock().unwrap().remove(&root.id);
            }
            return Err(error);
        }
        drop(operation);
        if again {
            let engine = self.clone();
            std::thread::spawn(move || engine.reread(&root));
            return Ok(());
        }
        // 감시를 시작하지 못했으면 한 번 더 해 보고, 그래도 안 되면 연결 폴더에 이유를 남긴다.
        self.watch(&root);
        Ok(())
    }

    // 원본 파일은 남기고 연결 정보만 제거한다.
    pub fn remove(&self, id: &str) -> Result<(), String> {
        let _operation = self.operations.lock().unwrap();
        self.replace_table(id, None)?;
        self.watchers.lock().unwrap().remove(id);
        self.pollers.lock().unwrap().remove(id);
        Ok(())
    }

    // 연결 폴더 또는 탐색 전용 위치를 id로 찾는다.
    pub fn root_by_id(&self, id: &str) -> Option<Root> {
        if id.starts_with(crate::volumes::PLACE_PREFIX) {
            return crate::volumes::place(id);
        }
        self.store.lock().unwrap().index.table(id).map(|table| table.root.clone())
    }

    // 탐색 전용 위치(드라이브·볼륨·홈)의 경로는 색인 확인 없이 디스크에서 바로 확인한다.
    fn resolve_place(&self, location: &Location) -> Result<PathBuf, String> {
        let root = crate::volumes::place(&location.root_id).ok_or("열 수 없는 위치입니다. 드라이브가 분리되었는지 확인해 주세요.")?;
        let relative = Path::new(&location.path);
        if relative.is_absolute()
            || location.path.contains('\\')
            || relative.components().any(|c| !matches!(c, Component::Normal(_)))
            || location.path.split('/').any(|p| p == "." || p == ".." || p == ".every-directory-trash" || p.starts_with(".ed-work-"))
        {
            return Err("올바른 경로가 필요합니다.".into());
        }
        // 드라이브 전체를 보는 위치이므로 /var·/tmp 같은 링크 경로도 입력한 표기 그대로 따라간다.
        // 실제 경로로 바꾸지 않아야 목록 항목의 경로가 주소 표기와 어긋나지 않는다.
        let absolute = PathBuf::from(&root.absolute_path).join(relative);
        fs::metadata(&absolute).map_err(|e| e.to_string())?;
        Ok(absolute)
    }

    // 연결 폴더 안의 실제 파일 경로로 바꾼다. 색인이 아니라 디스크에서 확인하므로 방금 만든 파일도 바로 쓸 수 있다.
    // 탐색 전용 위치는 resolve_place로 넘긴다.
    pub fn resolve(&self, location: &Location) -> Result<PathBuf, String> {
        if location.root_id.starts_with(crate::volumes::PLACE_PREFIX) {
            return self.resolve_place(location);
        }
        let root = self.root_by_id(&location.root_id).ok_or("연결되지 않은 폴더입니다.")?;
        let relative = Path::new(&location.path);
        let base = PathBuf::from(&root.absolute_path);
        if relative.is_absolute()
            || location.path.contains('\\')
            || relative
                .components()
                .any(|c| !matches!(c, Component::Normal(_)))
            || location.path.split('/').any(|p| p == "." || p == "..")
            || excluded(&base.join(relative), &self.data)
        {
            return Err("연결 폴더 안의 올바른 경로가 필요합니다.".into());
        }
        let mut current = base.clone();
        for part in relative.components() {
            current.push(part);
            let metadata = fs::symlink_metadata(&current).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    format!("항목을 찾을 수 없습니다: {}. 이름이 바뀌었거나 옮겨졌는지 확인해 주세요.", location.path)
                } else {
                    error.to_string()
                }
            })?;
            if metadata.file_type().is_symlink() {
                return Err("심볼릭 링크는 제외합니다.".into());
            }
        }
        let absolute = crate::volumes::real_path(&current).map_err(|e| e.to_string())?;
        // 웹 버전이 저장한 \\서버\공유처럼 실제 경로 표기(\\?\UNC\…)와 다른 기준 경로도 실제 경로로 맞춰 비교한다.
        if !absolute.starts_with(&base)
            && !crate::volumes::real_path(&base).is_ok_and(|real| absolute.starts_with(real))
        {
            return Err("연결 폴더 밖에 접근할 수 없습니다.".into());
        }
        Ok(absolute)
    }

    // 변경된 경로의 하위 항목만 다시 읽어 인덱스를 갱신한다.
    // 색인을 아직 읽는 중이면 경로만 적어 두고, 다 읽은 뒤에 반영한다.
    pub fn refresh(self: &Arc<Self>, paths: &[PathBuf]) -> Result<(), String> {
        if let Some(waiting) = self.waiting.lock().unwrap().as_mut() {
            waiting.extend_from_slice(paths);
            return Ok(());
        }
        self.note(paths);
        self.apply(self.gather(&self.roots(), paths))
    }

    // 폴더 전체를 읽는 동안 바뀐 곳만 다시 읽어 표를 지금 디스크와 맞춘다.
    // 낡은 모습이 잠깐이라도 검색에 나오지 않게, 표를 색인에 넣기 전에 한다.
    fn catch_up(&self, table: &mut Table, changed: &HashSet<PathBuf>) {
        for (relatives, fresh) in self.gather(&[table.root.clone()], &Vec::from_iter(changed.iter().cloned())) {
            let (removed, entries) = table.diff(&relatives, &fresh);
            table.update(removed.iter().map(String::as_str), &entries);
        }
    }

    // 연결 폴더마다 변경된 경로를 디스크에서 다시 읽는다. 색인은 바꾸지 않는다.
    fn gather(&self, roots: &[Root], paths: &[PathBuf]) -> Gathered {
        let paths: Vec<PathBuf> = paths
            .iter()
            .map(|path| {
                let mut ancestor = path.parent().unwrap_or(path);
                let mut tail = vec![path.file_name().unwrap_or_default().to_os_string()];
                loop {
                    if let Ok(mut absolute) = crate::volumes::real_path(ancestor) {
                        for part in tail.iter().rev() {
                            absolute.push(part);
                        }
                        break absolute;
                    }
                    if let Some(parent) = ancestor.parent() {
                        tail.push(ancestor.file_name().unwrap_or_default().to_os_string());
                        ancestor = parent;
                    } else {
                        break path.clone();
                    }
                }
            })
            .collect();
        let mut gathered = vec![];
        for root in roots {
            let base = Path::new(&root.absolute_path);
            let mut changed: Vec<PathBuf> = paths
                .iter()
                .filter(|p| p.starts_with(base) && !excluded(p, &self.data)&&!user_excluded(root,p))
                .cloned()
                .collect();
            if changed.is_empty() {
                continue;
            }
            // 폴더 안의 경로는 그 폴더 바로 뒤에 놓이므로, 앞 경로에 든 것을 빼면 바깥쪽 경로만 남는다.
            changed.sort_unstable();
            changed.dedup_by(|path, outer| path.starts_with(outer));
            let relative = |path: &Path| path.strip_prefix(base).unwrap().to_string_lossy().replace('\\', "/");
            let mut relatives = vec![];
            let mut table = Table::new(root.clone());
            let mut read = HashSet::new();
            for path in changed {
                relatives.push(relative(&path));
                if !fs::symlink_metadata(&path).is_ok_and(|metadata| !metadata.file_type().is_symlink()) {
                    continue;
                }
                // 대소문자나 한글 표기만 바꾼 뒤에는 옛 이름으로도 파일이 열린다. 디스크에 적힌 이름으로 읽는다.
                let real = crate::volumes::real_path(&path).ok().and_then(|real| real.file_name().map(|name| path.with_file_name(name))).unwrap_or(path);
                if read.insert(real.clone()) {
                    relatives.push(relative(&real));
                    self.collect(&mut table, &real);
                }
            }
            gathered.push((relatives, table));
        }
        gathered
    }

    // 다시 읽은 항목과 색인을 비교해 바뀐 부분만 기록하고 반영한다.
    fn apply(self: &Arc<Self>, gathered: Gathered) -> Result<(), String> {
        let mut store = self.store.lock().unwrap();
        let mut mutation = Mutation::default();
        for (relatives, fresh) in gathered {
            let Some(table) = store.index.table(&fresh.root.id) else { continue };
            let (removed, entries) = table.diff(&relatives, &fresh);
            if removed.is_empty() && entries.is_empty() {
                continue;
            }
            mutation.roots.push(Root { last_indexed: now(), ..table.root.clone() });
            mutation.removed.extend(removed.iter().map(|path| format!("{}:{path}", fresh.root.id)));
            mutation.entries.extend(entries);
        }
        // Duplicate OS notifications do not clone, serialize, or rebuild the index.
        if mutation.roots.is_empty() {
            return Ok(());
        }
        self.journal.lock().unwrap().append(&self.data, &mutation)?;
        store.index.update(&mutation.removed, &mutation.entries);
        for root in &mutation.roots {
            if let Some(root_now) = store.root_mut(&root.id) {
                root_now.last_indexed = root.last_indexed;
            }
        }
        store.version += 1;
        drop(store);
        self.schedule_checkpoint();
        Ok(())
    }

    // 연결 폴더 전체를 다시 읽어 색인과 맞춘다. 읽는 동안에는 파일 작업을 막지 않고, 반영할 때만 잠깐 막는다.
    fn reread(self: &Arc<Self>, root: &Root) {
        // 제외 폴더 등이 바뀌었을 수 있어 지금의 연결 폴더 정보로 읽는다.
        let Some(root) = self.root_by_id(&root.id) else { return };
        let path = PathBuf::from(&root.absolute_path);
        let reading = self.start_reading(&path);
        let mut gathered = self.gather(&[root], std::slice::from_ref(&path));
        self.clear_progress();
        let _operation = self.operations.lock().unwrap();
        let changed = self.end_reading(reading);
        // 읽는 도중 연결이 끊겼으면 읽지 못한 항목을 지운 것으로 처리하지 않도록 버린다.
        // 같은 폴더를 더 늦게 읽기 시작한 작업이 있으면 그 결과가 더 새것이므로 맡긴다.
        if !path.is_dir() || changed.contains(&path) {
            return;
        }
        gathered.iter_mut().for_each(|(_, table)| self.catch_up(table, &changed));
        let _ = self.apply(gathered);
    }

    // 운영체제 변경 이벤트를 묶어 증분 갱신한다.
    fn watch(self: &Arc<Self>, root: &Root) {
        if remote(root) {
            // 네트워크 드라이브는 감시 등록이 오래 걸리거나 다른 PC의 변경을 놓칠 수 있어 별도 스레드에서 주기 확인과 함께 시작한다.
            self.set_refresh_minutes(&root.id, Some(crate::volumes::NETWORK_REFRESH_MINUTES));
            if !self.pollers.lock().unwrap().insert(root.id.clone()) {
                return;
            }
            let engine = Arc::downgrade(self);
            let root = root.clone();
            std::thread::spawn(move || {
                if let Some(engine) = engine.upgrade() {
                    engine.start_watcher(&root);
                }
                Self::poll_remote(engine, root);
            });
            return;
        }
        self.start_watcher(root);
        if root.volume.is_empty() {
            // 이전 버전에서 연결한 폴더는 종류를 백그라운드에서 판별하고, 네트워크면 주기 확인을 켠다.
            let engine = Arc::downgrade(self);
            let mut root = root.clone();
            std::thread::spawn(move || {
                root.volume = crate::volumes::kind(Path::new(&root.absolute_path)).into();
                let Some(strong) = engine.upgrade() else { return };
                if let Some(saved) = strong.store.lock().unwrap().root_mut(&root.id) {
                    saved.volume = root.volume.clone();
                }
                if crate::volumes::is_remote(&root.volume) {
                    strong.set_refresh_minutes(&root.id, Some(crate::volumes::NETWORK_REFRESH_MINUTES));
                    if !strong.pollers.lock().unwrap().insert(root.id.clone()) {
                        return;
                    }
                    drop(strong);
                    Self::poll_remote(engine, root);
                }
            });
        }
    }

    // 운영체제 변경 알림을 등록하고, 실패하면 연결 폴더에 이유를 남긴다.
    fn start_watcher(self: &Arc<Self>, root: &Root) {
        // 끊긴 공유 폴더의 감시 등록은 오래 걸릴 수 있어, 등록하는 동안 다른 폴더를 막지 않도록 잠금을 놓는다.
        if self.watchers.lock().unwrap().contains_key(&root.id) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let mut watcher = match notify::recommended_watcher(move |event| {
            let _ = tx.send(event);
        }) {
            Ok(w) => w,
            Err(_) => return,
        };
        if let Err(error) = watcher.watch(Path::new(&root.absolute_path), RecursiveMode::Recursive)
        {
            if let Some(saved) = self.store.lock().unwrap().root_mut(&root.id) {
                saved.watch_error = Some(if crate::volumes::is_remote(&root.volume) {
                    format!("실시간 감시를 지원하지 않는 드라이브라 {}분마다 변경을 확인합니다. ({error})", crate::volumes::NETWORK_REFRESH_MINUTES)
                } else {
                    error.to_string()
                });
            }
            return;
        }
        {
            let mut watchers = self.watchers.lock().unwrap();
            // 등록하는 사이 같은 폴더의 감시가 먼저 시작됐거나, 네트워크 폴더의 연결이 해제됐으면 이번 감시는 버린다.
            if watchers.contains_key(&root.id) || (remote(root) && !self.pollers.lock().unwrap().contains(&root.id)) {
                return;
            }
            watchers.insert(root.id.clone(), watcher);
        }
        let engine = Arc::downgrade(self);
        let root = root.clone();
        let root_path = PathBuf::from(&root.absolute_path);
        std::thread::spawn(move || {
            while let Ok(event) = rx.recv() {
                let Some(engine) = engine.upgrade() else {
                    break;
                };
                let mut paths = vec![];
                let push_event =
                    |event: notify::Result<notify::Event>, paths: &mut Vec<PathBuf>| match event {
                        Ok(e) => {
                            if !e.need_rescan()&&(e.kind.is_access()||matches!(e.kind,notify::EventKind::Modify(notify::event::ModifyKind::Metadata(notify::event::MetadataKind::AccessTime)))){return;}
                            if e.need_rescan() {
                                paths.push(root_path.clone());
                            } else if !matches!(e.kind, notify::EventKind::Access(_)) {
                                paths.extend(e.paths);
                            }
                        }
                        Err(_) => paths.push(root_path.clone()),
                    };
                push_event(event, &mut paths);
                // 계속 쓰이는 파일(로그 등)이 있어도 다른 변경이 밀리지 않게 끝을 정해 둔다.
                let limit = Instant::now() + LONGEST;
                while paths.len() <= 1000 && Instant::now() < limit {
                    let Ok(event) = rx.recv_timeout(QUIET) else { break };
                    push_event(event, &mut paths);
                }
                paths.retain(|p| !excluded(p, &engine.data));
                if paths.contains(&root_path) {
                    // 알림이 넘치면 전체를 다시 읽는다. 오래 걸릴 수 있어 파일 작업을 막지 않는 방법을 쓴다.
                    engine.reread(&root);
                } else if !paths.is_empty() {
                    let operation = engine.operations.lock().unwrap();
                    let _ = engine.refresh(&paths);
                    drop(operation);
                    engine.clear_progress();
                }
            }
        });
    }

    // 연결 폴더의 주기 확인 간격을 기록해 화면에 표시한다.
    fn set_refresh_minutes(&self, id: &str, minutes: Option<u32>) {
        if let Some(root) = self.store.lock().unwrap().root_mut(id) {
            root.refresh_minutes = minutes;
        }
    }

    // 네트워크 드라이브는 실시간 알림과 별개로 주기적으로 다시 읽어 다른 PC의 변경을 반영한다.
    // 한 번 읽는 데 오래 걸리면 간격을 늘리고, 연결이 끊겼을 때는 마지막 색인을 유지한다.
    // 공유 폴더를 읽는 동안에는 파일 작업 잠금을 잡지 않고, 반영할 때만 잠깐 잡는다.
    fn poll_remote(engine: std::sync::Weak<Self>, root: Root) {
        let minimum = Duration::from_secs(crate::volumes::NETWORK_REFRESH_MINUTES as u64 * 60);
        // 앱이 꺼져 있던 동안의 변경은 색인을 읽은 뒤 바로 확인한다. 지금 처음 색인하는 폴더는 다음 차례부터 본다.
        let mut interval = match engine.upgrade() {
            Some(engine) if engine.wait_ready().is_err() => return,
            Some(engine) if engine.root_by_id(&root.id).is_some() => START_DELAY,
            _ => minimum,
        };
        loop {
            std::thread::sleep(std::mem::replace(&mut interval, minimum));
            let Some(engine) = engine.upgrade() else { break };
            // 연결을 해제하면 끝낸다. 첫 색인이 아직 끝나지 않았으면 다음 차례에 확인하고,
            // 색인 중인 작업도 없는데 연결 폴더가 없으면(첫 색인 실패) 끝낸다.
            if !engine.pollers.lock().unwrap().contains(&root.id) {
                break;
            }
            if !engine.roots().iter().any(|item| item.id == root.id) {
                if engine.busy.load(Ordering::SeqCst) == 0 {
                    engine.pollers.lock().unwrap().remove(&root.id);
                    break;
                }
                continue;
            }
            let path = PathBuf::from(&root.absolute_path);
            let offline = !path.is_dir();
            engine.set_offline(&root.id, offline);
            if offline {
                continue;
            }
            let started = std::time::Instant::now();
            engine.reread(&root);
            if !path.is_dir() {
                engine.set_offline(&root.id, true);
                continue;
            }
            interval = (started.elapsed() * 10).clamp(minimum, Duration::from_secs(60 * 60));
            engine.set_refresh_minutes(&root.id, Some((interval.as_secs() / 60) as u32));
        }
    }

    // 네트워크 위치에 연결할 수 없는지 연결 폴더에 표시하거나 지운다.
    fn set_offline(&self, id: &str, offline: bool) {
        const MESSAGE: &str = "네트워크 위치에 연결할 수 없어 마지막 색인을 표시합니다. 다시 연결되면 자동으로 갱신합니다.";
        if let Some(root) = self.store.lock().unwrap().root_mut(id) {
            if offline {
                root.watch_error = Some(MESSAGE.into());
            } else if root.watch_error.as_deref() == Some(MESSAGE) {
                root.watch_error = None;
            }
        }
    }

    // 주소에 입력한 폴더를 디스크의 실제 표기로 맞춘다(Windows·macOS에서는 대소문자가 달라도 같은 폴더다).
    pub fn directory_location(&self, location: &Location) -> Result<Location, String> {
        let absolute = self.resolve(location)?;
        if !absolute.is_dir() {
            return Err("폴더 경로를 입력해 주세요.".into());
        }
        let root = self.root_by_id(&location.root_id).ok_or("연결되지 않은 폴더입니다.")?;
        // 탐색 전용 위치는 링크를 따라가므로 입력한 표기를 그대로 둔다.
        if root.browse {
            return Ok(location.clone());
        }
        let base = PathBuf::from(&root.absolute_path);
        let relative = absolute.strip_prefix(&base).ok().map(Path::to_path_buf).or_else(|| Some(absolute.strip_prefix(crate::volumes::real_path(&base).ok()?).ok()?.to_path_buf()));
        let path = relative.map_or_else(|| location.path.clone(), |path| path.to_string_lossy().replace('\\', "/"));
        Ok(Location { root_id: location.root_id.clone(), path })
    }

    // 폴더의 직접 자식만 정렬해 탐색창에 전달한다.
    pub fn list(&self, location: &Location) -> Result<Vec<Entry>, String> {
        let directory=self.resolve(location)?;
        let root=self.root_by_id(&location.root_id).ok_or("연결되지 않은 폴더입니다.")?;
        let mut entries=vec![];
        for item in fs::read_dir(directory).map_err(|error|error.to_string())?{
            let Ok(item)=item else{continue};let path=item.path();
            // 탐색 전용 위치는 .git·node_modules도 그대로 보여 주고 앱 데이터 폴더만 감춘다.
            if if root.browse{path.starts_with(&self.data)}else{excluded(&path,&self.data)}{continue;}
            let Ok(metadata)=fs::symlink_metadata(&path) else{continue};
            if metadata.file_type().is_symlink()||(!metadata.is_file()&&!metadata.is_dir()){continue;}
            if let Some(entry)=entry_metadata(&root,&path,&metadata){entries.push(entry);}
        }
        entries.sort_by(|a, b| {
            (b.kind == "directory")
                .cmp(&(a.kind == "directory"))
                .then_with(|| normalize(&a.name).cmp(&normalize(&b.name)))
        });
        Ok(entries)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_hidden_tests {
    use super::*;

    // Finder에서 숨긴 파일(chflags hidden)과 점 이름 파일을 숨김으로 읽는다.
    #[test]
    fn finder_hidden_flag_and_dot_names_are_hidden() {
        let dir = std::env::temp_dir().join(format!("ed-hidden-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (plain, flagged, dotted) = (dir.join("보이는.txt"), dir.join("숨긴.txt"), dir.join(".점.txt"));
        for file in [&plain, &flagged, &dotted] { fs::write(file, "x").unwrap(); }
        assert!(std::process::Command::new("chflags").arg("hidden").arg(&flagged).status().unwrap().success());
        let hidden = |path: &Path| native_hidden(&path.file_name().unwrap().to_string_lossy(), &fs::metadata(path).unwrap());
        assert!(!hidden(&plain));
        assert!(hidden(&flagged));
        assert!(hidden(&dotted));
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    // 0.13 이하가 저장하던 형식의 색인 파일을 만든다.
    fn saved_index(data: &Path, root: &Path, count: usize) {
        fs::create_dir_all(root).unwrap();
        let entries = (0..count).map(|n| Entry {
            id: format!("root:Reports/{n:06}/업무 보고서 {n:06}.txt"), root_id: "root".into(), name: format!("업무 보고서 {n:06}.txt"),
            path: format!("Reports/{n:06}/업무 보고서 {n:06}.txt"), parent: format!("Reports/{n:06}"),
            kind: "file".into(), extension: "txt".into(), size: Some(128), modified: 1, hidden: false, created: None, accessed: None, readonly: false,
        }).collect();
        let root = Root { id: "root".into(), name: "Fixture".into(), absolute_path: root.to_string_lossy().into_owned(), count, last_indexed: 1, ..Default::default() };
        write_json(&data.join("index.json"), &DiskIndex { format: 1, generation: String::new(), sequence: 0, snapshots: vec![Snapshot { root, entries }] }).unwrap();
    }

    // 요청을 다른 스레드에서 보내고 응답 통로를 돌려준다.
    fn send(engine: &Arc<Engine>, kind: &'static str, payload: Value) -> mpsc::Receiver<Result<Value, String>> {
        let (tx, rx) = mpsc::channel();
        let engine = engine.clone();
        std::thread::spawn(move || tx.send(crate::dispatch(&engine, kind, payload)));
        rx
    }

    #[test]
    fn old_index_file_is_converted_once_and_keeps_every_entry() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        saved_index(&data, &temp.path().join("files"), 100);
        let engine = Engine::new(data.clone()).unwrap();
        assert_eq!((engine.roots()[0].count, engine.store.lock().unwrap().index.len()), (100, 100));
        // 새 형식의 폴더 목록과 색인 파일로 나뉘고, 다시 열어도 같은 항목이 나온다.
        assert_eq!(index_file::listed_roots(&engine.data).unwrap()[0].count, 100);
        let entries = |engine: &Engine| engine.store.lock().unwrap().index.entries().collect::<Vec<_>>();
        let reopened = Engine::new(data).unwrap();
        assert_eq!(entries(&reopened), entries(&engine));
    }

    #[test]
    fn folders_and_file_work_are_available_before_the_index_is_read() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        fs::create_dir_all(files.join("보관")).unwrap();
        fs::write(files.join("원본.txt"), "내용").unwrap();
        let data = temp.path().join("data");
        let id = Engine::new(data.clone()).unwrap().scan(&json!({"absolutePath": files})).unwrap().id;
        // 연결 폴더 목록까지만 읽은 상태를 만든다.
        let engine = Engine::prepare(data).unwrap();
        engine.open_roots(index_file::listed_roots(&engine.data).unwrap());
        assert_eq!(engine.status()["ready"], false);
        let roots = send(&engine, "init", json!({})).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!((roots[0]["id"].as_str().unwrap(), roots[0]["count"].as_u64().unwrap()), (id.as_str(), 2));
        let listed = send(&engine, "list", json!({"rootId": id, "path": ""})).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(listed.as_array().unwrap().len(), 2);
        send(&engine, "operation", json!({"action":"copy","entries":[{"rootId":id,"path":"원본.txt"}],"destination":{"rootId":id,"path":"보관"}})).recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        // 검색은 색인을 다 읽을 때까지 기다렸다가, 그사이 복사한 파일까지 찾는다.
        let search = send(&engine, "search", json!({"query": "원본"}));
        assert!(search.recv_timeout(Duration::from_millis(80)).is_err());
        engine.load().unwrap();
        assert!(search.recv_timeout(Duration::from_secs(5)).unwrap().unwrap()["total"].as_u64().unwrap() >= 1);
        assert_eq!(crate::dispatch(&engine, "search", json!({"query": "원본"})).unwrap()["total"], 2);
    }

    #[test]
    fn folders_from_an_older_version_are_shown_before_its_entries_are_read() {
        // 이전 형식은 항목까지 다 읽으려면 오래 걸린다. 항목이 망가져 끝내 읽지 못해도 연결 폴더는 먼저 연다.
        let temp = tempfile::tempdir().unwrap();
        let (files, data) = (temp.path().join("files"), temp.path().join("data"));
        fs::create_dir_all(&files).unwrap();
        fs::create_dir(&data).unwrap();
        fs::write(files.join("원본.txt"), "내용").unwrap();
        let root = json!({"id":"r","name":"files","absolutePath":files.canonicalize().unwrap(),"count":1,"lastIndexed":1,"skipped":0});
        let old = |entries: Value| json!({"format":1,"snapshots":[{"root":root,"entries":entries}]}).to_string();
        fs::write(data.join("index.json"), old(json!([{"항목":"아님"}]))).unwrap();
        let engine = Engine::prepare(data.clone()).unwrap();
        assert!(engine.load().is_err());
        assert_eq!(engine.list(&Location { root_id: "r".into(), path: String::new() }).unwrap()[0].name, "원본.txt");
        assert!(crate::dispatch(&engine, "remove", json!("r")).is_err());
        // 정상 파일이면 항목까지 옮기고, 다음부터는 새 형식으로 읽는다.
        fs::write(data.join("index.json"), old(json!([{"id":"r:원본.txt","rootId":"r","name":"원본.txt","path":"원본.txt","parent":"","kind":"file","extension":"txt","size":6,"modified":1}]))).unwrap();
        assert_eq!(crate::dispatch(&Engine::new(data.clone()).unwrap(), "search", json!({"query": "원본"})).unwrap()["total"], 1);
        assert_eq!(index_file::listed_roots(&data).unwrap().len(), 1);
    }

    #[test]
    fn broken_folder_list_is_restored_from_the_index_file() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        fs::create_dir_all(files.join("제외")).unwrap();
        fs::write(files.join("보고서.txt"), "1").unwrap();
        let data = temp.path().join("data");
        let id = Engine::new(data.clone()).unwrap().scan(&json!({"absolutePath": files, "excludedPaths": ["제외"]})).unwrap().id;
        let list = data.join("index.json");
        for broken in [Some(""), Some("{incomplete"), Some(r#"{"format":1}"#), None] {
            match broken {
                Some(text) => fs::write(&list, text).unwrap(),
                None => fs::remove_file(&list).unwrap(),
            }
            let engine = Engine::new(data.clone()).unwrap();
            let roots = engine.roots();
            assert_eq!((roots.len(), &roots[0].id, &roots[0].excluded_paths[..]), (1, &id, &["제외".to_string()][..]), "{broken:?}");
            assert_eq!(engine.store.lock().unwrap().index.len(), 1);
            assert!(engine.status()["startupNotice"].is_null());
            assert_eq!(index_file::listed_roots(&data).unwrap().len(), 1);
        }
    }

    #[test]
    fn app_starts_empty_when_the_list_and_the_index_are_both_broken() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        fs::create_dir(&data).unwrap();
        fs::write(data.join("index.json"), "{incomplete").unwrap();
        fs::write(data.join(index_file::FILE), "broken").unwrap();
        let engine = Engine::start(data.clone(), false).unwrap();
        engine.wait_ready().unwrap();
        // 손상된 파일은 남겨 두고 이유를 알리며, 폴더를 다시 연결해 쓸 수 있다.
        assert!(engine.status()["startupNotice"].as_str().unwrap().contains("index-damaged.json"));
        assert_eq!(fs::read_to_string(data.join("index-damaged.json")).unwrap(), "{incomplete");
        crate::dispatch(&engine, "scan", json!({"absolutePath": temp.path().canonicalize().unwrap()})).unwrap();
        assert_eq!(Engine::new(data).unwrap().roots().len(), 1);
    }

    #[test]
    fn a_list_saved_by_a_newer_version_is_left_alone() {
        let temp = tempfile::tempdir().unwrap();
        let list = temp.path().join("index.json");
        fs::write(&list, r#"{"format":2,"folders":[]}"#).unwrap();
        let engine = Engine::start(temp.path().to_path_buf(), false).unwrap();
        assert!(engine.wait_ready().is_err());
        assert!(engine.status()["startupError"].as_str().unwrap().contains("index.json"));
        assert_eq!(fs::read_to_string(list).unwrap(), r#"{"format":2,"folders":[]}"#);
    }

    #[test]
    fn broken_index_file_is_rebuilt_from_the_folder_list() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        fs::create_dir_all(files.join("제외")).unwrap();
        fs::write(files.join("보고서.txt"), "1").unwrap();
        fs::write(files.join("제외/비공개.txt"), "2").unwrap();
        let data = temp.path().join("data");
        let first = Engine::new(data.clone()).unwrap();
        first.scan(&json!({"absolutePath": files, "excludedPaths": ["제외"]})).unwrap();
        for (name, bytes) in [(index_file::FILE, &b"broken"[..]), ("index-journal.jsonl", &b"{broken}\n"[..])] {
            fs::write(data.join(name), bytes).unwrap();
            let engine = Engine::new(data.clone()).unwrap();
            assert_eq!(engine.roots()[0].excluded_paths, vec!["제외"], "{name}");
            assert_eq!(engine.store.lock().unwrap().index.entries().map(|entry| entry.path).collect::<Vec<_>>(), vec!["보고서.txt"], "{name}");
        }
    }

    #[test]
    fn changes_made_while_the_app_was_closed_are_found_after_start() {
        let temp = tempfile::tempdir().unwrap();
        let files = temp.path().join("files");
        fs::create_dir_all(files.join("업무")).unwrap();
        for name in ["지울 파일.txt", "업무/그대로.txt"] {
            fs::write(files.join(name), "1").unwrap();
        }
        let data = temp.path().join("data");
        Engine::new(data.clone()).unwrap().scan(&json!({"absolutePath": files})).unwrap();
        fs::remove_file(files.join("지울 파일.txt")).unwrap();
        fs::write(files.join("업무/새 파일.txt"), "2").unwrap();
        let engine = Engine::new(data).unwrap();
        let names = |engine: &Engine| { let mut names: Vec<String> = engine.store.lock().unwrap().index.entries().map(|entry| entry.path).collect(); names.sort(); names };
        engine.reread(&engine.roots()[0]);
        assert_eq!(names(&engine), vec!["업무", "업무/그대로.txt", "업무/새 파일.txt"]);
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    // 파일 두 개와 빈 폴더 하나를 연결한 엔진
    fn connected(temp: &Path) -> (Arc<Engine>, Root) {
        let files = temp.join("files");
        fs::create_dir_all(files.join("보관")).unwrap();
        for name in ["원본.txt", "지울 파일.txt"] {
            fs::write(files.join(name), "내용").unwrap();
        }
        let engine = Engine::new(temp.join("data")).unwrap();
        let root = engine.scan(&json!({"absolutePath": files})).unwrap();
        (engine, root)
    }

    // 색인에 든 모든 경로
    fn paths(engine: &Engine) -> Vec<String> {
        let mut paths: Vec<String> = engine.store.lock().unwrap().index.entries().map(|entry| entry.path).collect();
        paths.sort();
        paths
    }

    // 조건이 맞을 때까지 기다린다.
    fn wait(what: &str, check: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !check() {
            assert!(Instant::now() < limit, "시간 초과: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    // 폴더를 다 읽었지만 아직 반영하지 않은 상태를 만든다.
    fn read_folder(engine: &Engine, root: &Root) -> (Table, u64) {
        let base = PathBuf::from(&root.absolute_path);
        let reading = engine.start_reading(&base);
        let mut table = Table::new(root.clone());
        engine.collect(&mut table, &base);
        (table, reading)
    }

    #[test]
    fn file_work_does_not_wait_while_a_folder_is_indexed() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        // 진행 표시를 잡아 두어 색인이 끝나지 못하게 한다.
        let hold = engine.progress.lock().unwrap();
        let scanning = {
            let (engine, id) = (engine.clone(), root.id.clone());
            std::thread::spawn(move || engine.scan(&json!({"id": id})))
        };
        wait("색인 시작", || engine.busy.load(Ordering::SeqCst) > 0);
        let (tx, rx) = mpsc::channel();
        let (worker, id) = (engine.clone(), root.id.clone());
        std::thread::spawn(move || {
            tx.send(crate::dispatch(&worker, "operation", json!({"action":"copy","entries":[{"rootId":id,"path":"원본.txt"}],"destination":{"rootId":id,"path":"보관"}})))
        });
        rx.recv_timeout(Duration::from_secs(10)).expect("색인하는 동안에도 복사가 끝난다").unwrap();
        assert!(!scanning.is_finished());
        drop(hold);
        scanning.join().unwrap().unwrap();
        assert_eq!(paths(&engine), ["보관", "보관/원본.txt", "원본.txt", "지울 파일.txt"]);
    }

    #[test]
    fn changes_made_while_indexing_are_kept() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        let (table, reading) = read_folder(&engine, &root);
        // 이미 읽고 지나간 폴더에서 복사하고 지운다.
        for work in [
            json!({"action":"copy","entries":[{"rootId":root.id,"path":"원본.txt"}],"destination":{"rootId":root.id,"path":"보관"}}),
            json!({"action":"trash","entries":[{"rootId":root.id,"path":"지울 파일.txt"}]}),
        ] {
            crate::dispatch(&engine, "operation", work).unwrap();
        }
        let version = engine.store.lock().unwrap().version;
        engine.land(table, true, reading).unwrap();
        assert_eq!(paths(&engine), ["보관", "보관/원본.txt", "원본.txt"]);
        // 낡은 모습을 먼저 넣고 고치면 두 번 바뀐다. 바로잡은 결과를 한 번만 넣어야 검색에서 파일이 사라져 보이지 않는다.
        assert_eq!(engine.store.lock().unwrap().version, version + 1);
        // 알림이 넘쳐 무엇이 바뀌었는지 모르면 폴더 전체를 다시 읽는다. 감시를 꺼서 알림 없이도 찾는지 본다.
        engine.watchers.lock().unwrap().clear();
        let (table, reading) = read_folder(&engine, &root);
        fs::write(Path::new(&root.absolute_path).join("알림 없이 생긴 파일.txt"), "1").unwrap();
        engine.end_reading(engine.start_reading(Path::new(&root.absolute_path)));
        engine.land(table, true, reading).unwrap();
        wait("전체 다시 읽기", || paths(&engine).contains(&"알림 없이 생긴 파일.txt".to_owned()));
    }

    #[test]
    fn files_restored_while_the_folder_is_reread_stay_in_the_index() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        engine.watchers.lock().unwrap().clear();
        let file = Path::new(&root.absolute_path).join("지울 파일.txt");
        fs::remove_file(&file).unwrap();
        engine.refresh(std::slice::from_ref(&file)).unwrap();
        // 파일 작업이 도는 동안 폴더 전체를 다시 읽는다. 파일이 없던 때의 모습을 읽고 작업이 끝나기를 기다린다.
        let operation = engine.operations.lock().unwrap();
        *engine.progress.lock().unwrap() = Some(Value::Null);
        let reading = {
            let (engine, root) = (engine.clone(), root.clone());
            std::thread::spawn(move || engine.reread(&root))
        };
        wait("폴더 읽기", || engine.progress.lock().unwrap().is_none());
        fs::write(&file, "되살림").unwrap();
        engine.refresh(std::slice::from_ref(&file)).unwrap();
        let version = engine.store.lock().unwrap().version;
        drop(operation);
        reading.join().unwrap();
        assert_eq!(paths(&engine), ["보관", "원본.txt", "지울 파일.txt"]);
        assert_eq!(engine.store.lock().unwrap().version, version, "낡은 모습이 색인에 들어갔다");
    }

    #[test]
    fn a_folder_disconnected_while_indexing_stays_disconnected() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        let (table, reading) = read_folder(&engine, &root);
        engine.remove(&root.id).unwrap();
        assert!(engine.land(table, true, reading).is_err());
        assert!(engine.roots().is_empty() && engine.watchers.lock().unwrap().is_empty());
    }

    #[test]
    fn files_created_all_the_time_do_not_hold_back_other_changes() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        let base = PathBuf::from(&root.absolute_path);
        let done = Arc::new(AtomicBool::new(false));
        // 다른 프로그램이 짧은 간격으로 파일을 계속 만들어 알림이 끊기지 않는다.
        let writer = {
            let (base, done) = (base.clone(), done.clone());
            std::thread::spawn(move || {
                for number in 0.. {
                    if done.load(Ordering::SeqCst) {
                        break;
                    }
                    fs::write(base.join(format!("기록 {number}.log")), "1").unwrap();
                    std::thread::sleep(Duration::from_millis(40));
                }
            })
        };
        std::thread::sleep(Duration::from_millis(400));
        fs::write(base.join("새 문서.txt"), "1").unwrap();
        let started = Instant::now();
        wait("새 문서가 색인에 나타남", || paths(&engine).contains(&"새 문서.txt".to_owned()));
        done.store(true, Ordering::SeqCst);
        writer.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(6), "{:?}", started.elapsed());
    }

    #[test]
    fn network_folders_are_checked_right_after_start() {
        let temp = tempfile::tempdir().unwrap();
        let (engine, root) = connected(temp.path());
        let data = engine.data.clone();
        drop(engine);
        // 저장된 연결 폴더를 네트워크 폴더로 바꾸고, 앱이 꺼져 있는 동안 다른 PC가 파일을 바꾼 것처럼 한다.
        let list = data.join("index.json");
        let mut saved: Value = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        saved["snapshots"][0]["root"]["volume"] = json!("network");
        write_json(&list, &saved).unwrap();
        fs::remove_file(Path::new(&root.absolute_path).join("지울 파일.txt")).unwrap();
        let engine = Engine::new(data).unwrap();
        assert_eq!(engine.roots()[0].refresh_minutes, Some(crate::volumes::NETWORK_REFRESH_MINUTES));
        assert!(paths(&engine).contains(&"지울 파일.txt".to_owned()));
        wait("첫 확인", || paths(&engine) == ["보관", "원본.txt"]);
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    #[test]
    fn idle_checkpoint_replays_and_an_older_worker_cannot_restore_a_removed_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("files");
        fs::create_dir_all(root.join("target")).unwrap();
        fs::write(root.join("original.txt"), "original").unwrap();
        let engine = Engine::new(temp.path().join("data")).unwrap();
        let id = engine.scan(&json!({"absolutePath":root})).unwrap().id;
        let copy = || {
            crate::dispatch(&engine,"operation",json!({"action":"copy","entries":[{"rootId":id,"path":"original.txt"}],"destination":{"rootId":id,"path":"target"}})).unwrap()
        };
        copy();
        let operation = engine.operations.lock().unwrap();
        engine.journal.lock().unwrap().bytes = COMPACT_BYTES;
        engine.schedule_checkpoint();
        let timeout = std::time::Instant::now() + Duration::from_secs(8);
        while engine.journal.lock().unwrap().pending.is_some() {
            assert!(
                std::time::Instant::now() < timeout,
                "idle checkpoint did not finish"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        let saved = index_file::read(&engine.data).unwrap();
        assert!(saved.sequence > 0);
        assert_eq!(
            fs::metadata(engine.data.join("index-journal.jsonl"))
                .unwrap()
                .len(),
            0
        );
        assert!(saved.tables[0].find("target/original.txt").is_some());
        drop(operation);
        copy();
        engine.journal.lock().unwrap().bytes = COMPACT_BYTES;
        engine.schedule_checkpoint();
        engine.remove(&id).unwrap();
        std::thread::sleep(Duration::from_millis(2200));
        let reopened = Engine::new(temp.path().join("data")).unwrap();
        assert!(reopened.roots().is_empty());
    }
}

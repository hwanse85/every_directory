// 파일 작업 시험이 함께 쓰는 도우미
#![allow(dead_code)]
use every_directory_lib::{dispatch, store::Engine};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

// 연결 폴더 하나와 독립된 엔진을 만든다.
pub struct Desk {
    _temp: tempfile::TempDir,
    pub engine: Arc<Engine>,
    pub id: String,
    pub root: PathBuf,
}

impl Desk {
    // 적힌 파일(경로, 내용)로 연결 폴더를 채운다.
    pub fn new(files: &[(&str, &str)]) -> Self {
        Self::on(None, files)
    }

    // 다른 드라이브 등 정해진 폴더 안에 연결 폴더를 만든다. 앱 자료는 늘 임시 폴더에 둔다.
    pub fn on(place: Option<&Path>, files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = place.unwrap_or(temp.path()).canonicalize().unwrap().join("업무");
        fs::create_dir(&root).unwrap();
        for (path, content) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let engine = Engine::new(temp.path().join("data")).unwrap();
        let id = engine.scan(&json!({"absolutePath":root})).unwrap().id;
        Self { _temp: temp, engine, id, root }
    }

    // 화면과 같은 형식으로 파일 작업을 요청한다.
    pub fn run(&self, action: &str, paths: &[&str], extra: Value) -> Result<Value, String> {
        let mut request = json!({"action":action,"entries":paths.iter().map(|path| json!({"rootId":self.id,"path":path})).collect::<Vec<_>>()});
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        dispatch(&self.engine, "operation", request)
    }

    // 폴더를 대상으로 하는 작업에 붙일 값
    pub fn to(&self, folder: &str) -> Value {
        json!({"destination":{"rootId":self.id,"path":folder}})
    }

    // 휴지통을 뺀 실제 파일과 폴더의 모습(폴더는 "/")
    pub fn disk(&self) -> BTreeMap<String, String> {
        walkdir::WalkDir::new(&self.root)
            .min_depth(1)
            .into_iter()
            .filter_entry(|entry| entry.file_name() != ".every-directory-trash")
            .map(|entry| {
                let entry = entry.unwrap();
                let path = entry.path().strip_prefix(&self.root).unwrap().to_string_lossy().replace('\\', "/");
                let content = if entry.file_type().is_dir() { "/".into() } else { fs::read_to_string(entry.path()).unwrap() };
                (path, content)
            })
            .collect()
    }

    // 색인에 든 항목의 경로(이름 순서)
    pub fn indexed(&self) -> Vec<String> {
        let store = self.engine.store.lock().unwrap();
        let table = store.index.tables.iter().find(|table| table.root.id == self.id).unwrap();
        let mut paths: Vec<String> = table.records.iter().map(|record| table.path(record)).collect();
        paths.sort();
        paths
    }

    // 색인에 든 항목이 디스크와 같은지 확인한다.
    pub fn check_index(&self) {
        assert_eq!(self.indexed(), self.disk().into_keys().collect::<Vec<_>>(), "색인과 디스크가 다릅니다");
    }

    // 작업 하나를 실행하고 되돌린 뒤 다시 실행해, 세 상태가 모두 맞는지 확인한다.
    pub fn round_trip(&self, action: &str, paths: &[&str], extra: Value) -> Value {
        let before = self.disk();
        let result = self.run(action, paths, extra).unwrap();
        let after = self.disk();
        assert_ne!(before, after, "{action}: 바뀐 것이 없습니다");
        self.check_index();
        let label = result["undo"].as_str().unwrap().to_owned();
        assert_eq!(self.engine.status()["undo"], label);
        for _ in 0..2 {
            assert_eq!(self.run("undo", &[], json!({})).unwrap()["label"], label);
            assert_eq!(self.disk(), before, "{action}: 되돌리기");
            self.check_index();
            assert_eq!(self.engine.status()["redo"], label);
            assert_eq!(self.run("redo", &[], json!({})).unwrap()["label"], label);
            assert_eq!(self.disk(), after, "{action}: 다시 실행");
            self.check_index();
        }
        self.run("undo", &[], json!({})).unwrap();
        assert_eq!(self.disk(), before);
        result
    }
}

use every_directory_lib::{dispatch, model::Location, operations, store::Engine, transfer::Conflict};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

// 연결 폴더 하나와 독립된 엔진을 만든다.
struct Desk {
    _temp: tempfile::TempDir,
    engine: Arc<Engine>,
    id: String,
    root: PathBuf,
}

impl Desk {
    // 적힌 파일(경로, 내용)로 연결 폴더를 채운다.
    fn new(files: &[(&str, &str)]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("업무");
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
    fn run(&self, action: &str, paths: &[&str], extra: Value) -> Result<Value, String> {
        let mut request = json!({"action":action,"entries":paths.iter().map(|path| json!({"rootId":self.id,"path":path})).collect::<Vec<_>>()});
        for (key, value) in extra.as_object().unwrap() {
            request[key] = value.clone();
        }
        dispatch(&self.engine, "operation", request)
    }

    // 폴더를 대상으로 하는 작업에 붙일 값
    fn to(&self, folder: &str) -> Value {
        json!({"destination":{"rootId":self.id,"path":folder}})
    }

    // 휴지통을 뺀 실제 파일과 폴더의 모습(폴더는 "/")
    fn disk(&self) -> BTreeMap<String, String> {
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

    // 색인에 든 항목이 디스크와 같은지 확인한다.
    fn check_index(&self) {
        let mut indexed: Vec<String> = {
            let store = self.engine.store.lock().unwrap();
            let table = store.index.tables.iter().find(|table| table.root.id == self.id).unwrap();
            table.records.iter().map(|record| table.path(record)).collect()
        };
        indexed.sort();
        assert_eq!(indexed, self.disk().into_keys().collect::<Vec<_>>(), "색인과 디스크가 다릅니다");
    }

    // 작업 하나를 실행하고 되돌린 뒤 다시 실행해, 세 상태가 모두 맞는지 확인한다.
    fn round_trip(&self, action: &str, paths: &[&str], extra: Value) -> Value {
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

// 모든 파일 작업은 되돌리고 다시 실행해도 내용과 색인이 정확히 같다.
#[test]
fn every_operation_can_be_undone_and_redone() {
    let desk = Desk::new(&[("보고서.hwp", "초안"), ("회의/회의록.txt", "회의"), ("회의/첨부/표.xlsx", "표"), ("보관/메모.txt", "메모"), ("a.txt", "가"), ("b.txt", "나")]);
    let rename = desk.round_trip("rename", &["보고서.hwp"], json!({"name":"보고서_최종.hwp"}));
    assert_eq!(rename["undo"], "‘보고서.hwp’ 이름 변경");
    // 대소문자만 바꾸는 이름 변경
    desk.round_trip("rename", &["a.txt"], json!({"name":"A.txt"}));
    let batch = json!({"rule":{"find":"","replace":"","regex":false,"caseSensitive":false,"preserveExtension":true,"prefix":"2026_","suffix":"","number":true,"start":1,"padding":2}});
    let renamed = desk.round_trip("batchRename", &["a.txt", "b.txt"], batch);
    assert_eq!(renamed["undo"], "‘a.txt’ 외 1개 이름 변경");
    let mut folder = desk.to("보관");
    folder["name"] = json!("새 폴더");
    desk.round_trip("mkdir", &[], folder.clone());
    folder["name"] = json!("새 파일.txt");
    desk.round_trip("mkfile", &[], folder.clone());
    folder["name"] = json!("묶음.zip");
    desk.round_trip_binary("zip", &["회의", "a.txt"], folder);
    desk.round_trip("duplicate", &["회의", "a.txt"], json!({}));
    desk.round_trip("copy", &["회의", "a.txt"], desk.to("보관"));
    desk.round_trip("move", &["회의", "a.txt"], desk.to("보관"));
    let removed = desk.round_trip("trash", &["회의", "a.txt"], json!({}));
    assert_eq!(removed["records"].as_array().unwrap().len(), 2);
    assert_eq!(removed["undo"], "‘회의’ 외 1개 삭제");
}

impl Desk {
    // ZIP처럼 글로 읽을 수 없는 결과는 파일이 생기고 없어지는지만 확인한다.
    fn round_trip_binary(&self, action: &str, paths: &[&str], extra: Value) {
        let target = self.root.join(extra["destination"]["path"].as_str().unwrap()).join(extra["name"].as_str().unwrap());
        self.run(action, paths, extra).unwrap();
        let bytes = fs::read(&target).unwrap();
        self.run("undo", &[], json!({})).unwrap();
        assert!(!target.exists());
        self.run("redo", &[], json!({})).unwrap();
        assert_eq!(fs::read(&target).unwrap(), bytes);
        self.run("undo", &[], json!({})).unwrap();
        self.check_index();
    }
}

// 여러 작업은 마지막 것부터 차례로 되돌리고, 새 작업을 하면 다시 실행 목록이 비워진다.
#[test]
fn undoes_in_reverse_order_and_clears_redo_after_new_work() {
    let desk = Desk::new(&[("보고서.txt", "내용"), ("보관/메모.txt", "메모")]);
    let start = desk.disk();
    desk.run("rename", &["보고서.txt"], json!({"name":"보고서_v2.txt"})).unwrap();
    desk.run("move", &["보고서_v2.txt"], desk.to("보관")).unwrap();
    desk.run("trash", &["보관/메모.txt"], json!({})).unwrap();
    for _ in 0..3 {
        desk.run("undo", &[], json!({})).unwrap();
    }
    assert_eq!(desk.disk(), start);
    assert!(desk.run("undo", &[], json!({})).unwrap_err().contains("되돌릴 작업이 없습니다"));
    assert_eq!(desk.engine.status()["undo"], Value::Null);
    desk.run("redo", &[], json!({})).unwrap();
    assert!(desk.root.join("보고서_v2.txt").is_file());
    let mut made = desk.to("");
    made["name"] = json!("새 폴더");
    desk.run("mkdir", &[], made).unwrap();
    assert!(desk.run("redo", &[], json!({})).unwrap_err().contains("다시 실행할 작업이 없습니다"));
    // 되돌린 새 폴더에 그사이 파일을 넣었다면 지우지 않고 통째로 휴지통에 보관한다.
    fs::write(desk.root.join("새 폴더/나중에 넣은 파일.txt"), "중요").unwrap();
    desk.run("undo", &[], json!({})).unwrap();
    assert!(!desk.root.join("새 폴더").exists());
    desk.run("redo", &[], json!({})).unwrap();
    assert_eq!(fs::read_to_string(desk.root.join("새 폴더/나중에 넣은 파일.txt")).unwrap(), "중요");
}

// 되돌릴 수 없으면 아무것도 바꾸지 않고, 자리가 비면 다시 되돌릴 수 있다.
#[test]
fn keeps_files_safe_when_undo_is_blocked() {
    let desk = Desk::new(&[("a.txt", "가"), ("b.txt", "나"), ("보관/메모.txt", "메모")]);
    desk.run("move", &["a.txt", "b.txt"], desk.to("보관")).unwrap();
    // 원래 자리에 다른 파일이 생겼다.
    fs::write(desk.root.join("a.txt"), "새 파일").unwrap();
    let blocked = desk.disk();
    let error = desk.run("undo", &[], json!({})).unwrap_err();
    assert!(error.contains("‘a.txt’ 외 1개 이동") && error.contains("이미 존재"), "{error}");
    assert_eq!(desk.disk(), blocked, "일부만 되돌리면 안 됩니다");
    fs::remove_file(desk.root.join("a.txt")).unwrap();
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(fs::read_to_string(desk.root.join("a.txt")).unwrap(), "가");
    assert_eq!(fs::read_to_string(desk.root.join("b.txt")).unwrap(), "나");
    // 되돌릴 파일이 없어졌으면 까닭을 알리고 목록에서 뺀다.
    desk.run("rename", &["b.txt"], json!({"name":"c.txt"})).unwrap();
    fs::remove_file(desk.root.join("c.txt")).unwrap();
    assert!(desk.run("undo", &[], json!({})).unwrap_err().contains("목록에서 뺐습니다"));
    assert_eq!(desk.engine.status()["undo"], Value::Null);
}

// 옮기기 전의 폴더가 없어졌어도 다시 만들어 되돌린다.
#[test]
fn recreates_missing_folders_when_undoing() {
    let desk = Desk::new(&[("프로젝트/자료/표.txt", "표"), ("보관/메모.txt", "메모")]);
    desk.run("move", &["프로젝트/자료/표.txt"], desk.to("보관")).unwrap();
    fs::remove_dir_all(desk.root.join("프로젝트")).unwrap();
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(fs::read_to_string(desk.root.join("프로젝트/자료/표.txt")).unwrap(), "표");
    desk.check_index();
    // 앱 휴지통 목록에서 복원할 때도 같다.
    desk.run("trash", &["프로젝트/자료/표.txt"], json!({})).unwrap();
    fs::remove_dir_all(desk.root.join("프로젝트")).unwrap();
    let id = dispatch(&desk.engine, "trash", json!({})).unwrap()[0]["id"].clone();
    desk.run("restore", &[], json!({"trashId":id})).unwrap();
    assert_eq!(fs::read_to_string(desk.root.join("프로젝트/자료/표.txt")).unwrap(), "표");
}

// 이름이 겹치면 아무것도 바꾸지 않고 알려 주며, 항목마다 고른 방법대로 처리한다.
#[test]
fn asks_about_conflicts_and_follows_each_choice() {
    for action in ["copy", "move"] {
        let desk = Desk::new(&[("바꿀.txt", "새 내용"), ("둘다.txt", "새 내용"), ("건너뛸.txt", "새 내용"), ("그냥.txt", "새 내용"), ("보관/바꿀.txt", "옛 내용"), ("보관/둘다.txt", "옛 내용"), ("보관/건너뛸.txt", "옛 내용")]);
        let names = ["바꿀.txt", "둘다.txt", "건너뛸.txt", "그냥.txt"];
        let before = desk.disk();
        let mut request = desk.to("보관");
        request["conflict"] = json!({"all":"ask"});
        let asked = desk.run(action, &names, request.clone()).unwrap();
        assert_eq!(desk.disk(), before, "묻기 전에는 아무것도 바꾸지 않습니다");
        assert!(asked.get("undo").is_none());
        let conflicts = asked["conflicts"].as_array().unwrap();
        assert_eq!(conflicts.iter().map(|item| item["name"].as_str().unwrap()).collect::<Vec<_>>(), names[..3]);
        assert_eq!(conflicts[0]["source"]["size"], "새 내용".len());
        assert_eq!(conflicts[0]["target"]["directory"], false);
        assert!(conflicts[0]["target"]["modified"].as_u64().unwrap() > 0);
        let key = |number: usize| conflicts[number]["key"].as_str().unwrap().to_owned();
        request["conflict"] = json!({"all":"ask","each":{key(0):"replace",key(1):"both",key(2):"skip"}});
        let done = desk.run(action, &names, request).unwrap();
        assert_eq!((done["count"].as_u64(), done["skipped"].as_u64()), (Some(3), Some(1)));
        let after = desk.disk();
        assert_eq!(after["보관/바꿀.txt"], "새 내용");
        assert_eq!((after["보관/둘다.txt"].as_str(), after["보관/둘다 (1).txt"].as_str()), ("옛 내용", "새 내용"));
        assert_eq!(after["보관/건너뛸.txt"], "옛 내용");
        assert_eq!(after["보관/그냥.txt"], "새 내용");
        assert_eq!(after.contains_key("바꿀.txt"), action == "copy");
        assert!(after.contains_key("건너뛸.txt"));
        desk.check_index();
        // 바뀐 파일은 휴지통에 있고, 되돌리면 옛 내용까지 그대로 돌아온다.
        let trashed = dispatch(&desk.engine, "trash", json!({})).unwrap();
        assert!(trashed.as_array().unwrap().iter().any(|item| item["path"] == "보관/바꿀.txt"));
        desk.run("undo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), before);
        desk.run("redo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), after);
        desk.check_index();
    }
}

// 같은 이름의 폴더는 합치고, 안에서 겹치는 파일만 바꾼다.
#[test]
fn merges_folders_and_undoes_the_merge() {
    for action in ["copy", "move"] {
        let desk = Desk::new(&[("자료/표.txt", "새 표"), ("자료/그림/새 그림.txt", "그림"), ("자료/이름", "파일"), ("보관/자료/표.txt", "옛 표"), ("보관/자료/메모.txt", "메모"), ("보관/자료/이름/안.txt", "폴더")]);
        fs::create_dir(desk.root.join("자료/빈 폴더")).unwrap();
        desk.engine.scan(&json!({"absolutePath":desk.root,"rootId":desk.id})).unwrap();
        let before = desk.disk();
        let mut request = desk.to("보관");
        request["conflict"] = json!({"all":"replace"});
        desk.run(action, &["자료"], request).unwrap();
        let after = desk.disk();
        assert_eq!(after["보관/자료/표.txt"], "새 표");
        assert_eq!(after["보관/자료/메모.txt"], "메모");
        assert_eq!(after["보관/자료/그림/새 그림.txt"], "그림");
        assert_eq!(after["보관/자료/빈 폴더"], "/");
        // 파일과 폴더의 이름이 같으면 둘 다 남긴다.
        assert_eq!(after["보관/자료/이름/안.txt"], "폴더");
        assert_eq!(after["보관/자료/이름 (1)"], "파일");
        assert_eq!(after.contains_key("자료"), action == "copy", "모두 옮긴 폴더는 남지 않습니다");
        desk.check_index();
        desk.run("undo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), before);
        desk.run("redo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), after);
        desk.check_index();
    }
}

// 방법을 정하지 않으면 지금까지처럼 복사는 번호를 붙이고 이동은 멈춘다. 같은 폴더에서는 묻지 않는다.
#[test]
fn keeps_previous_behaviour_without_a_choice() {
    let desk = Desk::new(&[("a.txt", "새"), ("보관/a.txt", "옛")]);
    desk.run("copy", &["a.txt"], desk.to("보관")).unwrap();
    assert_eq!(desk.disk()["보관/a (1).txt"], "새");
    assert!(desk.run("move", &["a.txt"], desk.to("보관")).unwrap_err().contains("이미 존재"));
    let mut here = desk.to("");
    here["conflict"] = json!({"all":"ask"});
    assert!(desk.run("copy", &["a.txt"], here.clone()).unwrap().get("conflicts").is_none());
    assert_eq!(desk.disk()["a (1).txt"], "새");
    let moved = desk.run("move", &["a.txt"], here).unwrap();
    assert!(moved.get("undo").is_none(), "제자리 이동은 기록하지 않습니다");
}

// 다른 프로그램에서 가져온 파일도 충돌을 묻고 되돌릴 수 있다. 원본은 건드리지 않는다.
#[test]
fn pasted_files_ask_and_undo() {
    let desk = Desk::new(&[("보고서.txt", "옛")]);
    let outside = tempfile::tempdir().unwrap();
    let source = outside.path().join("보고서.txt");
    fs::write(&source, "새").unwrap();
    let here = Location { root_id: desk.id.clone(), path: String::new() };
    let choose = |value: Value| serde_json::from_value::<Conflict>(value).unwrap();
    let asked = operations::paste_external(&desk.engine, &[source.clone()], &here, &choose(json!({"all":"ask"}))).unwrap();
    assert_eq!(asked["conflicts"][0]["name"], "보고서.txt");
    let pasted = operations::paste_external(&desk.engine, &[source.clone()], &here, &choose(json!({"all":"replace"}))).unwrap();
    assert_eq!(pasted["undo"], "‘보고서.txt’ 붙여넣기");
    assert_eq!(desk.disk()["보고서.txt"], "새");
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(desk.disk()["보고서.txt"], "옛");
    assert_eq!(fs::read_to_string(source).unwrap(), "새");
}

// 중간에 실패해도 먼저 옮긴 항목은 되돌릴 수 있고 원본은 남아 있다.
#[cfg(unix)]
#[test]
fn records_what_really_changed_when_an_operation_stops_halfway() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new(&[("a.txt", "가"), ("잠긴/b.txt", "나"), ("보관/메모.txt", "메모")]);
    let locked = desk.root.join("잠긴");
    let before = desk.disk();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let error = desk.run("move", &["a.txt", "잠긴/b.txt"], desk.to("보관")).unwrap_err();
    assert!(error.contains("b.txt") && error.contains("권한"), "{error}");
    assert!(desk.root.join("보관/a.txt").is_file() && desk.root.join("잠긴/b.txt").is_file());
    desk.check_index();
    assert_eq!(desk.engine.status()["undo"], "‘a.txt’ 외 1개 이동");
    desk.run("undo", &[], json!({})).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(desk.disk(), before);
}

// 휴지통 기록을 고쳐 연결 폴더 밖을 가리켜도 그곳에는 쓰지 않는다.
#[test]
fn refuses_forged_trash_records() {
    let desk = Desk::new(&[("a.txt", "가"), ("보관/메모.txt", "메모")]);
    desk.run("trash", &["a.txt"], json!({})).unwrap();
    let id = dispatch(&desk.engine, "trash", json!({})).unwrap()[0]["id"].as_str().unwrap().to_owned();
    let record = desk.root.join(".every-directory-trash").join(format!("{id}.json"));
    let original: Value = serde_json::from_slice(&fs::read(&record).unwrap()).unwrap();
    for path in ["../밖.txt", "/밖.txt", "보관/../../밖.txt", ""] {
        let mut forged = original.clone();
        forged["path"] = json!(path);
        fs::write(&record, serde_json::to_vec(&forged).unwrap()).unwrap();
        assert!(desk.run("restore", &[], json!({"trashId":id})).is_err(), "{path}");
        assert!(!Path::new(&desk.root).parent().unwrap().join("밖.txt").exists());
    }
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), desk.root.join("링크")).unwrap();
        let mut forged = original;
        forged["path"] = json!("링크/없는 폴더/밖.txt");
        fs::write(&record, serde_json::to_vec(&forged).unwrap()).unwrap();
        assert!(desk.run("restore", &[], json!({"trashId":id})).is_err());
        assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}

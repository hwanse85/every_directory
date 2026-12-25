// 회사 환경 시험: 다른 프로그램이나 다른 사람이 방금 만든 파일을 색인이 알기 전에도 다룬다.
mod common;
use common::Desk;
use every_directory_lib::dispatch;
use serde_json::{json, Value};
use std::fs;

impl Desk {
    // 다른 프로그램처럼 엔진을 거치지 않고 파일을 만든다.
    fn outside(&self, path: &str, content: &str) {
        fs::write(self.root.join(path), content).unwrap();
    }
    fn ask(&self, kind: &str, path: &str) -> Value {
        dispatch(&self.engine, kind, json!({"rootId":self.id,"path":path})).unwrap_or_else(|error| panic!("{kind} {path}: {error}"))
    }
}

// 방금 생긴 파일은 다시 색인하지 않아도 목록에 보이고, 정보·미리보기·버전을 읽을 수 있다.
#[test]
fn shows_files_created_a_moment_ago() {
    let desk = Desk::new(&[("보고/보고서_v1.txt", "첫 판")]);
    desk.outside("보고/보고서_v2.txt", "방금 저장한 내용");
    let listed = desk.ask("list", "보고");
    assert_eq!(listed.as_array().unwrap().iter().map(|entry| entry["name"].as_str().unwrap()).collect::<Vec<_>>(), ["보고서_v1.txt", "보고서_v2.txt"]);
    assert_eq!(desk.ask("quickEntry", "보고/보고서_v2.txt")["size"], "방금 저장한 내용".len());
    let entries = dispatch(&desk.engine, "entries", json!([{"rootId":desk.id,"path":"보고/보고서_v2.txt"}, {"rootId":desk.id,"path":"보고/없는 파일.txt"}])).unwrap();
    assert_eq!((entries[0]["name"].as_str(), &entries[1]), (Some("보고서_v2.txt"), &Value::Null));
    assert_eq!(desk.ask("documentPreview", "보고/보고서_v2.txt")["blocks"][0]["text"], "방금 저장한 내용");
    assert_eq!(desk.ask("versions", "보고/보고서_v2.txt")["newer"], 0);
}

// 방금 생긴 파일로 모든 파일 작업을 하고 되돌릴 수 있다. 작업마다 새 파일을 만들어 색인이 알 틈을 주지 않는다.
#[test]
fn handles_files_created_a_moment_ago() {
    let desk = Desk::new(&[("받은 파일/안내.txt", "안내")]);
    let actions = [
        ("rename", json!({"name":"새 이름.txt"}), "받은 파일/새 이름.txt"),
        ("copy", desk.to(""), "1.txt"),
        ("move", desk.to(""), "2.txt"),
        ("nextVersion", json!({}), "받은 파일/3_v2.txt"),
        ("duplicate", json!({}), "받은 파일/4 사본.txt"),
        ("trash", json!({}), ""),
    ];
    for (index, (action, extra, made)) in actions.into_iter().enumerate() {
        let path = format!("받은 파일/{index}.txt");
        desk.outside(&path, "방금");
        let before = desk.disk();
        let done = desk.run(action, &[&path], extra).unwrap_or_else(|error| panic!("{action}: {error}"));
        let after = desk.disk();
        assert_ne!(before, after, "{action}");
        // 새로 생긴 파일은 바로 검색되고, 휴지통으로 보낸 파일은 디스크에 없다.
        if made.is_empty() {
            assert!(!after.contains_key(&path));
        } else {
            assert_eq!(after.get(made).map(String::as_str), Some("방금"), "{action}: {after:?}");
            assert!(desk.indexed().iter().any(|path| path == made), "{action}: {:?}", desk.indexed());
        }
        assert!(done["undo"].is_string(), "{action}");
        desk.run("undo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), before, "{action}: 되돌리기");
    }
}

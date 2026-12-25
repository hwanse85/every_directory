// 드라이브 문자로 연결한 폴더와 공유 폴더(Z:\ → \\서버\공유). 회사 PC에서 가장 흔한 연결 방식이다.
#![cfg(windows)]
mod common;
use common::Desk;
use every_directory_lib::{dispatch, document, file_clipboard::path_text};
use serde_json::{json, Value};
use std::{
    fs,
    os::windows::fs::OpenOptionsExt,
    path::Path,
    process::{Command, Output},
};

// 비어 있는 드라이브 문자에 폴더나 공유를 연결하고, 시험이 끝나면 끊는다.
struct Drive {
    letter: String,
    share: bool,
}
impl Drive {
    fn map(target: &str) -> Self {
        let letter = ('H'..='Z').rev().map(|letter| format!("{letter}:")).find(|letter| !Path::new(&format!("{letter}\\")).exists()).unwrap();
        let drive = Self { letter, share: target.starts_with(r"\\") };
        let done = drive.command(&[target]);
        assert!(done.status.success(), "{target}: {}", String::from_utf8_lossy(&done.stderr));
        drive
    }
    fn command(&self, more: &[&str]) -> Output {
        let (program, start) = if self.share { ("net", vec!["use"]) } else { ("subst", vec![]) };
        Command::new(program).args(start).arg(&self.letter).args(more).output().unwrap()
    }
    // 화면의 ‘이 PC’ 목록이 아는 이 드라이브. 주소창은 absolutePath로 Z:\… 경로를 연결 폴더 안의 위치로 바꾼다.
    fn place(&self, desk: &Desk) -> Value {
        let places = dispatch(&desk.engine, "places", Value::Null).unwrap();
        let found = places.as_array().unwrap().iter().find(|place| place["id"] == format!("pc:{}", self.letter));
        found.unwrap_or_else(|| panic!("{} 드라이브가 없습니다: {places}", self.letter)).clone()
    }
}
impl Drop for Drive {
    fn drop(&mut self) {
        self.command(if self.share { &["/delete", "/y"] } else { &["/D"] });
    }
}

#[test]
fn a_drive_letter_reports_the_folder_it_stands_for() {
    let desk = Desk::new(&[("계약서.txt", "1")]);
    let folder = path_text(desk.root.parent().unwrap());
    let drive = Drive::map(&folder);
    assert_eq!(drive.place(&desk)["absolutePath"], folder);
}

// 이 PC의 관리 공유(\\localhost\C$)를 네트워크 드라이브로 연결해 파일 작업과 되돌리기를 모두 해 본다.
#[test]
#[ignore = "requires an administrator account that can open the C$ share"]
fn files_on_a_mapped_network_drive_can_be_changed_and_undone() {
    let temp = tempfile::tempdir().unwrap();
    let local = path_text(&temp.path().canonicalize().unwrap());
    let drive = Drive::map(&format!(r"\\localhost\{}$", &local[..1]));
    let shared = format!("{}{}", drive.letter, &local[2..]);
    let desk = Desk::on(Some(Path::new(&shared)), &[("회의/회의록.txt", "1"), ("회의/속/표.txt", "2"), ("a.txt", "3"), ("보관/있던 파일.txt", "4")]);
    let (root, place) = (dispatch(&desk.engine, "init", Value::Null).unwrap()[0].clone(), drive.place(&desk));
    println!("연결한 폴더 {root}\n드라이브 {place}");
    assert_eq!((&root["volume"], &place["volume"]), (&json!("network"), &json!("network")));
    let start = place["absolutePath"].as_str().unwrap().trim_end_matches('\\');
    assert!(start.starts_with(r"\\") && root["absolutePath"].as_str().unwrap().starts_with(start));

    let folder = json!({"destination":{"rootId":desk.id,"path":"보관"},"name":"새 폴더"});
    desk.round_trip("mkdir", &[], folder);
    desk.round_trip("rename", &["a.txt"], json!({"name":"회의 메모.txt"}));
    desk.round_trip("duplicate", &["회의", "a.txt"], json!({}));
    desk.round_trip("copy", &["회의", "a.txt"], desk.to("보관"));
    desk.round_trip("move", &["회의", "a.txt"], desk.to("보관"));
    desk.round_trip("trash", &["회의", "a.txt"], json!({}));

    // 이 PC의 폴더와 공유 폴더 사이의 이동도 되돌린다.
    let here = temp.path().join("이 PC");
    fs::create_dir_all(here.join("자료")).unwrap();
    fs::write(here.join("자료/도면.txt"), "5").unwrap();
    let from = dispatch(&desk.engine, "scan", json!({"absolutePath":here})).unwrap()["id"].clone();
    let request = json!({"action":"move","entries":[{"rootId":from,"path":"자료"}],"destination":{"rootId":desk.id,"path":""}});
    dispatch(&desk.engine, "operation", request).unwrap();
    assert!(!here.join("자료").exists() && desk.disk()["자료/도면.txt"] == "5");
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(fs::read_to_string(here.join("자료/도면.txt")).unwrap(), "5");
    assert!(!desk.root.join("자료").exists());
    desk.check_index();

    // 공유 폴더에서 다른 사람이 연 문서는 편집 중이라고 알린다.
    let document = desk.root.join("a.txt");
    assert_eq!(document::editor(&document), None);
    let open = fs::OpenOptions::new().read(true).write(true).share_mode(1).open(&document).unwrap();
    let editor = document::editor(&document);
    println!("편집 중: {editor:?}");
    assert!(editor.is_some());
    drop(open);
}

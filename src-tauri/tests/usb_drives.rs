// USB 메모리(exFAT)에서도 모든 파일 작업이 되고, 다른 드라이브로 옮긴 것도 되돌릴 수 있는지 실제 디스크 이미지로 확인한다.
#![cfg(target_os = "macos")]
mod common;
use common::Desk;
use every_directory_lib::dispatch;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

// 시험하는 동안만 붙여 두는 작은 exFAT 드라이브
struct Drive {
    _temp: tempfile::TempDir,
    point: PathBuf,
}
impl Drive {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let (image, point) = (temp.path().join("usb.dmg"), temp.path().join("usb"));
        fs::create_dir(&point).unwrap();
        let hdiutil = |command: &mut Command| assert!(command.status().unwrap().success(), "디스크 이미지를 만들지 못했습니다");
        hdiutil(Command::new("/usr/bin/hdiutil").args(["create", "-quiet", "-size", "16m", "-fs", "ExFAT", "-volname", "EDTEST"]).arg(&image));
        hdiutil(Command::new("/usr/bin/hdiutil").args(["attach", "-quiet", "-nobrowse", "-mountpoint"]).arg(&point).arg(&image));
        Self { _temp: temp, point }
    }
}
impl Drop for Drive {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&self.point).status();
    }
}

// 숨김 파일(휴지통, macOS가 exFAT에 만드는 ‘._’ 파일)을 뺀 파일과 내용
fn files(root: &Path) -> BTreeMap<String, String> {
    walkdir::WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .flatten()
        .filter(|entry| entry.file_type().is_file())
        .map(|entry| (entry.path().strip_prefix(root).unwrap().to_string_lossy().into_owned(), fs::read_to_string(entry.path()).unwrap()))
        .collect()
}

// 작업·되돌리기·다시 실행·되돌리기를 차례로 하며 파일이 맞는지 본다.
fn round_trip(desk: &Desk, roots: &[&Path], action: &str, paths: &[&str], extra: Value) {
    let look = || roots.iter().map(|root| files(root)).collect::<Vec<_>>();
    let before = look();
    desk.run(action, paths, extra).unwrap_or_else(|error| panic!("{action}: {error}"));
    let after = look();
    assert_ne!(before, after, "{action}: 바뀐 것이 없습니다");
    for (step, expected) in [("undo", &before), ("redo", &after), ("undo", &before)] {
        desk.run(step, &[], json!({})).unwrap_or_else(|error| panic!("{action} {step}: {error}"));
        assert_eq!(&look(), expected, "{action} {step}");
    }
}

// 파일에 태그를 붙이거나 읽는다.
fn tag(path: &Path) {
    assert!(Command::new("/usr/bin/xattr").args(["-w", "com.example.tag", "표시"]).arg(path).status().unwrap().success());
}
fn tagged(path: &Path) -> bool {
    Command::new("/usr/bin/xattr").args(["-p", "com.example.tag"]).arg(path).output().unwrap().stdout == "표시\n".as_bytes()
}

#[test]
fn every_operation_works_on_a_usb_drive() {
    let drive = Drive::new();
    let desk = Desk::on(Some(&drive.point), &[("보고서.hwp", "초안"), ("a.txt", "가"), ("b.txt", "나"), ("회의/회의록.txt", "회의"), ("회의/첨부/표.xlsx", "표"), ("보관/a.txt", "옛것"), ("보관/회의/회의록.txt", "옛 회의")]);
    // 태그가 붙은 파일 옆에는 macOS가 ‘._이름’ 파일을 만든다.
    for path in ["a.txt", "회의", "회의/회의록.txt", "회의/첨부/표.xlsx", "보관/회의/회의록.txt"] {
        tag(&desk.root.join(path));
    }
    assert!(desk.root.join("회의/._회의록.txt").exists());
    let trip = |action: &str, paths: &[&str], extra: Value| round_trip(&desk, &[&desk.root], action, paths, extra);
    trip("rename", &["보고서.hwp"], json!({"name":"보고서_최종.hwp"}));
    trip("rename", &["a.txt"], json!({"name":"A.txt"}));
    trip("batchRename", &["a.txt", "b.txt"], json!({"names":["b.txt", "a.txt"]}));
    trip("nextVersion", &["보고서.hwp"], json!({}));
    let mut replace = desk.to("보관");
    replace["conflict"] = json!({"all":"replace"});
    trip("copy", &["a.txt", "회의"], replace.clone());
    trip("move", &["a.txt", "회의"], replace);
    trip("trash", &["a.txt", "회의"], json!({}));
    let mut named = desk.to("보관");
    named["name"] = json!("새 파일.txt");
    trip("mkfile", &[], named.clone());
    trip("duplicate", &["a.txt", "회의"], json!({}));
    // 숨김 파일까지 모두 골라도 된다.
    trip("trash", &["a.txt", "._a.txt"], json!({}));
    let both = json!({"destination":named["destination"],"conflict":{"all":"both"}});
    trip("move", &["a.txt", "._a.txt"], both.clone());
    desk.run("copy", &["회의"], both).unwrap();
    assert!(tagged(&desk.root.join("보관/회의 (1)/회의록.txt")));
    // 받는 사람에게는 쓸모없는 ‘._이름’ 파일은 압축하지 않는다.
    named["name"] = json!("묶음.zip");
    desk.run("zip", &["회의"], named).unwrap();
    let archive = zip::ZipArchive::new(fs::File::open(desk.root.join("보관/묶음.zip")).unwrap()).unwrap();
    assert!(archive.file_names().all(|name| !name.contains("._")));
}

#[test]
fn moves_between_drives_and_back() {
    let drive = Drive::new();
    let desk = Desk::new(&[("자료/표.xlsx", "표"), ("자료/속/그림.txt", "그림"), ("메모.txt", "새 메모")]);
    let usb = drive.point.canonicalize().unwrap().join("받는 곳");
    fs::create_dir(&usb).unwrap();
    fs::write(usb.join("메모.txt"), "옛 메모").unwrap();
    // 전에 USB에서 가져와 ‘._이름’ 파일이 그대로 남은 폴더도 옮길 수 있다.
    tag(&desk.root.join("자료/표.xlsx"));
    fs::write(desk.root.join("자료/._표.xlsx"), "예전에 남은 파일").unwrap();
    let id = dispatch(&desk.engine, "scan", json!({"absolutePath":usb})).unwrap()["id"].clone();
    let extra = json!({"destination":{"rootId":id,"path":""},"conflict":{"all":"replace"}});
    round_trip(&desk, &[&desk.root, &usb], "copy", &["자료", "메모.txt"], extra.clone());
    round_trip(&desk, &[&desk.root, &usb], "move", &["자료", "메모.txt"], extra.clone());
    desk.run("move", &["자료"], extra).unwrap();
    assert!(tagged(&usb.join("자료/표.xlsx")) && !desk.root.join("자료").exists());
}

// 휴지통을 만들 수 없는 드라이브(맥에서 연 공유 폴더 등)에서도, 저장 창에서 ‘바꾸기’를 고른 파일은 새 내용으로 바뀐다.
#[test]
fn saving_over_a_file_works_without_a_trash() {
    let drive = Drive::new();
    fs::write(drive.point.join(".Trashes"), "휴지통 자리를 막은 파일").unwrap();
    let desk = Desk::new(&[("메모.txt", "메모")]);
    let target = drive.point.join("list.csv");
    fs::write(&target, "옛 목록").unwrap();
    let kept = every_directory_lib::trash::put(&desk.engine, &target);
    assert!(kept.is_err(), "이 드라이브에는 휴지통이 없어야 한다: {kept:?}");
    dispatch(&desk.engine, "saveExport", json!({"destination": target, "content": "새 목록"})).unwrap();
    assert_eq!(files(&drive.point), BTreeMap::from([("list.csv".to_owned(), "새 목록".to_owned())]));
    assert!(fs::read_dir(&drive.point).unwrap().flatten().all(|item| !item.file_name().to_string_lossy().starts_with(".ed-work")));
}

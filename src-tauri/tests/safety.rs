// 파일을 잃지 않는지 보는 시험: 도중에 끊긴 이름 변경, 까다로운 이름, 사본과 ZIP의 날짜
mod common;
use common::Desk;
use every_directory_lib::dispatch;
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    fs,
    path::Path,
    time::{Duration, SystemTime},
};
use unicode_normalization::UnicodeNormalization;

// 며칠 전에 고친 파일로 만들고 그 시각을 돌려준다.
fn age(path: &Path, days: u64) -> SystemTime {
    // Windows에서는 쓰기로 연 파일의 날짜만 바꿀 수 있다.
    let file = if path.is_dir() { fs::File::open(path) } else { fs::File::options().write(true).open(path) }.unwrap();
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() - days * 86_400);
    file.set_modified(time).unwrap();
    time
}
fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}
// 두 시각의 차이(초)
fn apart(first: SystemTime, second: SystemTime) -> u64 {
    first.duration_since(second).unwrap_or_else(|error| error.duration()).as_secs()
}

// 이름을 바꾸다 쓰기가 막혀도(네트워크가 끊긴 것과 같다) 모든 파일이 원래 이름이나 새 이름으로 남고, 연결이 돌아오면 되돌릴 수 있다.
#[cfg(unix)]
#[test]
fn interrupted_renames_never_lose_a_name() {
    use std::os::unix::fs::PermissionsExt;
    let names: Vec<String> = (0..1200).map(|number| format!("IMG_{number:04}.jpg")).collect();
    let paths: Vec<String> = names.iter().map(|name| format!("사진/{name}")).collect();
    let desk = Desk::new(&paths.iter().map(|path| (path.as_str(), path.as_str())).collect::<Vec<_>>());
    let folder = desk.root.join("사진");
    let before = desk.disk();
    let rule = json!({"rule":{"find":"","replace":"","regex":false,"caseSensitive":false,"preserveExtension":true,"prefix":"현장_","suffix":"","number":false,"start":1,"padding":2}});
    // 시험하는 컴퓨터가 바쁘면 막기 전에 다 끝날 수 있어, 도중에 막힐 때까지 되풀이한다.
    for _ in 0..50 {
        let door = folder.clone();
        let lock = std::thread::spawn(move || {
            while !door.join("현장_IMG_0100.jpg").exists() {
                std::hint::spin_loop();
            }
            fs::set_permissions(&door, fs::Permissions::from_mode(0o555)).unwrap();
        });
        let result = desk.run("batchRename", &paths.iter().map(String::as_str).collect::<Vec<_>>(), rule.clone());
        lock.join().unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
        let Err(error) = result else {
            desk.run("undo", &[], json!({})).unwrap();
            continue;
        };
        assert!(error.contains("권한") && error.contains("제자리로 돌리지 못했습니다") && error.contains("실행 취소로"), "{error}");
        let after = desk.disk();
        assert_eq!(after.len(), before.len());
        for name in &names {
            let place = [format!("사진/{name}"), format!("사진/현장_{name}")].into_iter().find(|path| after.contains_key(path)).unwrap_or_else(|| panic!("이름을 잃었습니다: {name}"));
            assert_eq!(after[&place], format!("사진/{name}"));
        }
        desk.check_index();
        desk.run("undo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), before);
        desk.check_index();
        return;
    }
    panic!("도중에 막는 상황을 만들지 못했습니다");
}

// 앞자리를 물려받는 이름, 서로 맞바꾸는 이름, 대소문자만 바꾸는 이름을 한 번에 바꾸고 되돌린다.
#[test]
fn renames_chains_cycles_and_letter_case_together() {
    let desk = Desk::new(&[("1.txt", "하나"), ("2.txt", "둘"), ("3.txt", "셋"), ("a.txt", "가"), ("b.txt", "나"), ("c.txt", "다"), ("Report.txt", "보고"), ("그대로.txt", "그대로")]);
    desk.round_trip("batchRename", &["1.txt", "2.txt", "3.txt", "a.txt", "b.txt", "c.txt", "Report.txt", "그대로.txt"], json!({"names":["2.txt", "3.txt", "4.txt", "b.txt", "c.txt", "a.txt", "REPORT.txt", "그대로.txt"]}));
    desk.run("redo", &[], json!({})).unwrap();
    let after = desk.disk();
    let expected = [("2.txt", "하나"), ("3.txt", "둘"), ("4.txt", "셋"), ("b.txt", "가"), ("c.txt", "나"), ("a.txt", "다"), ("REPORT.txt", "보고"), ("그대로.txt", "그대로")];
    assert_eq!(after.len(), expected.len());
    for (name, content) in expected {
        assert_eq!(after.get(name).map(String::as_str), Some(content), "{name}");
    }
}

// 맥에서 만든 긴 한글 이름이나 기호가 든 이름처럼 운영체제가 이미 받아 준 이름은 복사·이동·삭제·복원을 막지 않는다.
#[test]
fn works_with_every_name_the_system_accepted() {
    let long = format!("{}.txt", "가".repeat(120));
    let split: String = format!("{}.txt", "견적서최종본".repeat(8)).nfd().collect();
    let mut names = vec![long.as_str(), split.as_str(), "보통.txt"];
    if cfg!(not(windows)) {
        names.push("질문? \"2:1\" <초안>*.txt");
    }
    let files: Vec<(&str, &str)> = names.iter().map(|name| (*name, "내용")).chain([("보관/메모.txt", "메모")]).collect();
    let desk = Desk::new(&files);
    desk.round_trip("copy", &names, desk.to("보관"));
    desk.round_trip("move", &names, desk.to("보관"));
    desk.round_trip("trash", &names, json!({}));
    desk.round_trip("duplicate", &names, json!({}));
    // 앱을 다시 켠 뒤처럼 실행 취소 없이 휴지통에서 복원한다. 휴지통에는 앞에서 되돌리며 치운 사본도 있으므로 이번에 지운 것만 고른다.
    let before = desk.disk();
    let kept = || dispatch(&desk.engine, "trash", json!({})).unwrap().as_array().unwrap().iter().map(|item| item["id"].as_str().unwrap().to_owned()).collect::<HashSet<_>>();
    let earlier = kept();
    desk.run("trash", &names, json!({})).unwrap();
    let removed: Vec<String> = kept().difference(&earlier).cloned().collect();
    assert_eq!(removed.len(), names.len());
    for id in removed {
        desk.run("restore", &[], json!({"trashId":id})).unwrap();
    }
    assert_eq!(desk.disk(), before);
    desk.check_index();
    // 새로 짓는 이름은 두 운영체제에서 모두 쓸 수 있어야 하고, 안 되면 어느 이름인지 알린다.
    let error = desk.run("batchRename", &["보통.txt"], json!({"names":["나쁜?.txt"]})).unwrap_err();
    assert!(error.contains("나쁜?.txt"), "{error}");
    assert!(desk.run("rename", &["보통.txt"], json!({"name":format!("{}.txt", "가".repeat(252))})).unwrap_err().contains("255자"));
}

// 한글 조합 방식만 다른 같은 이름을 두 폴더에서 모아도 하나도 잃지 않는다.
#[test]
fn keeps_both_files_when_only_the_letter_form_differs() {
    let split: String = "나/견적서.txt".nfd().collect();
    for action in ["copy", "move"] {
        let desk = Desk::new(&[("가/견적서.txt", "가"), (split.as_str(), "나"), ("보관/메모.txt", "메모")]);
        let folder: String = "나".nfd().collect();
        assert!(desk.root.join(&folder).is_dir());
        desk.round_trip(action, &["가/견적서.txt", split.as_str()], desk.to("보관"));
        desk.run("redo", &[], json!({})).unwrap();
        let mut kept: Vec<String> = desk.disk().into_iter().filter(|(path, _)| path.starts_with("보관/") && !path.contains("메모")).map(|(_, content)| content).collect();
        kept.sort();
        assert_eq!(kept, ["가", "나"]);
    }
}

// 사본은 수정한 날짜가 원본과 같다. macOS에서는 태그와 실행 권한도 같고, 잠긴 파일도 복사된다.
#[test]
fn copies_keep_dates_and_tags() {
    let desk = Desk::new(&[("자료/표.xlsx", "표"), ("보관/메모.txt", "메모")]);
    let source = desk.root.join("자료/표.xlsx");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&source, fs::Permissions::from_mode(0o750)).unwrap();
    }
    #[cfg(target_os = "macos")]
    assert!(std::process::Command::new("/usr/bin/xattr").args(["-w", "com.example.tag", "표시"]).arg(&source).status().unwrap().success());
    let time = age(&source, 400);
    #[cfg(unix)]
    age(&desk.root.join("자료"), 400);
    desk.run("copy", &["자료"], desk.to("보관")).unwrap();
    desk.run("duplicate", &["자료/표.xlsx"], json!({})).unwrap();
    for copied in ["보관/자료/표.xlsx", "자료/표 사본.xlsx"] {
        let copied = desk.root.join(copied);
        assert_eq!(apart(modified(&copied), time), 0, "{}", copied.display());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&copied).unwrap().permissions().mode() & 0o777, 0o750);
        }
        #[cfg(target_os = "macos")]
        assert_eq!(std::process::Command::new("/usr/bin/xattr").args(["-p", "com.example.tag"]).arg(&copied).output().unwrap().stdout, "표시\n".as_bytes());
    }
    #[cfg(unix)]
    assert_eq!(apart(modified(&desk.root.join("보관/자료")), time), 0);
    #[cfg(target_os = "macos")]
    {
        let lock = |flag: &str| assert!(std::process::Command::new("/usr/bin/chflags").arg(flag).arg(&source).status().unwrap().success());
        lock("uchg");
        let copied = desk.run("copy", &["자료/표.xlsx"], desk.to("보관"));
        lock("nouchg");
        copied.unwrap();
        fs::write(desk.root.join("보관/표.xlsx"), "고칠 수 있음").unwrap();
        assert!(fs::read_dir(desk.root.join("보관")).unwrap().all(|item| !item.unwrap().file_name().to_string_lossy().starts_with(".ed-work-")));
    }
}

// 읽기 전용으로 받은 파일도 새 버전은 바로 고쳐 저장할 수 있어야 한다.
#[test]
fn a_new_version_of_a_read_only_file_can_be_edited() {
    let desk = Desk::new(&[("계약서_v1.txt", "받은 내용")]);
    let source = desk.root.join("계약서_v1.txt");
    age(&source, 30);
    let mut permissions = fs::metadata(&source).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&source, permissions).unwrap();
    desk.run("nextVersion", &["계약서_v1.txt"], json!({})).unwrap();
    let next = desk.root.join("계약서_v2.txt");
    assert!(apart(modified(&next), SystemTime::now()) < 60, "새 버전이 옛날 파일로 보입니다");
    fs::write(&next, "고친 내용").unwrap();
    assert!(fs::metadata(&source).unwrap().permissions().readonly(), "원본은 그대로 읽기 전용이어야 합니다");
}

// ZIP에는 수정한 날짜와 모아 쓴 한글 이름을 적고, 풀면 그 날짜가 되살아난다.
#[test]
fn zips_keep_dates_and_composed_names() {
    use chrono::Datelike;
    let split: String = "견적서.xlsx".nfd().collect();
    let desk = Desk::new(&[(split.as_str(), "견적"), ("자료/속.txt", "속")]);
    let times = [age(&desk.root.join(&split), 40), age(&desk.root.join("자료/속.txt"), 400)];
    let named = |name: &str| {
        let mut extra = desk.to("");
        extra["name"] = json!(name);
        extra
    };
    desk.run("zip", &[split.as_str(), "자료"], named("묶음.zip")).unwrap();
    let mut archive = zip::ZipArchive::new(fs::File::open(desk.root.join("묶음.zip")).unwrap()).unwrap();
    for (name, time) in [("견적서.xlsx", times[0]), ("자료/속.txt", times[1])] {
        let written = archive.by_name(name).unwrap().last_modified().unwrap();
        let expected = chrono::DateTime::<chrono::Local>::from(time);
        assert_eq!((i32::from(written.year()), u32::from(written.month()), u32::from(written.day())), (expected.year(), expected.month(), expected.day()), "{name}");
    }
    desk.run("unzip", &["묶음.zip"], named("풀기")).unwrap();
    for (name, time) in [("견적서.xlsx", times[0]), ("자료/속.txt", times[1])] {
        // ZIP은 시각을 2초 단위로 적는다.
        assert!(apart(modified(&desk.root.join("풀기").join(name)), time) <= 2, "{name}");
    }
}

// 폴더 안에 링크가 있으면 아무것도 바꾸지 않고 어느 항목인지 알린다.
#[cfg(unix)]
#[test]
fn names_the_link_that_stops_a_copy() {
    let desk = Desk::new(&[("자료/a.txt", "a"), ("자료/속/b.txt", "b"), ("보관/메모.txt", "메모")]);
    std::os::unix::fs::symlink(desk.root.join("보관"), desk.root.join("자료/속/바로 가기")).unwrap();
    let mut named = desk.to("");
    named["name"] = json!("묶음.zip");
    for (action, extra) in [("copy", desk.to("보관")), ("duplicate", json!({})), ("zip", named)] {
        let error = desk.run(action, &["자료"], extra).unwrap_err();
        assert!(error.contains("속/바로 가기"), "{action}: {error}");
        assert_eq!(fs::read_dir(desk.root.join("보관")).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&desk.root).unwrap().filter(|item| !item.as_ref().unwrap().file_name().to_string_lossy().starts_with('.')).count(), 2);
    }
}

// 막힌 실행 취소는 건너뛰고 그 앞의 작업을 되돌릴 수 있다. 건너뛰어도 파일은 그대로다.
#[test]
fn a_blocked_undo_can_be_skipped() {
    let desk = Desk::new(&[("a.txt", "가"), ("b.txt", "나"), ("보관/메모.txt", "메모")]);
    desk.run("rename", &["a.txt"], json!({"name":"a_최종.txt"})).unwrap();
    desk.run("move", &["b.txt"], desk.to("보관")).unwrap();
    fs::write(desk.root.join("b.txt"), "새 파일").unwrap();
    for _ in 0..2 {
        assert!(desk.run("undo", &[], json!({})).unwrap_err().contains("이미 존재"));
    }
    let blocked = desk.disk();
    let skipped = desk.run("skipUndo", &[], json!({})).unwrap();
    assert_eq!((&skipped["label"], &skipped["next"]), (&json!("‘b.txt’ 이동"), &json!("‘a.txt’ 이름 변경")));
    assert!(skipped.get("undo").is_none());
    assert_eq!(desk.disk(), blocked);
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(desk.disk()["a.txt"], "가");
    assert_eq!(desk.disk()["보관/b.txt"], "나");
    assert!(desk.run("skipUndo", &[], json!({})).unwrap_err().contains("없습니다"));
    assert_eq!(desk.engine.status()["undo"], Value::Null);
}

// 옮길 수 없는 파일로 바꾸려 하면, 있던 파일은 휴지통에도 가지 않고 제자리에 그대로 있다.
#[cfg(unix)]
#[test]
fn a_failed_replacement_keeps_the_existing_file() {
    use std::os::unix::fs::PermissionsExt;
    let desk = Desk::new(&[("잠긴/표.txt", "새 표"), ("보관/표.txt", "옛 표")]);
    let before = desk.disk();
    let locked = desk.root.join("잠긴");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    let mut extra = desk.to("보관");
    extra["conflict"] = json!({"all":"replace"});
    let error = desk.run("move", &["잠긴/표.txt"], extra.clone()).unwrap_err();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(error.contains("권한") && !error.contains("실행 취소"), "{error}");
    assert_eq!(desk.disk(), before);
    assert!(dispatch(&desk.engine, "trash", json!({})).unwrap().as_array().unwrap().is_empty());
    // 있던 파일을 휴지통으로 보낼 수 없어도 새 파일은 원래 자리로 돌아온다.
    fs::write(desk.root.join(".every-directory-trash"), "폴더가 아님").unwrap();
    assert!(desk.run("move", &["잠긴/표.txt"], extra).is_err());
    fs::remove_file(desk.root.join(".every-directory-trash")).unwrap();
    assert_eq!(desk.disk(), before);
}

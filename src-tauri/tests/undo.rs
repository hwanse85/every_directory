mod common;
use common::Desk;
use every_directory_lib::{dispatch, model::Location, operations, transfer::Conflict};
use serde_json::{json, Value};
use std::{fs, path::Path};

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

// 이름이 같은 작업을 두 번 해도, 알림의 ‘실행 취소’와 ‘건너뛰기’는 그 알림이 가리키는 작업만 다룬다.
#[test]
fn a_notice_only_undoes_its_own_operation() {
    let desk = Desk::new(&[("표.txt", "표"), ("가/x.txt", "가"), ("나/x.txt", "나")]);
    let first = desk.run("copy", &["표.txt"], desk.to("가")).unwrap();
    let second = desk.run("copy", &["표.txt"], desk.to("나")).unwrap();
    assert_eq!(first["undo"], second["undo"]);
    let id = |result: &Value| json!({"undoId":result["undoId"]});
    for action in ["undo", "skipUndo"] {
        assert!(desk.run(action, &[], id(&first)).unwrap_err().contains("그 뒤에 다른 작업을 했습니다"));
    }
    assert!(desk.root.join("가/표.txt").exists() && desk.root.join("나/표.txt").exists());
    let undone = desk.run("undo", &[], id(&second)).unwrap();
    // 이미 되돌린 작업의 단추를 다시 누르면 그렇다고 알린다. 앞의 작업은 되돌리지 않는다.
    assert!(desk.run("undo", &[], id(&second)).unwrap_err().contains("이미 되돌린 작업입니다"));
    assert!(desk.root.join("가/표.txt").exists() && !desk.root.join("나/표.txt").exists());
    // 되돌리고 다시 실행해도 같은 작업을 가리킨다.
    assert_eq!(undone["undoId"], second["undoId"]);
    assert!(desk.run("redo", &[], id(&first)).is_err());
    desk.run("redo", &[], id(&second)).unwrap();
    assert!(desk.run("redo", &[], id(&second)).unwrap_err().contains("이미 다시 실행한 작업입니다"));
    assert!(desk.root.join("나/표.txt").exists());
    let skipped = desk.run("skipUndo", &[], id(&second)).unwrap();
    assert_eq!(skipped["undoId"], first["undoId"]);
    assert!(desk.run("undo", &[], id(&second)).unwrap_err().contains("되돌리기 목록에 없는 작업입니다"));
    desk.run("undo", &[], id(&first)).unwrap();
    assert!(!desk.root.join("가/표.txt").exists() && desk.root.join("나/표.txt").exists());
}

// 한 작업에서 같은 자리를 두 번 거쳐도 되돌리면 처음과 같다.
// ‘계약’ 폴더를 합치면서 들어온 파일이, 함께 고른 ‘사업A/계약/계약서.hwp’의 자리를 거쳐 한 칸 위로 옮겨진다.
#[test]
fn undoes_a_move_that_passes_one_place_twice() {
    let desk = Desk::new(&[("사업A/계약/계약서.hwp", "A의 계약서"), ("사업A/계약/자료/표.xlsx", "A의 표"), ("백업/계약/계약서.hwp", "백업의 계약서"), ("백업/계약/별첨.hwp", "별첨"), ("백업/계약/자료/표.xlsx", "백업의 표"), ("백업/계약/자료/그림.png", "그림")]);
    let mut request = desk.to("사업A");
    request["conflict"] = json!({"all":"replace"});
    desk.round_trip("move", &["백업/계약", "사업A/계약/계약서.hwp", "사업A/계약/자료"], request);
}

// 앱 휴지통 폴더를 직접 지웠으면 삭제한 파일은 되살릴 수 없지만, 그 앞의 작업은 바로 되돌릴 수 있다.
#[test]
fn a_removed_trash_folder_does_not_block_earlier_work() {
    let desk = Desk::new(&[("가.txt", "가"), ("나.txt", "나")]);
    desk.run("rename", &["가.txt"], json!({"name":"다.txt"})).unwrap();
    desk.run("trash", &["나.txt"], json!({})).unwrap();
    fs::remove_dir_all(desk.root.join(".every-directory-trash")).unwrap();
    assert!(desk.run("undo", &[], json!({})).unwrap_err().contains("되돌리기 목록에서 뺐습니다"));
    assert_eq!(desk.run("undo", &[], json!({})).unwrap()["label"], "‘가.txt’ 이름 변경");
    assert!(desk.root.join("가.txt").exists());
}

// 여러 작업은 마지막 것부터 차례로 되돌리고, 새 작업을 하면 다시 실행 목록이 비워진다.
#[test]
fn undoes_in_reverse_order_and_clears_redo_after_new_work() {
    let desk = Desk::new(&[("보고서.txt", "내용"), ("보관/메모.txt", "메모")]);
    let start = desk.disk();
    desk.run("rename", &["보고서.txt"], json!({"name":"보고서_v2.txt"})).unwrap();
    let moved = desk.run("move", &["보고서_v2.txt"], desk.to("보관")).unwrap();
    let removed = desk.run("trash", &["보관/메모.txt"], json!({})).unwrap();
    // 알림의 ‘실행 취소’는 그 알림에 적힌 작업이 마지막일 때만 되돌린다.
    assert!(desk.run("undo", &[], json!({"undoId":moved["undoId"]})).unwrap_err().contains("그 뒤에 다른 작업을 했습니다"));
    assert_eq!(desk.run("undo", &[], json!({"undoId":removed["undoId"]})).unwrap()["label"], "‘메모.txt’ 삭제");
    for _ in 0..2 {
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
}

// 만든 폴더에 그사이 다른 프로그램이 파일을 넣었으면, 무엇이 들어 있는지 알리고 폴더를 지우지 않는다.
#[test]
fn files_added_to_a_new_folder_survive_undo() {
    let desk = Desk::new(&[("메모.txt", "메모")]);
    let mut made = desk.to("");
    made["names"] = json!(["2026/01_계획", "2026/02_결과"]);
    desk.run("mkdirs", &[], made).unwrap();
    let added = desk.root.join("2026/02_결과/회의록.hwp");
    fs::write(&added, "중요").unwrap();
    let before = desk.disk();
    let error = desk.run("undo", &[], json!({})).unwrap_err();
    assert!(error.contains("02_결과/회의록.hwp") && error.contains("건너뛸 수 있습니다"), "{error}");
    assert_eq!(desk.disk(), before);
    // 옮기고 나면 되돌릴 수 있다. 폴더를 열어 보기만 해도 생기는 파일은 넣은 것으로 보지 않는다.
    fs::rename(&added, desk.root.join("회의록.hwp")).unwrap();
    fs::write(desk.root.join("2026/02_결과/.DS_Store"), "").unwrap();
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(desk.disk().into_keys().collect::<Vec<_>>(), ["메모.txt", "회의록.hwp"]);
    // 다시 만든 폴더도 마찬가지다.
    desk.run("redo", &[], json!({})).unwrap();
    fs::write(desk.root.join("2026/01_계획/초안.hwp"), "초안").unwrap();
    assert!(desk.run("undo", &[], json!({})).unwrap_err().contains("01_계획/초안.hwp"));
    assert_eq!(desk.disk()["2026/01_계획/초안.hwp"], "초안");
}

// 복사하거나 사본으로 만든 폴더, 압축을 푼 폴더도 그 뒤에 넣은 것이 있으면 휴지통으로 보내지 않는다.
#[test]
fn files_added_to_a_copied_folder_survive_undo() {
    let desk = Desk::new(&[("자료/원본.txt", "원본"), ("자료/그림/1.txt", "하나"), ("보관/메모.txt", "메모")]);
    let mut zip = desk.to("");
    zip["name"] = json!("자료.zip");
    desk.run("zip", &["자료"], zip).unwrap();
    let mut unzip = desk.to("");
    unzip["name"] = json!("풀린 자료");
    for (action, paths, extra, made) in [("copy", ["자료"], desk.to("보관"), "보관/자료"), ("duplicate", ["자료"], json!({}), "자료 사본"), ("unzip", ["자료.zip"], unzip, "풀린 자료")] {
        desk.run(action, &paths, extra).unwrap();
        let folder = desk.root.join(made);
        assert!(folder.is_dir(), "{action}: {made}");
        // 폴더를 열어 보기만 해도 생기는 파일이나 지운 파일은 넣은 것으로 보지 않는다.
        fs::write(folder.join(".DS_Store"), "").unwrap();
        for again in [false, true] {
            let added = folder.join("새 그림.txt");
            fs::write(&added, "나중에 넣은 그림").unwrap();
            // 넣은 만큼 지워 항목 수가 같아도 알아챈다.
            if again {
                let old = walkdir::WalkDir::new(&folder).into_iter().flatten().find(|item| item.file_name() == "원본.txt").unwrap();
                fs::remove_file(old.path()).unwrap();
            }
            let error = desk.run("undo", &[], json!({})).unwrap_err();
            assert!(error.contains(": 새 그림.txt. ") && error.contains("건너뛸 수 있습니다"), "{action}: {error}");
            assert_eq!(fs::read_to_string(&added).unwrap(), "나중에 넣은 그림");
            fs::remove_file(&added).unwrap();
            // 되돌렸다가 다시 실행한 폴더도 마찬가지다.
            desk.run("undo", &[], json!({})).unwrap();
            assert!(!folder.exists());
            desk.run("redo", &[], json!({})).unwrap();
            assert!(folder.is_dir());
        }
        desk.run("undo", &[], json!({})).unwrap();
    }
}

// 드라이브가 빠졌거나 네트워크가 끊긴 동안 되돌리기를 눌러도 기록이 남아, 다시 연결한 뒤 되돌릴 수 있다.
#[test]
fn undo_waits_for_a_disconnected_drive() {
    let desk = Desk::new(&[("표.txt", "표"), ("그림.txt", "그림"), ("보관/메모.txt", "메모")]);
    let (drive, away) = (desk.root.join("보관"), desk.root.join("빠진 드라이브"));
    for (action, paths, extra) in [("move", ["표.txt", "그림.txt"], desk.to("보관")), ("rename", ["보관/메모.txt", ""], json!({"name":"메모_v2.txt"})), ("copy", ["표.txt", ""], desk.to("보관"))] {
        let before = desk.disk();
        let paths: Vec<_> = paths.into_iter().filter(|path| !path.is_empty()).collect();
        desk.run(action, &paths, extra).unwrap();
        fs::rename(&drive, &away).unwrap();
        for _ in 0..2 {
            let error = desk.run("undo", &[], json!({})).unwrap_err();
            assert!(error.contains("폴더를 찾을 수 없습니다") && error.contains("건너뛸 수 있습니다"), "{action}: {error}");
        }
        assert!(!drive.exists());
        fs::rename(&away, &drive).unwrap();
        desk.run("undo", &[], json!({})).unwrap();
        assert_eq!(desk.disk(), before, "{action}");
    }
    // 옮긴 원래 자리의 드라이브가 빠졌을 때도 같다. 그 자리에 폴더를 만들 수 없으면 까닭을 알린다.
    desk.run("move", &["보관/메모.txt"], desk.to("")).unwrap();
    fs::rename(&drive, &away).unwrap();
    fs::write(&drive, "폴더가 아님").unwrap();
    let error = desk.run("undo", &[], json!({})).unwrap_err();
    assert!(error.contains("건너뛸 수 있습니다"), "{error}");
    fs::remove_file(&drive).unwrap();
    fs::rename(&away, &drive).unwrap();
    desk.run("undo", &[], json!({})).unwrap();
    assert_eq!(desk.disk()["보관/메모.txt"], "메모");
}

// 여러 파일 가운데 일부가 그 뒤에 없어졌으면 나머지를 되돌리고 몇 개가 빠졌는지 알린다.
#[test]
fn undoes_the_rest_when_some_files_are_gone() {
    let desk = Desk::new(&[("1.txt", "일"), ("2.txt", "이"), ("3.txt", "삼"), ("보관/메모.txt", "메모")]);
    desk.run("move", &["1.txt", "2.txt", "3.txt"], desk.to("보관")).unwrap();
    fs::remove_file(desk.root.join("보관/2.txt")).unwrap();
    assert_eq!(desk.run("undo", &[], json!({})).unwrap()["missing"], 1);
    assert_eq!(desk.disk().into_keys().collect::<Vec<_>>(), ["1.txt", "3.txt", "보관", "보관/메모.txt"]);
    assert_eq!(desk.run("redo", &[], json!({})).unwrap()["missing"], 0);
    assert_eq!(desk.disk().into_keys().collect::<Vec<_>>(), ["보관", "보관/1.txt", "보관/3.txt", "보관/메모.txt"]);
    // 파일을 바꾼 새 파일이 없어졌으면 바뀌기 전의 파일만 되살린다.
    let mut replace = desk.to("");
    replace["conflict"] = json!({"all":"replace"});
    fs::write(desk.root.join("1.txt"), "옛 일").unwrap();
    desk.run("move", &["보관/1.txt"], replace).unwrap();
    fs::remove_file(desk.root.join("1.txt")).unwrap();
    assert_eq!(desk.run("undo", &[], json!({})).unwrap()["missing"], 1);
    assert_eq!(desk.disk()["1.txt"], "옛 일");
    desk.check_index();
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
        assert_eq!((done["count"].as_u64(), done["skipped"].as_u64(), done["numbered"].as_u64()), (Some(3), Some(1), Some(1)));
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
        // 한 항목이면 번호가 붙은 새 이름을 알려 준다.
        let mut request = desk.to("보관");
        request["conflict"] = json!({"all":"both"});
        assert_eq!(desk.run(action, &["건너뛸.txt"], request).unwrap()["names"], json!(["건너뛸 (1).txt"]));
    }
}

// 대소문자만 다른 이름의 파일을 바꾸거나 폴더를 합쳤다가 되돌리면 이름의 표기까지 그대로 돌아온다.
#[test]
fn names_that_differ_only_in_case_keep_their_spelling() {
    let desk = Desk::new(&[("Plan.TXT", "새 내용"), ("Docs/A.txt", "새 내용"), ("Docs/b.txt", "새 파일"), ("Docs/Sub/c.txt", "새 폴더"), ("보관/plan.txt", "옛 내용"), ("보관/docs/a.txt", "옛 내용"), ("보관/docs/z.txt", "그대로")]);
    for action in ["copy", "move"] {
        let mut request = desk.to("보관");
        request["conflict"] = json!({"all":"replace"});
        desk.round_trip(action, &["Plan.TXT", "Docs"], request);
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
    assert!(error.contains("b.txt") && error.contains("권한") && error.contains("먼저 끝난 항목은 실행 취소로"), "{error}");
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

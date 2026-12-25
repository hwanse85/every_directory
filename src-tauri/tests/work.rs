// 업무 흐름 도구 시험: 모으기·버전·일괄 만들기·목록 이름 바꾸기·글과 그림 붙여넣기
mod common;
use common::Desk;
use every_directory_lib::{dispatch, model::Location, operations};
use serde_json::{json, Value};
use std::{
    fs,
    io::Read,
    time::{Duration, SystemTime},
};

// 결과의 이름 목록
fn names(value: &Value) -> Vec<&str> {
    value["names"].as_array().unwrap().iter().map(|name| name.as_str().unwrap()).collect()
}

impl Desk {
    // 파일을 고친 날짜를 며칠 전으로 바꾼다.
    fn age(&self, path: &str, days: u64) {
        let file = fs::File::options().write(true).open(self.root.join(path)).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(days * 86_400)).unwrap();
    }
    fn versions(&self, path: &str) -> Vec<String> {
        let found = dispatch(&self.engine, "versions", json!({"rootId":self.id,"path":path})).unwrap();
        assert_eq!(found["total"], found["entries"].as_array().unwrap().len());
        let paths: Vec<String> = found["entries"].as_array().unwrap().iter().map(|entry| entry["path"].as_str().unwrap().to_owned()).collect();
        assert_eq!(found["newer"], paths.iter().position(|found| found == path).unwrap());
        paths
    }
}

// 엑셀에서 붙여넣은 목록으로 폴더를 한 번에 만들고, 이미 있는 폴더는 건드리지 않는다.
#[test]
fn makes_many_folders_at_once() {
    let desk = Desk::new(&[("과제/01_기획/메모.txt", "그대로"), ("과제/파일", "파일")]);
    let list = |names: Value| {
        let mut extra = desk.to("과제");
        extra["names"] = names;
        extra
    };
    let made = desk.round_trip("mkdirs", &[], list(json!(["01_기획", "02_설계/도면", "02_설계/계산서", "03_시공"])));
    assert_eq!((&made["count"], &made["existing"], names(&made)), (&json!(4), &json!(1), vec!["02_설계", "03_시공"]));
    assert_eq!(made["undo"], "‘02_설계’ 외 3개 폴더 만들기");
    // 잘못된 이름이 하나라도 있으면 아무것도 만들지 않는다.
    let before = desk.disk();
    for wrong in [json!(["정상", "나쁜:이름"]), json!(["정상", "파일/하위"]), json!(["정상", "../밖"]), json!(["정상", "a//b"]), json!([])] {
        assert!(desk.run("mkdirs", &[], list(wrong.clone())).is_err(), "{wrong}");
        assert_eq!(desk.disk(), before);
    }
}

// 엑셀에서 붙여넣은 이름으로 고른 순서대로 바꾼다. 서로 맞바꾸는 이름도 된다.
#[test]
fn renames_from_a_list() {
    let desk = Desk::new(&[("1.txt", "가"), ("2.txt", "나"), ("3.txt", "다")]);
    let renamed = desk.round_trip("batchRename", &["3.txt", "1.txt", "2.txt"], json!({"names":["1.txt", "2.txt", "계획.txt"]}));
    assert_eq!(names(&renamed), ["1.txt", "2.txt", "계획.txt"]);
    let before = desk.disk();
    for (wrong, message) in [(json!(["하나.txt"]), "새 이름은 1개"), (json!(["같은.txt", "같은.TXT", "다른.txt"]), "중복"), (json!(["a.txt", "b?.txt", "c.txt"]), "b?.txt")] {
        let error = desk.run("batchRename", &["1.txt", "2.txt", "3.txt"], json!({"names":wrong})).unwrap_err();
        assert!(error.contains(message), "{error}");
        assert_eq!(desk.disk(), before);
    }
}

// 다음 버전으로 복제하면 원본은 그대로이고, 새 파일이 가장 최근 파일이 된다.
#[test]
fn duplicates_as_the_next_version() {
    let today = chrono::Local::now().format("%Y%m%d").to_string();
    let desk = Desk::new(&[("계획서_v2.hwp", "둘"), ("계획서_v4.hwp", "넷"), ("보고_20200101.xlsx", "보고"), ("도면/도면 Rev.09.dwg", "도면")]);
    desk.age("계획서_v2.hwp", 30);
    let next = desk.round_trip("nextVersion", &["계획서_v2.hwp", "보고_20200101.xlsx"], json!({}));
    let dated = format!("보고_{today}.xlsx");
    assert_eq!(names(&next), ["계획서_v5.hwp", &dated]);
    assert_eq!(next["undo"], "‘계획서_v2.hwp’ 외 1개 새 버전 만들기");
    desk.run("nextVersion", &["계획서_v2.hwp", "도면/도면 Rev.09.dwg"], json!({})).unwrap();
    assert_eq!(desk.disk()["계획서_v5.hwp"], "둘");
    assert_eq!(desk.disk()["도면/도면 Rev.10.dwg"], "도면");
    let age = fs::metadata(desk.root.join("계획서_v5.hwp")).unwrap().modified().unwrap().elapsed().unwrap_or_default();
    assert!(age < Duration::from_secs(60), "{age:?}");
    assert_eq!(desk.versions("계획서_v2.hwp")[0], "계획서_v5.hwp");
}

// 다른 폴더에 흩어진 같은 문서를 최신순으로 모으고, 방금 만든 파일도 빠뜨리지 않는다.
#[test]
fn gathers_versions_newest_first() {
    let desk = Desk::new(&[
        ("진행/사업계획서_v3_최종.hwp", "3"), ("진행/사업계획서_v2.hwp", "2"), ("보관/2026/사업계획서 초안.hwp", "1"), ("보관/사업계획서_v3_최종.pdf", "p"),
        ("진행/사업계획서_v3_최종.xlsx", "다른 형식"), ("진행/사업계획.hwp", "다른 문서"), ("진행/~$사업계획서_v2.hwp", "임시"), ("보관/신사업계획서_v1.hwp", "다른 문서"),
    ]);
    for (path, days) in [("진행/사업계획서_v3_최종.hwp", 1), ("보관/사업계획서_v3_최종.pdf", 2), ("진행/사업계획서_v2.hwp", 5), ("보관/2026/사업계획서 초안.hwp", 40)] {
        desk.age(path, days);
    }
    desk.engine.scan(&json!({"absolutePath":desk.root})).unwrap();
    let all = ["진행/사업계획서_v3_최종.hwp", "보관/사업계획서_v3_최종.pdf", "진행/사업계획서_v2.hwp", "보관/2026/사업계획서 초안.hwp"];
    for path in all.into_iter().filter(|path| path.ends_with(".hwp")) {
        assert_eq!(desk.versions(path), all, "{path}");
    }
    // PDF만으로는 무엇을 내보낸 것인지 알 수 없어 한글·엑셀 원본을 모두 보여 준다.
    assert_eq!(desk.versions("보관/사업계획서_v3_최종.pdf").len(), 5);
    // 색인이 모르는 새 파일
    fs::write(desk.root.join("진행/사업계획서_v4.hwp"), "4").unwrap();
    assert_eq!(desk.versions("진행/사업계획서_v2.hwp")[0], "진행/사업계획서_v4.hwp");
    assert_eq!(desk.versions("진행/사업계획.hwp"), ["진행/사업계획.hwp"]);
}

// 버전이 아주 많아 고른 파일이 목록에서 잘려도 더 새 버전이 몇 개인지 알린다.
#[test]
fn shows_a_file_once_when_connected_folders_overlap() {
    let desk = Desk::new(&[("계약/사업계획서_v1.hwp", "1"), ("계약/사업계획서_v2.hwp", "2"), ("보관/사업계획서_v3.hwp", "3"), ("계약/사업계획서 요약.hwp", "4")]);
    // 연결 폴더 안의 폴더를 따로 또 연결했다.
    let inner = desk.engine.scan(&json!({"absolutePath": desk.root.join("계약")})).unwrap().id;
    for (id, path, names) in [
        (&desk.id, "계약/사업계획서_v2.hwp", ["계약/사업계획서_v1.hwp", "계약/사업계획서_v2.hwp", "보관/사업계획서_v3.hwp"]),
        (&inner, "사업계획서_v2.hwp", ["보관/사업계획서_v3.hwp", "사업계획서_v1.hwp", "사업계획서_v2.hwp"]),
    ] {
        let found = dispatch(&desk.engine, "versions", json!({"rootId": id, "path": path})).unwrap();
        let mut paths: Vec<&str> = found["entries"].as_array().unwrap().iter().map(|entry| entry["path"].as_str().unwrap()).collect();
        paths.sort();
        assert_eq!((paths, found["total"].as_u64()), (names.to_vec(), Some(3)));
        assert_eq!(found["similar"].as_array().unwrap().len(), 1);
    }
    // 전체에서 찾을 때도 한 번만 나오고, 폴더를 골라 찾으면 그 폴더의 것으로 나온다.
    let search = |options: serde_json::Value| dispatch(&desk.engine, "search", options).unwrap();
    assert_eq!(search(json!({"query": "사업계획서"}))["total"], 4);
    assert_eq!(search(json!({"query": "사업계획서", "rootId": desk.id}))["total"], 4);
    assert_eq!(search(json!({"query": "사업계획서", "rootId": inner}))["total"], 3);
}

#[test]
fn counts_newer_versions_beyond_the_list() {
    let files: Vec<(String, u64)> = (1..=230).map(|number| (format!("일지_rev{number}.txt"), 231 - number)).collect();
    let desk = Desk::new(&files.iter().map(|(name, _)| (name.as_str(), "일지")).collect::<Vec<_>>());
    for (name, days) in &files {
        desk.age(name, *days);
    }
    let found = dispatch(&desk.engine, "versions", json!({"rootId":desk.id,"path":"일지_rev10.txt"})).unwrap();
    assert_eq!((&found["total"], &found["newer"], found["entries"].as_array().unwrap().len()), (&json!(230), &json!(220), 200));
    assert_eq!(found["entries"][0]["name"], "일지_rev230.txt");
}

// 폴더가 달라 이름이 겹치는 항목도 번호를 붙여 모두 압축한다.
#[test]
fn zips_items_with_the_same_name_from_different_folders() {
    let desk = Desk::new(&[("가/표.xlsx", "가"), ("나/표.xlsx", "나"), ("다/자료/속.txt", "다"), ("라/자료/속.txt", "라")]);
    let mut extra = desk.to("");
    extra["name"] = json!("모음.zip");
    desk.run("zip", &["가/표.xlsx", "나/표.xlsx", "다/자료", "라/자료"], extra).unwrap();
    let mut archive = zip::ZipArchive::new(fs::File::open(desk.root.join("모음.zip")).unwrap()).unwrap();
    for (name, content) in [("표.xlsx", "가"), ("표 (1).xlsx", "나"), ("자료/속.txt", "다"), ("자료 (1)/속.txt", "라")] {
        let mut text = String::new();
        archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, content, "{name}");
    }
}

// 붙여넣은 글과 그림은 새 파일이 되고, 같은 이름은 번호를 붙이며 되돌릴 수 있다.
#[test]
fn pasted_content_becomes_a_new_file() {
    let desk = Desk::new(&[("메모.txt", "원래"), ("받은 파일/a.txt", "a")]);
    let to = Location { root_id: desk.id.clone(), path: String::new() };
    let made = operations::paste_content(&desk.engine, "메모.txt", "새 글".as_bytes(), &to).unwrap();
    assert_eq!((names(&made), &made["undo"]), (vec!["메모 (1).txt"], &json!("‘메모 (1).txt’ 붙여넣기")));
    assert_eq!((desk.disk()["메모.txt"].as_str(), desk.disk()["메모 (1).txt"].as_str()), ("원래", "새 글"));
    desk.check_index();
    desk.run("undo", &[], json!({})).unwrap();
    assert!(!desk.disk().contains_key("메모 (1).txt"));
    let file = Location { root_id: desk.id.clone(), path: "메모.txt".into() };
    assert!(operations::paste_content(&desk.engine, "a.txt", b"x", &file).is_err());
}

// 모아 둔 항목을 다시 읽으면 바뀐 크기를 보여 주고, 없어진 항목은 비워 둔다.
#[test]
fn reads_collected_entries_and_marks_missing_ones() {
    let desk = Desk::new(&[("가/a.txt", "a"), ("나/b.txt", "b")]);
    fs::write(desk.root.join("가/a.txt"), "길어진 내용").unwrap();
    fs::remove_file(desk.root.join("나/b.txt")).unwrap();
    let locations = json!([{"rootId":desk.id,"path":"가/a.txt"}, {"rootId":desk.id,"path":"나/b.txt"}, {"rootId":"없는 폴더","path":"c.txt"}]);
    let entries = dispatch(&desk.engine, "entries", locations).unwrap();
    assert_eq!(entries[0]["size"], "길어진 내용".len());
    assert!(entries[1].is_null() && entries[2].is_null());
}

// 모음은 다시 켜도 남아 있고, 같은 항목은 한 번만 담기며, 넘치면 하나도 담지 않는다.
#[test]
fn collects_files_from_several_folders() {
    let many: Vec<(String, &str)> = (0..199).map(|n| (format!("많은 파일/{n}.txt"), "x")).collect();
    let mut files: Vec<(&str, &str)> = many.iter().map(|(path, content)| (path.as_str(), *content)).collect();
    files.extend([("가/a.hwp", "a"), ("나/b.xlsx", "b")]);
    let desk = Desk::new(&files);
    let request = |action: &str, paths: &[&str]| {
        let locations: Vec<Value> = paths.iter().map(|path| json!({"rootId":desk.id,"path":path})).collect();
        dispatch(&desk.engine, "quickAccess", json!({"action":action,"locations":locations}))
    };
    let kept = |value: &Value| value["basket"].as_array().unwrap().iter().map(|item| item["path"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    request("collect", &["가/a.hwp"]).unwrap();
    assert_eq!(kept(&request("collect", &["나/b.xlsx", "가/a.hwp", "나"]).unwrap()), ["가/a.hwp", "나/b.xlsx", "나"]);
    assert_eq!(kept(&request("discard", &["나"]).unwrap()), ["가/a.hwp", "나/b.xlsx"]);
    // 없는 파일이 섞이거나 200개를 넘으면 그대로 둔다.
    assert!(request("collect", &["많은 파일/0.txt", "없는 파일.txt"]).is_err());
    let paths: Vec<&str> = many.iter().map(|(path, _)| path.as_str()).collect();
    assert!(request("collect", &paths).unwrap_err().contains("200개까지"));
    assert_eq!(kept(&request("snapshot", &[]).unwrap()), ["가/a.hwp", "나/b.xlsx"]);
    assert_eq!(kept(&request("collect", &paths[..198]).unwrap()).len(), 200);
    assert!(kept(&request("clearBasket", &[]).unwrap()).is_empty());
}

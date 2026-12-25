// 찾기 다듬기 회귀 시험: 관련도 순서, 폴더 안에서 찾기, 기간, 하이픈 없는 문서 번호, 본문과 일치한 문장, 최근 문서
use every_directory_lib::{
    model::{Entry, Root, SearchOptions, SearchResult},
    search::Index,
};
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};

// "폴더/이름"과 수정 시각으로 색인 항목을 만든다. 이름에 점이 없으면 폴더다.
fn entry(path: &str, modified: u64) -> Entry {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let extension = name.rsplit_once('.').map(|(_, ext)| ext.to_lowercase()).unwrap_or_default();
    Entry {
        id: format!("root:{path}"),
        root_id: "root".into(),
        path: path.into(),
        parent: parent.into(),
        name: name.into(),
        kind: if extension.is_empty() { "directory" } else { "file" }.into(),
        extension,
        size: Some(1),
        modified,
        hidden: false,
        created: None,
        accessed: None,
        readonly: false,
    }
}

// (경로, 수정 시각) 목록으로 색인을 만든다.
fn index(files: &[(&str, u64)]) -> Index {
    let mut index = Index::default();
    index.replace(files.iter().map(|(path, modified)| entry(path, *modified)).collect());
    index
}

// 초성+일반 방식으로 찾은 결과
fn search(index: &Index, mut options: Value) -> SearchResult {
    options["mode"] = json!("initials");
    let options: SearchOptions = serde_json::from_value(options).unwrap();
    index.search(&options).unwrap()
}

// 찾은 항목의 이름 목록
fn names(result: &SearchResult) -> Vec<&str> {
    result.entries.iter().map(|entry| entry.name.as_str()).collect()
}

#[test]
fn best_matches_come_first_and_newer_files_win_ties() {
    let index = index(&[
        ("가/회의 계약 목록.xlsx", 900),
        ("가/계약.hwp", 1),
        ("나/계약 변경.docx", 5),
        ("나/계약 검토.docx", 9),
        ("다/개인 약속.txt", 999),
        ("다/납품 계약.pdf", 100),
    ]);
    // 정확히 같은 이름 > 앞부분 > 포함(최근 수정부터)
    assert_eq!(names(&search(&index, json!({"query": "계약"}))), ["계약.hwp", "계약 검토.docx", "계약 변경.docx", "회의 계약 목록.xlsx", "납품 계약.pdf"]);
    // 초성으로 찾으면 초성만 맞는 이름은 서로 최근 수정 순서
    let initials = search(&index, json!({"query": "ㄱㅇ"}));
    assert_eq!(names(&initials)[0], "개인 약속.txt");
    assert_eq!(initials.total, 6);
    // 열을 골라 정렬하면 그 순서를 따른다.
    assert_eq!(names(&search(&index, json!({"query": "계약", "sortBy": "modified"})))[0], "계약.hwp");
}

#[test]
fn literal_matches_come_before_initials() {
    // 초성만 맞는 이름이 더 최근이어도, 친 글자가 그대로 있는 이름이 정확히 일치 > 앞부분 > 포함 순서로 앞에 온다.
    let index = index(&[
        ("개인 약속.txt", 999),
        ("기안 용지.xlsx", 998),
        ("색인 ㄱㅇ 목록.txt", 3),
        ("ㄱㅇ 색인표.txt", 2),
        ("ㄱㅇ.txt", 1),
    ]);
    assert_eq!(names(&search(&index, json!({"query": "ㄱㅇ"}))), ["ㄱㅇ.txt", "ㄱㅇ 색인표.txt", "색인 ㄱㅇ 목록.txt", "개인 약속.txt", "기안 용지.xlsx"]);
}

#[test]
fn separators_do_not_push_a_matching_name_back() {
    // 띄어쓰기와 _ - . 만 다른 이름은 친 글자 그대로인 이름과 같은 자리에 온다.
    let index = index(&[
        ("검토 의견 계약.hwp", 999),
        ("계약서 검토.hwp", 998),
        ("변경_계약-검토 요청.hwp", 5),
        ("계약 검토 결과.hwp", 4),
        ("계약_검토_의견.hwp", 3),
        ("계약_검토.docx", 2),
        ("계약 검토.hwp", 1),
    ]);
    let expected = ["계약_검토.docx", "계약 검토.hwp", "계약 검토 결과.hwp", "계약_검토_의견.hwp", "변경_계약-검토 요청.hwp"];
    assert_eq!(names(&search(&index, json!({"query": "계약 검토"})))[..5], expected);
    assert_eq!(names(&search(&index, json!({"query": "계약검토"}))), expected);
}

#[test]
fn overlapping_connected_folders_show_a_file_once() {
    // 바깥 폴더(업무)와 그 안의 폴더(업무/계약)를 둘 다 연결했다. 안쪽에서는 ‘비공개’를 색인에서 뺐다.
    let mut index = Index::default();
    index.set_roots([("outer", "/자료/업무"), ("inner", "/자료/업무/계약")].map(|(id, path)| Root { id: id.into(), absolute_path: path.into(), ..Default::default() }));
    let item = |root: &str, path: &str| Entry { id: format!("{root}:{path}"), root_id: root.into(), ..entry(path, 1) };
    index.replace(vec![
        item("outer", "계약"),
        item("outer", "계약/용역 계약서.hwp"),
        item("outer", "계약/2026"),
        item("outer", "계약/2026/물품 계약서.hwp"),
        item("outer", "계약/비공개/비공개 계약서.hwp"),
        item("outer", "계약금/계약금 내역.xlsx"),
        item("inner", "용역 계약서.hwp"),
        item("inner", "2026"),
        item("inner", "2026/물품 계약서.hwp"),
    ]);
    let found = |options: Value| {
        let mut ids: Vec<String> = search(&index, options).entries.into_iter().map(|entry| entry.id).collect();
        ids.sort();
        ids
    };
    assert_eq!(found(json!({"query": "계약"})), ["inner:2026/물품 계약서.hwp", "inner:용역 계약서.hwp", "outer:계약", "outer:계약/비공개/비공개 계약서.hwp", "outer:계약금/계약금 내역.xlsx"]);
    // 바깥 폴더를 골라 찾으면 그 안의 것을 모두 보여 준다.
    assert_eq!(found(json!({"query": "계약서", "rootId": "outer"})).len(), 3);
    assert_eq!(found(json!({"query": "계약서", "rootId": "outer", "folder": "계약/2026"})), ["outer:계약/2026/물품 계약서.hwp"]);
    // Spotlight가 알려 준 파일은 겹친 연결 폴더 모두의 항목으로 본다.
    assert_eq!(index.ids_for_path(Path::new("/자료/업무/계약/2026/물품 계약서.hwp")).collect::<Vec<_>>(), ["outer:계약/2026/물품 계약서.hwp", "inner:2026/물품 계약서.hwp"]);
    // 안쪽 폴더를 아직 색인하지 못했으면 바깥 폴더의 것을 그대로 보여 준다.
    let mut index = Index::default();
    index.set_roots([("outer", "/자료/업무"), ("inner", "/자료/업무/계약")].map(|(id, path)| Root { id: id.into(), absolute_path: path.into(), ..Default::default() }));
    index.replace(vec![item("outer", "계약/용역 계약서.hwp")]);
    assert_eq!(search(&index, json!({"query": "계약서"})).total, 1);
}

#[test]
fn searches_only_inside_the_chosen_folder() {
    let index = index(&[("2026", 1), ("2026/계약", 1), ("2026/계약/용역 계약서.hwp", 2), ("2026/계약/변경/변경 계약서.hwp", 3), ("2026/계약금/계약금 내역.xlsx", 4), ("계약서 양식.hwp", 5)]);
    let inside = search(&index, json!({"query": "계약", "rootId": "root", "folder": "2026/계약"}));
    assert_eq!(names(&inside), ["변경 계약서.hwp", "용역 계약서.hwp"]);
    // 폴더를 고르지 않으면 모두 찾고, 없는 폴더에서는 아무것도 찾지 않는다.
    assert_eq!(search(&index, json!({"query": "계약", "rootId": "root", "folder": ""})).total, 5);
    assert_eq!(search(&index, json!({"query": "계약", "rootId": "root", "folder": "2025"})).total, 0);
}

#[test]
fn narrows_by_modified_time_and_shows_recent_documents_without_a_query() {
    let index = index(&[("오늘.hwp", 5_000), ("어제.docx", 4_000), ("오늘.png", 5_500), ("작년.pdf", 10), ("폴더", 9_000), ("한글 문서.show", 4_500)]);
    assert_eq!(names(&search(&index, json!({"query": "", "modifiedAfter": 4_600}))), ["폴더", "오늘.png", "오늘.hwp"]);
    // 검색어 없이 문서만 고르면 최근 수정한 문서부터 보인다.
    assert_eq!(names(&search(&index, json!({"query": "", "category": "document"}))), ["오늘.hwp", "한글 문서.show", "어제.docx", "작년.pdf"]);
}

#[test]
fn finds_document_numbers_typed_without_separators() {
    let index = index(&[("도면/ABC-123-MD_045 개정2.dwg", 1), ("도면/ABC-129-MD-045.dwg", 1), ("공문/2026.03-117호.hwp", 1), ("공문/A1 B2.txt", 1)]);
    for (query, expected) in [("abc123", "ABC-123-MD_045 개정2.dwg"), ("abc-123md045", "ABC-123-MD_045 개정2.dwg"), ("ABC_123", "ABC-123-MD_045 개정2.dwg"), ("202603117", "2026.03-117호.hwp"), ("2026-03", "2026.03-117호.hwp")] {
        assert_eq!(names(&search(&index, json!({"query": query}))), [expected], "{query}");
    }
    // 짧은 번호까지 느슨하게 찾으면 엉뚱한 파일이 섞이므로 네 글자부터 적용한다.
    assert_eq!(search(&index, json!({"query": "1b2"})).total, 0);
}

#[test]
fn finds_joined_consonants_written_in_the_name() {
    // ‘ㄳ’은 두 초성 ㄱㅅ으로도 찾는다. 이름에 ‘ㄳ’이 그대로 적힌 파일이 먼저 나온다.
    let index = index(&[("감사 인사.txt", 9), ("ㄳ 메모.txt", 1), ("회의록.txt", 5)]);
    for content in [false, true] {
        assert_eq!(names(&search(&index, json!({"query": "ㄳ", "searchContent": content}))), ["ㄳ 메모.txt", "감사 인사.txt"], "본문 찾기 {content}");
    }
}

#[test]
fn finds_words_inside_documents_and_shows_the_sentence() {
    let mut index = index(&[("위약금 규정.hwp", 1), ("용역 계약.docx", 5), ("회의록.docx", 9)]);
    let long = format!("{} 제12조(손해배상) 위약금은 계약 금액의 10%로 한다. {}", "앞 문장 ".repeat(40), "뒤 문장 ".repeat(40));
    index.set_content(HashMap::from([("root:용역 계약.docx".to_owned(), long), ("root:회의록.docx".to_owned(), "다음 회의는 월요일".to_owned())]));
    // 본문을 켜지 않으면 이름에서만 찾는다.
    let by_name = search(&index, json!({"query": "위약금"}));
    assert_eq!((names(&by_name), by_name.snippets.len()), (vec!["위약금 규정.hwp"], 0));
    // 본문을 켜면 이름이 맞은 파일 다음에 본문이 맞은 파일과 그 문장을 보여 준다.
    let both = search(&index, json!({"query": "위약금", "searchContent": true}));
    assert_eq!(names(&both), ["위약금 규정.hwp", "용역 계약.docx"]);
    let sentence = &both.snippets["root:용역 계약.docx"];
    assert!(sentence.contains("위약금은 계약 금액의 10%로 한다") && sentence.starts_with('…') && sentence.ends_with('…'), "{sentence}");
    assert!(sentence.chars().count() < 130);
    // 낱말 하나는 이름에, 하나는 본문에 있어도 찾는다.
    assert_eq!(names(&search(&index, json!({"query": "용역 위약금", "searchContent": true}))), ["용역 계약.docx"]);
}

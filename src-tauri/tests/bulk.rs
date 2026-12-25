// 대량 작업 시험: 사진 수천 장을 한꺼번에 복사·이동·이름 바꾸기·삭제하고 되돌린다.
mod common;
use common::Desk;
use serde_json::{json, Value};
use std::{fs, time::Instant};

// 기본 개수. BULK=5000처럼 환경 변수로 늘려 최대 개수의 속도를 잴 수 있다.
const COUNT: usize = 1500;

// 작업·되돌리기·다시 실행을 차례로 하며 결과 개수와 색인을 확인하고, 걸린 시간을 찍는다.
fn cycle(desk: &Desk, action: &str, paths: &[&str], extra: Value, folder: &str, expected: usize) {
    let count = |folder: &str| fs::read_dir(desk.root.join(folder)).unwrap().filter(|item| !item.as_ref().unwrap().file_name().to_string_lossy().starts_with('.')).count();
    let before = count(folder);
    let mut times = vec![];
    for (step, target) in [("do", expected), ("undo", before), ("redo", expected), ("undo", before)] {
        let started = Instant::now();
        let done = if step == "do" { desk.run(action, paths, extra.clone()) } else { desk.run(step, &[], json!({})) };
        done.unwrap_or_else(|error| panic!("{action} {step}: {error}"));
        times.push(format!("{step} {:.2}s", started.elapsed().as_secs_f64()));
        assert_eq!(count(folder), target, "{action} {step}");
        desk.check_index();
    }
    println!("{action} {}개: {}", paths.len(), times.join(", "));
}

#[test]
fn handles_thousands_of_files_at_once() {
    let count = std::env::var("BULK").map_or(COUNT, |count| count.parse().unwrap());
    let desk = Desk::new(&[("사진/설명.txt", "설명"), ("보관/안내.txt", "안내")]);
    let names: Vec<String> = (0..count).map(|i| format!("사진/IMG_{i:04}.jpg")).collect();
    for name in &names {
        fs::write(desk.root.join(name), name).unwrap();
    }
    desk.engine.refresh(&[desk.root.join("사진")]).unwrap();
    let paths: Vec<&str> = names.iter().map(String::as_str).collect();
    cycle(&desk, "copy", &paths, desk.to("보관"), "보관", count + 1);
    cycle(&desk, "move", &paths, desk.to("보관"), "보관", count + 1);
    cycle(&desk, "batchRename", &paths, json!({"rule":{"find":"IMG","replace":"현장","prefix":"","suffix":"","regex":false,"caseSensitive":false,"preserveExtension":true,"number":false,"start":1,"padding":2}}), "사진", count + 1);
    cycle(&desk, "trash", &paths, json!({}), "사진", 1);
}

#[test]
fn refuses_more_than_the_limit_without_touching_anything() {
    let desk = Desk::new(&[("자료/가.txt", "가")]);
    let names: Vec<String> = (0..5001).map(|i| format!("자료/{i}.txt")).collect();
    let paths: Vec<&str> = names.iter().map(String::as_str).collect();
    let error = desk.run("trash", &paths, json!({})).unwrap_err();
    assert!(error.contains("5000개까지") && error.contains("5001개"), "{error}");
    assert!(desk.run("trash", &[], json!({})).unwrap_err().contains("선택해 주세요"));
    assert!(desk.root.join("자료/가.txt").exists());
}

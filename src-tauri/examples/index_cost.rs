// 색인 비용 측정 도구. 채점 기준(docs/office-productivity-plan.md)의 A1·E1·E2·E4·E5를 잰다.
//   cargo run --release --example index_cost -- make <폴더> [항목 수]   업무 폴더를 닮은 합성 색인을 만든다(기본 30만)
//   cargo run --release --example index_cost -- measure <데이터 폴더>    읽는 시간·메모리·검색·저장 크기를 잰다
//   cargo run --release --example index_cost -- update <폴더>           make로 만든 폴더에서 파일 하나가 바뀔 때의 비용을 잰다
use every_directory_lib::{
    model::{Entry, Root, SearchOptions},
    store::{write_json, DiskIndex, Engine, Snapshot},
};
use serde_json::json;
use std::{collections::HashMap, fs, path::Path, time::Instant};

const TEAMS: &[&str] = &["기획조정실", "재무회계팀", "인사총무팀", "설계기술처", "구매계약부", "품질보증실", "정보보안팀", "사업관리처"];
const SUBJECTS: &[&str] = &["월간 실적", "주간 업무", "계약 검토", "예산 집행", "교육 훈련", "설비 점검", "협력사 평가", "안전 관리", "회의", "출장", "인증 심사", "기술 자료", "정산", "입찰 공고", "사업 계획", "성과 평가"];
const KINDS: &[&str] = &["보고서", "회의록", "품의서", "계획서", "결과", "견적서", "요청서", "명세서", "정산표", "제안서", "공문", "체크리스트"];
const TYPES: &[&str] = &["hwp", "hwpx", "xlsx", "docx", "pptx", "pdf", "jpg", "txt", "zip", "dwg"];

// 현재 프로세스의 상주 메모리(MB)
fn rss() -> f64 {
    let output = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8_lossy(&output.stdout).trim().parse::<f64>().unwrap_or(0.0) / 1024.0
}

// 걸린 시간(밀리초)을 함께 돌려준다.
fn timed<T>(work: impl FnOnce() -> T) -> (T, f64) {
    let started = Instant::now();
    let value = work();
    (value, started.elapsed().as_secs_f64() * 1000.0)
}

// 업무 폴더를 닮은 항목을 만든다. 번호를 섞어 이름·부서·종류가 고르게 나오게 한다.
fn entry(n: usize) -> Entry {
    let mix = |salt: usize| (n.wrapping_mul(2_654_435_761).wrapping_add(salt * 40_503) >> 7) % 1_000_003;
    let year = 2017 + mix(1) % 10;
    let extension = TYPES[mix(5) % TYPES.len()];
    let subject = SUBJECTS[mix(2) % SUBJECTS.len()];
    let parent = format!("{}/{year}년/{:02}월/{subject}_{}", TEAMS[mix(3) % TEAMS.len()], 1 + mix(4) % 12, mix(6) % 30);
    let name = match mix(7) % 4 {
        0 => format!("AB-{:04}-{:03}_{subject} {}.{extension}", mix(8) % 10_000, mix(9) % 1000, KINDS[mix(10) % KINDS.len()]),
        1 => format!("{year}{:02}{:02}_{subject}_{}_v{}.{extension}", 1 + mix(4) % 12, 1 + mix(11) % 28, KINDS[mix(10) % KINDS.len()], mix(12) % 9),
        2 => format!("{subject} {}({n}).{extension}", KINDS[mix(10) % KINDS.len()]),
        _ => format!("scan_{n:07}.{extension}"),
    };
    Entry {
        id: format!("root:{parent}/{name}"), root_id: "root".into(), path: format!("{parent}/{name}"), parent, name, kind: "file".into(), extension: extension.into(),
        size: Some(1000 + mix(13) as u64), modified: 1_500_000_000_000 + mix(14) as u64 * 290_000, hidden: false,
        created: Some(1_490_000_000_000 + mix(15) as u64 * 290_000), accessed: Some(1_790_000_000_000), readonly: false,
    }
}

// 이전 형식으로 저장한 뒤 한 번 열어 새 형식으로 바꾼다.
fn make(base: &Path, count: usize) {
    let (files, data) = (base.join("files"), base.join("data"));
    fs::create_dir_all(&files).unwrap();
    fs::create_dir_all(&data).unwrap();
    let root = Root { id: "root".into(), name: "files".into(), absolute_path: files.canonicalize().unwrap().to_string_lossy().into_owned(), count, last_indexed: 1, ..Default::default() };
    write_json(&data.join("index.json"), &DiskIndex { format: 1, generation: String::new(), sequence: 0, snapshots: vec![Snapshot { root, entries: (0..count).map(entry).collect() }] }).unwrap();
    println!("이전 형식 {:.1}MB", fs::metadata(data.join("index.json")).unwrap().len() as f64 / 1e6);
    let (_, elapsed) = timed(|| Engine::new(data.clone()).unwrap());
    println!("처음 한 번 바꾸는 시간 {:.2}초", elapsed / 1000.0);
}

// 저장된 색인을 읽고 검색한다.
fn measure(data: &Path) {
    let before = rss();
    let (engine, elapsed) = timed(|| Engine::new(data.to_path_buf()).unwrap());
    let count = engine.store.lock().unwrap().index.len();
    let bytes = fs::metadata(data.join("index.bin")).unwrap().len();
    println!("항목 {count} · 읽기 {:.2}초 · 메모리 {:.0}MB(시작 전 {before:.0}MB) · 색인 파일 {:.1}MB(항목당 {:.0}바이트)", elapsed / 1000.0, rss(), bytes as f64 / 1e6, bytes as f64 / count as f64);
    let store = engine.store.lock().unwrap();
    let queries = [("보고서", false), ("ㅂㄱㅅ", false), ("ㅇㅅㅈㅎ ㅂㄱㅅ", false), ("재무 정산표 xlsx", true), ("AB-0123", false), ("ab0123", false), ("업", true), ("a", false), ("", false), ("ext:pdf dm:>=2026-01-01", false), ("kind:문서", false), ("회의록|품의서 !ext:pdf", false), ("없는이름없는이름", true)];
    let mut slowest = 0f64;
    for (query, full) in queries {
        for (sort, label) in [(None, "관련도"), (Some("modified"), "수정일"), (Some("name"), "이름")] {
            let options: SearchOptions = serde_json::from_value(json!({"query": query, "fullPath": full, "limit": 500, "sortBy": sort, "descending": true, "noCorrect": true})).unwrap();
            // 세 번 가운데 중간 값을 쓴다.
            let mut runs: Vec<(usize, bool, f64)> = (0..3).map(|_| { let (result, elapsed) = timed(|| store.index.search(&options).unwrap()); (result.total, result.partial, elapsed) }).collect();
            runs.sort_by(|a, b| a.2.total_cmp(&b.2));
            let (total, partial, elapsed) = runs[1];
            slowest = slowest.max(elapsed);
            println!("  검색 {elapsed:>6.1}ms {total:>8}건 {label} {}{query:?}{}", if full { "경로포함 " } else { "" }, if partial { " (시간 초과)" } else { "" });
        }
    }
    let options: SearchOptions = serde_json::from_value(json!({"query": "ㅂㄱㅅ", "fullPath": true, "limit": 30})).unwrap();
    println!("  빠른 검색 {:.1}ms", timed(|| store.index.quick_search(&options, &HashMap::new(), &|| false).unwrap()).1);
    println!("가장 느린 검색 {slowest:.1}ms · 검색 뒤 메모리 {:.0}MB", rss());
}

// 파일 하나를 새로 만들고, 고치고, 지울 때마다 색인에 반영하는 시간을 잰다.
fn update(base: &Path) {
    let engine = Engine::new(base.join("data")).unwrap();
    let files = base.join("files").canonicalize().unwrap();
    let mut times = vec![];
    for n in 0..7 {
        let path = files.join(format!("새 문서 {n}.txt"));
        for step in ["만들기", "고치기", "지우기"] {
            if step == "지우기" { fs::remove_file(&path).unwrap() } else { fs::write(&path, step.repeat(n + 1)).unwrap() }
            let _operation = engine.operations.lock().unwrap();
            times.push(timed(|| engine.refresh(std::slice::from_ref(&path)).unwrap()).1);
        }
    }
    times.sort_by(f64::total_cmp);
    println!("항목 {} · 파일 하나 바뀔 때 중간 {:.1}ms · 최대 {:.1}ms", engine.store.lock().unwrap().index.len(), times[times.len() / 2], times[times.len() - 1]);
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let path = Path::new(arguments.get(1).expect("폴더 경로가 필요합니다."));
    match arguments[0].as_str() {
        "make" => make(path, arguments.get(2).and_then(|count| count.parse().ok()).unwrap_or(300_000)),
        "measure" => measure(path),
        "update" => update(path),
        other => panic!("모르는 명령: {other}"),
    }
}

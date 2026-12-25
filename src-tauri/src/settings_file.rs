//! 다른 PC로 옮기는 설정 파일과 부서 기본 설정 파일. 둘은 같은 형식이라 내보낸 파일을 그대로 부서 기본값으로 쓸 수 있다.
use crate::{file_clipboard::path_text, store::Engine, volumes};
use regex::{Captures, Regex};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf, MAIN_SEPARATOR_STR},
    sync::{mpsc, LazyLock},
    time::{Duration, Instant},
};

const FORMAT: u64 = 1;
const SIZE_LIMIT: usize = 1024 * 1024;
const DEFAULTS_FILE: &str = "every-directory-defaults.json";

static VARIABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"%([A-Za-z_][\w()]*)%").unwrap());

// %USERPROFILE%·%USERNAME% 같은 환경 변수와 ~를 이 PC의 값으로 바꾼다.
fn expand(text: &str) -> String {
    let text = text.trim();
    let text = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => format!("%USERPROFILE%{rest}"),
        _ => text.to_owned(),
    };
    let path = VARIABLE.replace_all(&text, |found: &Captures| match &found[1] {
        "USERPROFILE" => dirs::home_dir().unwrap_or_default().to_string_lossy().into_owned(),
        name => std::env::var(name).unwrap_or_else(|_| found[0].to_owned()),
    });
    // 다른 운영체제에서 적은 내 폴더 아래 경로도 읽도록 구분 기호를 맞춘다.
    if text.starts_with("%USERPROFILE%") { path.replace(['/', '\\'], MAIN_SEPARATOR_STR) } else { path.into_owned() }
}

// 내 폴더 아래의 경로를 계정 이름 없이 적는다. 다른 사람의 PC에서도 맞고 파일에 계정이 남지 않는다.
fn fold(path: &str) -> String {
    let plain = path_text(Path::new(path));
    let mark = if cfg!(windows) { "%USERPROFILE%" } else { "~" };
    match dirs::home_dir().and_then(|home| Some(Path::new(&plain).strip_prefix(home).ok()?.to_string_lossy().into_owned())) {
        Some(rest) if rest.is_empty() => mark.into(),
        Some(rest) => format!("{mark}{MAIN_SEPARATOR_STR}{rest}"),
        None => plain,
    }
}

// 설정 파일에서 경로가 적힌 자리(연결 폴더·즐겨찾기·저장한 검색의 폴더·사용자 동작의 프로그램)를 모두 바꾼다.
fn each_path(file: &mut Value, change: impl Fn(&str) -> String) {
    let fix = |value: &mut Value| {
        if let Some(path) = value.as_str() {
            *value = json!(change(path));
        }
    };
    for key in ["folders", "favorites"] {
        file.get_mut(key).and_then(Value::as_array_mut).into_iter().flatten().for_each(fix);
    }
    for (list, key) in [("/savedSearches", "folder"), ("/preferences/userActions", "program")] {
        for item in file.pointer_mut(list).and_then(Value::as_array_mut).into_iter().flatten() {
            item.get_mut(key).into_iter().for_each(fix);
        }
    }
}

// 설정을 다른 PC에서 읽을 글로 바꾼다.
pub fn text(mut settings: Value) -> Result<String, String> {
    each_path(&mut settings, fold);
    serde_json::to_string_pretty(&settings).map_err(|error| error.to_string())
}

// 설정 파일을 읽고 경로를 이 PC에 맞춘다. 메모장이 앞에 붙이는 표시(BOM)는 뗀다.
pub fn parse(bytes: &[u8]) -> Result<Value, String> {
    if bytes.len() > SIZE_LIMIT {
        return Err("설정 파일이 너무 큽니다.".into());
    }
    let mut file: Value = serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
        .map_err(|error| format!("설정 파일의 형식이 올바르지 않습니다({}번째 줄 {}번째 칸). 이 앱에서 내보낸 .json 파일인지 확인하세요.", error.line(), error.column()))?;
    if file["app"] != "every-directory" {
        return Err("Every Directory 설정 파일이 아닙니다.".into());
    }
    if file["format"].as_u64().is_none_or(|format| format > FORMAT) {
        return Err("더 새로운 버전에서 만든 설정 파일입니다. 프로그램을 먼저 업데이트해 주세요.".into());
    }
    each_path(&mut file, expand);
    Ok(file)
}

// 부서 기본 설정 파일의 위치와 내용. 정한 위치, 실행 파일 옆, 이 PC의 공용 폴더 순서로 찾아 하나만 쓴다.
static DEFAULTS: LazyLock<Option<(PathBuf, Result<Value, String>)>> = LazyLock::new(|| {
    let mut places: Vec<PathBuf> = vec![];
    if let Some(path) = std::env::var_os("EVERY_DIRECTORY_DEFAULTS") {
        places.push(path.into());
    } else {
        places.extend(std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(DEFAULTS_FILE))));
        #[cfg(windows)]
        places.extend(std::env::var_os("PROGRAMDATA").map(|folder| Path::new(&folder).join("Every Directory").join(DEFAULTS_FILE)));
        #[cfg(target_os = "macos")]
        places.push(Path::new("/Library/Application Support/Every Directory").join(DEFAULTS_FILE));
    }
    let path = places.into_iter().find(|path| path.is_file())?;
    let file = std::fs::read(&path).map_err(|error| error.to_string()).and_then(|bytes| parse(&bytes));
    Some((path, file))
});

// 부서 기본 설정 파일이 있으면 그 경로
pub fn defaults_path() -> Option<&'static Path> {
    DEFAULTS.as_ref().map(|(path, _)| path.as_path())
}

// 저장한 설정이 아직 없을 때 쓸 값. 부서 기본 설정이 있으면 그 값을 덮어쓴다.
pub fn initial<T: Serialize + DeserializeOwned>(usual: T, section: &str, valid: fn(&T) -> bool) -> T {
    match &*DEFAULTS {
        Some((_, Ok(settings))) => merge(usual, &settings[section], valid),
        _ => usual,
    }
}

// 파일에 적힌 값만 하나씩 덮어쓴다. 잘못 적은 값이 있어도 나머지는 살린다.
pub(crate) fn merge<T: Serialize + DeserializeOwned>(mut value: T, given: &Value, valid: fn(&T) -> bool) -> T {
    for (key, item) in given.as_object().into_iter().flatten() {
        let mut next = json!(value);
        next[key] = item.clone();
        if let Some(next) = serde_json::from_value(next).ok().filter(valid) {
            value = next;
        }
    }
    value
}

// 가져올 설정 파일의 내용과, 그 안의 폴더를 지금 연결할 수 있는지 알려 준다. 내용이 없으면 부서 기본 설정을 읽고, 그 파일도 없으면 null을 준다.
pub fn read(engine: &Engine, content: Option<&str>) -> Result<Value, String> {
    let mut settings = match (content, &*DEFAULTS) {
        (Some(content), _) => parse(content.as_bytes())?,
        (None, Some((path, file))) => file.clone().map_err(|error| format!("부서 기본 설정({})을 읽지 못했습니다. {error}", path.display()))?,
        (None, None) => return Ok(Value::Null),
    };
    let written: Vec<String> = settings["folders"].as_array().into_iter().flatten().filter_map(|path| Some(path.as_str()?.to_owned())).collect();
    let folders = folders(engine, written.iter().map(|path| (path.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(path).to_owned(), path.into())).collect());
    // 드라이브 문자나 링크로 적은 폴더를 실제 경로로 고쳐, 그 아래의 즐겨찾기와 저장한 검색도 연결한 폴더 안에서 찾게 한다.
    for (written, folder) in written.iter().zip(&folders) {
        let real = Path::new(folder["path"].as_str().unwrap_or(written));
        each_path(&mut settings, |path| match Path::new(path).strip_prefix(written) {
            Ok(rest) if !rest.as_os_str().is_empty() => real.join(rest).to_string_lossy().into_owned(),
            Ok(_) => real.to_string_lossy().into_owned(),
            Err(_) => path.to_owned(),
        });
    }
    Ok(json!({"settings": settings, "folders": folders}))
}

// 연결할 폴더(이름, 경로)마다 실제 경로와 지금 열 수 있는지(found)·이미 연결했는지·항목이 얼마나 많은지 알아본다.
// 끊긴 네트워크 폴더는 응답이 수십 초 걸리므로 모두 5초까지만 기다린다.
pub fn folders(engine: &Engine, candidates: Vec<(String, PathBuf)>) -> Vec<Value> {
    let roots: Vec<PathBuf> = engine.roots().into_iter().map(|root| root.absolute_path.into()).collect();
    let mut found: Vec<Value> = candidates.iter().map(|(label, path)| json!({"label": label, "path": path, "found": false, "connected": false, "estimate": null})).collect();
    let (send, receive) = mpsc::channel();
    for (index, (_, path)) in candidates.into_iter().enumerate() {
        let (send, roots) = (send.clone(), roots.clone());
        std::thread::spawn(move || {
            if !path.is_dir() {
                return;
            }
            let real = volumes::real_path(&path).unwrap_or(path);
            let (text, connected) = (path_text(&real), roots.contains(&real));
            let _ = send.send((index, text.clone(), connected, None));
            // 예상 시간을 알려 주려고 2단계 깊이까지만 빠르게 센다(최대 5만 개).
            let estimate = walkdir::WalkDir::new(&real).max_depth(2).into_iter().take(50_000).count();
            let _ = send.send((index, text, connected, Some(estimate)));
        });
    }
    drop(send);
    let end = Instant::now() + Duration::from_secs(5);
    while let Ok((index, path, connected, estimate)) = receive.recv_timeout(end.saturating_duration_since(Instant::now())) {
        found[index]["path"] = json!(path);
        found[index]["found"] = json!(true);
        found[index]["connected"] = json!(connected);
        found[index]["estimate"] = json!(estimate);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{desktop::DesktopSettings, preferences::Preferences};

    // 내보낸 글에는 계정 이름이 없고, 다시 읽으면 이 PC의 경로로 돌아온다.
    #[test]
    fn paths_travel_without_the_account_name() {
        let home = dirs::home_dir().unwrap();
        let mine = home.join("문서").join("보고").to_string_lossy().into_owned();
        let shared = if cfg!(windows) { r"\\server\부서 공유" } else { "/Volumes/부서 공유" };
        let settings = json!({"app":"every-directory","format":1,"folders":[mine, shared],"favorites":[mine],"savedSearches":[{"name":"보고","folder":mine}, {"name":"전체"}],"preferences":{"userActions":[{"name":"열기","program":mine,"args":["{path}"]}]}});
        let written = text(settings.clone()).unwrap();
        assert!(!written.contains(&*home.to_string_lossy()), "{written}");
        assert!(written.contains("보고") && written.contains("부서 공유"));
        assert_eq!(parse(written.as_bytes()).unwrap(), settings);
    }

    // 사람이 손으로 적은 여러 표기를 읽는다.
    #[test]
    fn hand_written_paths_are_expanded() {
        let home = dirs::home_dir().unwrap();
        let documents = home.join("Documents").to_string_lossy().into_owned();
        for text in ["~/Documents", r"~\Documents", r"%USERPROFILE%\Documents", "%USERPROFILE%/Documents", " ~/Documents "] {
            assert_eq!(expand(text), documents, "{text}");
        }
        assert_eq!(expand("~"), home.to_string_lossy());
        assert_eq!(expand("~보관"), "~보관");
        assert_eq!(expand("/공유/%없는_변수%/100% 완료"), "/공유/%없는_변수%/100% 완료");
        assert_eq!(expand(r"Z:\공유\%CARGO_PKG_NAME%"), format!(r"Z:\공유\{}", std::env::var("CARGO_PKG_NAME").unwrap_or("%CARGO_PKG_NAME%".into())));
    }

    // 우리 파일이 아니거나 더 새 형식이면 이유를 알린다. 메모장의 BOM은 받아들인다.
    #[test]
    fn other_files_are_refused_with_a_reason() {
        assert!(parse("{}".as_bytes()).unwrap_err().contains("설정 파일이 아닙니다"));
        assert!(parse("[1]".as_bytes()).unwrap_err().contains("설정 파일이 아닙니다"));
        assert!(parse("엑셀".as_bytes()).unwrap_err().contains("형식"));
        assert!(parse(br#"{"app":"every-directory","format":2}"#).unwrap_err().contains("새로운 버전"));
        assert!(parse(br#"{"app":"every-directory"}"#).is_err());
        assert!(parse(&vec![b' '; SIZE_LIMIT + 1]).unwrap_err().contains("너무 큽니다"));
        let marked = [&b"\xEF\xBB\xBF"[..], br#"{"app":"every-directory","format":1}"#].concat();
        assert!(parse(&marked).is_ok());
    }

    // 기본 설정은 맞는 값만 하나씩 적용하고, 범위를 벗어나거나 모르는 값은 건너뛴다.
    #[test]
    fn defaults_apply_only_valid_values() {
        let given = json!({"contentSearch":true,"fontScale":9999,"searchDelay":"빠르게","clipboardDays":30,"없는 설정":1});
        let merged = merge(Preferences::default(), &given, |next| next.validate().is_ok());
        assert!(merged.content_search);
        assert_eq!((merged.font_scale, merged.search_delay, merged.clipboard_days), (100, 80, 30));
        let desktop = merge(DesktopSettings::default(), &json!({"startInTray":true,"autoStart":"예"}), |_| true);
        assert!(desktop.start_in_tray && desktop.auto_start);
        assert!(!merge(Preferences::default(), &Value::Null, |_| true).content_search);
    }

    // 폴더 후보의 상태: 연결할 수 있는 폴더, 이미 연결한 폴더, 없는 폴더
    #[test]
    fn folder_candidates_report_their_state() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        for name in ["연결됨", "새 폴더/안쪽"] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        let engine = Engine::new(base.join("data")).unwrap();
        engine.scan(&json!({"absolutePath": base.join("연결됨")})).unwrap();
        let listed = ["연결됨", "새 폴더", "없음"].map(|name| base.join(name));
        let content = json!({"app":"every-directory","format":1,"folders":listed}).to_string();
        let read = read(&engine, Some(&content)).unwrap();
        let state: Vec<_> = read["folders"].as_array().unwrap().iter().map(|item| (item["label"].as_str().unwrap(), item["found"] == true, item["connected"] == true, item["estimate"].as_u64())).collect();
        assert_eq!(state, [("연결됨", true, true, Some(1)), ("새 폴더", true, false, Some(2)), ("없음", false, false, None)]);

        // 링크로 적은 폴더와 그 아래의 경로는 실제 경로로 읽는다.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(base.join("연결됨"), base.join("링크")).unwrap();
            let content = json!({"app":"every-directory","format":1,"folders":[base.join("링크")],"favorites":[base.join("링크/문서.txt"), base.join("링크 아님")]}).to_string();
            let read = super::read(&engine, Some(&content)).unwrap();
            assert_eq!(read["settings"]["folders"], json!([base.join("연결됨")]));
            assert_eq!(read["settings"]["favorites"], json!([base.join("연결됨/문서.txt"), base.join("링크 아님")]));
            assert_eq!((&read["folders"][0]["path"], &read["folders"][0]["connected"]), (&json!(base.join("연결됨")), &json!(true)));
        }
    }
}

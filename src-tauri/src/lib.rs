pub mod analysis;
pub mod desktop;
mod index_file;
mod drag_out;
pub mod file_clipboard;
pub mod file_icons;
pub mod keyboard;
pub mod launcher;
pub mod preferences;
pub mod visibility;
pub mod volumes;
pub mod codec;
pub mod clipboard_history;
mod journal;
pub mod model;
pub mod operations;
pub mod pdf_text;
pub mod ntfs;
pub mod content;
pub mod document;
mod hwp;
mod legacy_office;
mod ole;
pub mod query;
pub mod quick_access;
pub mod quick_actions;
pub mod search;
#[cfg(all(target_os = "macos", feature = "smoke-test"))]
mod smoke;
pub mod store;
pub mod table;
pub mod tags;
pub mod transfer;
pub mod trash;
pub mod undo;
pub mod versions;
#[cfg(windows)]
mod windows_file_menu;
#[cfg(windows)]
mod windows_file_ops;
#[cfg(windows)]
mod windows_menu;
#[cfg(windows)]
pub mod windows_new_menu;

use crate::{
    model::{Location, Operation, SearchOptions},
    store::Engine,
};
use serde_json::{json, Value};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};
use tauri::{
    http::{Request, Response},
    Manager, State,
};

// 화면 요청을 Rust 검색·파일 엔진의 동작으로 연결한다.
pub fn dispatch(engine: &Arc<Engine>, kind: &str, payload: Value) -> Result<Value, String> {
    // 검색과 색인 관리만 색인을 다 읽을 때까지 기다린다. 탐색창과 파일 작업은 연결 폴더 목록만 있으면 된다.
    match kind {
        "search" | "scan" | "remove" => engine.wait_ready()?,
        "status" | "smokeReport" | "licenseNotices" | "openExternalLink" => {}
        _ => engine.wait_roots()?,
    }
    let mut result = match kind {
        "analysis" => analysis::run(
            engine,
            serde_json::from_value(payload).map_err(|e| e.to_string())?,
        ),
        "analysisStatus" => Ok(
            json!({"busy":engine.analysis_busy.load(std::sync::atomic::Ordering::Relaxed),"progress":*engine.analysis_progress.lock().unwrap()}),
        ),
        "cancelAnalysis" => {
            engine
                .analysis_cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(Value::Null)
        }
        #[cfg(feature = "smoke-test")]
        "smokeOpens" => Ok(fs::read(engine.data.join("native-opens.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(json!([]))),
        #[cfg(feature = "smoke-test")]
        "smokeReport" => {
            if payload.is_null() {
                return Ok(fs::read(engine.data.join("smoke-report.json"))
                    .ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or(Value::Null));
            }
            fs::write(
                engine.data.join("smoke-report.json"),
                serde_json::to_vec_pretty(&payload).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "init" => serde_json::to_value(engine.roots()).map_err(|e| e.to_string()),
        // 색인 없이 탐색창에서 여는 홈·드라이브·볼륨 목록
        "places" => serde_json::to_value(volumes::places()).map_err(|e| e.to_string()),
        "licenseNotices" => Ok(json!(include_str!("../../THIRD_PARTY_NOTICES.txt"))),
        "openExternalLink" => {
            operations::open_external_link(payload["url"].as_str().ok_or("링크가 필요합니다.")?)?;
            Ok(Value::Null)
        }
        "status" => Ok(engine.status()),
        "contentStatus" => Ok(content::status(engine)),
        "documentPreview" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            document::preview(engine, &location)
        }
        "checkUpdate" => launcher::check_update(),
        "apps" => Ok(json!(launcher::apps())),
        "launchApp" => {
            let path = payload["path"].as_str().ok_or("앱 경로가 필요합니다.")?;
            launcher::launch(Path::new(path), &engine.data)?;
            Ok(Value::Null)
        }
        // 첫 실행 때 연결을 권할 폴더(문서·데스크톱·다운로드)와 대략의 항목 수
        "suggestedRoots" => {
            let mut candidates: Vec<(String, std::path::PathBuf)> = vec![];
            #[cfg(feature = "smoke-test")]
            if let Some(paths) = std::env::var_os("EVERY_DIRECTORY_SUGGESTED_ROOTS") {
                candidates = std::env::split_paths(&paths).map(|path| (path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path)).collect();
            }
            if candidates.is_empty() {
                for (label, path) in [("문서", dirs::document_dir()), ("데스크톱", dirs::desktop_dir()), ("다운로드", dirs::download_dir())] {
                    if let Some(path) = path {
                        candidates.push((label.into(), path));
                    }
                }
            }
            let connected: Vec<String> = engine.roots().into_iter().map(|root| root.absolute_path).collect();
            Ok(json!(candidates.into_iter().filter(|(_, path)| path.is_dir()).map(|(label, path)| {
                // 예상 시간을 알려 주려고 2단계 깊이까지만 빠르게 센다(최대 5만 개).
                let estimate = walkdir::WalkDir::new(&path).max_depth(2).into_iter().take(50_000).count();
                json!({"label": label, "path": path, "estimate": estimate, "connected": connected.iter().any(|root| std::path::Path::new(root) == path)})
            }).collect::<Vec<_>>()))
        }
        "quickAccess" => quick_access::request(engine, payload),
        "quickSuggestions" => quick_access::suggestions(engine, payload["recent"] == true),
        "quickEntry" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            serde_json::to_value(quick_access::entry(engine, &location)?).map_err(|e| e.to_string())
        }
        // 모아 둔 항목들의 현재 정보. 없어진 항목은 null이다.
        "entries" => {
            let locations: Vec<Location> = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            Ok(json!(locations.iter().take(200).map(|location| quick_access::entry(engine, location).ok()).collect::<Vec<_>>()))
        }
        "versions" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            versions::list(engine, &location)
        }
        "quickPathFormats" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            quick_actions::path_formats(engine, &location)
        }
        "openWithApps" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            Ok(json!(quick_actions::open_with_apps(&engine.resolve(&location)?)))
        }
        "quickPath" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            Ok(json!(file_clipboard::path_text(
                &engine.resolve(&location)?
            )))
        }
        "scan" => serde_json::to_value(engine.scan(&payload)?).map_err(|e| e.to_string()),
        "remove" => {
            engine.remove(payload.as_str().ok_or("폴더 번호가 필요합니다.")?)?;
            Ok(Value::Null)
        }
        "search" => {
            let options: SearchOptions =
                serde_json::from_value(payload).map_err(|e| e.to_string())?;
            // 본문 색인을 켜지 않은 macOS에서는 content: 조건을 Spotlight(mdfind)로 찾는다.
            let terms: Vec<String> = if cfg!(target_os = "macos") && !engine.content.enabled.load(std::sync::atomic::Ordering::SeqCst) && options.query.to_lowercase().contains("content:") {
                query::Query::parse(&options.query, &options.mode, false).map(|q| q.content_terms().into_iter().map(str::to_owned).collect()).unwrap_or_default()
            } else {
                vec![]
            };
            if !terms.is_empty() {
                let roots: Vec<String> = engine.roots().into_iter().filter(|root| !root.browse).map(|root| root.absolute_path).collect();
                let hits: Vec<(String, std::path::PathBuf)> = terms.iter().flat_map(|term| content::spotlight(&roots, term).into_iter().map(move |path| (term.clone(), path))).collect();
                let store=engine.store.lock().unwrap();
                let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
                for (term, path) in hits {
                    if let Some(id) = store.index.id_for_path(&path) {
                        let text = map.entry(id).or_default();
                        text.push(' ');
                        text.push_str(&term);
                    }
                }
                let mut found = store.index.search_with_content(&options, &map)?;
                found.content_source = Some("spotlight");
                let mut result=serde_json::to_value(found).map_err(|e|e.to_string())?;
                result["indexVersion"]=json!(store.version);
                return Ok(result);
            }
            let store=engine.store.lock().unwrap();
            let mut result=serde_json::to_value(store.index.search(&options)?).map_err(|e|e.to_string())?;
            result["indexVersion"]=json!(store.version);
            Ok(result)
        }
        "directoryLocation" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            serde_json::to_value(engine.directory_location(&location)?).map_err(|e| e.to_string())
        }
        "list" => {
            let location: Location = serde_json::from_value(payload).map_err(|e| e.to_string())?;
            serde_json::to_value(engine.list(&location)?).map_err(|e| e.to_string())
        }
        "operation" => operations::operate(
            engine,
            serde_json::from_value::<Operation>(payload).map_err(|e| e.to_string())?,
        ),
        "trash" => serde_json::to_value(trash::list(engine)?).map_err(|e| e.to_string()),
        "saveCopy" => {
            let location: Location =
                serde_json::from_value(payload["location"].clone()).map_err(|e| e.to_string())?;
            let destination = payload["destination"]
                .as_str()
                .ok_or("저장 경로가 필요합니다.")?;
            operations::save_copy(engine, &location, Path::new(destination))?;
            Ok(json!({"count":1}))
        }
        "saveExport" => {
            let destination = Path::new(
                payload["destination"]
                    .as_str()
                    .ok_or("저장 경로가 필요합니다.")?,
            );
            let content = payload["content"]
                .as_str()
                .ok_or("내보낼 내용이 필요합니다.")?;
            if destination
                .extension()
                .is_none_or(|s| !["csv","txt","tsv","html"].iter().any(|extension|s.eq_ignore_ascii_case(extension)))
                || content.len() > 4 * 1024 * 1024
            {
                return Err("CSV·TXT·TSV·HTML 파일로 최대 4MB까지 저장할 수 있습니다.".into());
            }
            let parent=destination.parent().ok_or("저장 폴더가 올바르지 않습니다.")?;
            let mut file=tempfile::NamedTempFile::new_in(parent).map_err(|error|error.to_string())?;
            file.write_all(content.as_bytes())
                .map_err(|e| e.to_string())?;
            file.as_file().sync_all().map_err(|error|error.to_string())?;
            file.persist_noclobber(destination).map_err(|error|format!("저장하지 못했습니다. 다른 파일명을 선택해 주세요: {error}"))?;
            Ok(json!({"count":1}))
        }
        "directories" => {
            let path = payload
                .get("path")
                .and_then(Value::as_str)
                .map(std::path::PathBuf::from)
                .or_else(dirs::home_dir)
                .ok_or("홈 폴더를 찾지 못했습니다.")?;
            let path = path.canonicalize().map_err(|e| e.to_string())?;
            let mut directories = vec![];
            for item in fs::read_dir(&path).map_err(|e| e.to_string())? {
                let item = item.map_err(|e| e.to_string())?;
                if item.file_type().map_err(|e| e.to_string())?.is_dir()
                    && !store::excluded(&item.path(), &engine.data)
                {
                    directories.push(
                        json!({"name":item.file_name().to_string_lossy(),"path":item.path()}),
                    );
                }
            }
            directories.sort_by_key(|v| v["name"].as_str().unwrap_or("").to_lowercase());
            Ok(
                json!({"path":path,"parent":path.parent().unwrap_or(&path),"directories":directories}),
            )
        }
        _ => Err("지원하지 않는 요청입니다.".into()),
    }?;
    file_clipboard::public_paths(&mut result);
    Ok(result)
}

#[tauri::command]
async fn preferences_control(app:tauri::AppHandle,window:tauri::WebviewWindow,next:Option<preferences::Preferences>)->Result<Value,String>{
    let store=app.state::<preferences::PreferenceStore>();
    if let Some(next)=next {
        if window.label()!="main" {return Err("사용자 설정은 메인 창에서 변경해 주세요.".into());}
        let saved=store.save(next)?;
        // 본문 검색을 켜거나 끄면 색인 작업을 시작하거나 색인을 지운다.
        let engine=app.state::<Arc<Engine>>().inner().clone();
        if engine.content.enabled.load(std::sync::atomic::Ordering::SeqCst)!=saved.content_search {content::set_enabled(&engine,saved.content_search);}
        if let Some(history)=app.try_state::<Arc<clipboard_history::ClipboardHistory>>(){history.snapshot(&saved)?;}
        use tauri::Emitter;
        let _=app.emit("ed-preferences",&saved);
        serde_json::to_value(saved).map_err(|e|e.to_string())
    }else{let mut value=serde_json::to_value(store.value.lock().unwrap().clone()).map_err(|e|e.to_string())?;value["preferencesWarning"]=json!(*store.warning.lock().unwrap());Ok(value)}
}

// 네트워크·웹 드라이브 주소나 경로를 운영체제에 연결(로그인)하고 색인할 폴더 경로를 돌려준다.
#[tauri::command]
async fn connect_location(window: tauri::WebviewWindow, target: String) -> Result<String, String> {
    if window.label() != "main" {
        return Err("폴더 연결은 메인 창에서 실행해 주세요.".into());
    }
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = 0;
    tauri::async_runtime::spawn_blocking(move || volumes::connect(&target, owner))
        .await
        .map_err(|e| e.to_string())?
}

// 긴 파일 작업을 화면 스레드 밖에서 실행한다.
#[tauri::command]
async fn shell_new_menu(window:tauri::WebviewWindow,engine:State<'_,Arc<Engine>>,location:Location,point:Option<Value>)->Result<Value,String>{
    #[cfg(windows)]{
        let point=point.map(serde_json::from_value).transpose().map_err(|_|"메뉴 위치가 올바르지 않습니다.")?;
        let result=windows_new_menu::show_for_window(window,engine,location,point).await?;
        serde_json::to_value(result).map_err(|error|error.to_string())
    }
    #[cfg(not(windows))]{let _=(window,engine,location,point);Err("Windows에서 제공하는 새로 만들기 메뉴입니다.".into())}
}

// 고른 항목의 Windows 탐색기 메뉴를 열고, 명령을 실행했으면 true를 돌려준다.
#[tauri::command]
async fn shell_file_menu(window: tauri::WebviewWindow, engine: State<'_, Arc<Engine>>, locations: Vec<Location>, point: Option<Value>) -> Result<bool, String> {
    #[cfg(windows)]
    {
        if window.label() != "main" {
            return Err("Windows 메뉴는 메인 창에서 열어 주세요.".into());
        }
        if locations.len() > 200 {
            return Err("한 번에 200개까지 고를 수 있습니다.".into());
        }
        let point = point.map(serde_json::from_value).transpose().map_err(|_| "메뉴 위치가 올바르지 않습니다.")?;
        let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
        let engine = engine.inner().clone();
        tauri::async_runtime::spawn_blocking(move || {
            engine.wait_roots()?;
            let paths = locations.iter().map(|location| engine.resolve(location)).collect::<Result<_, _>>()?;
            windows_file_menu::show(paths, owner, point)
        })
        .await
        .map_err(|error| error.to_string())?
    }
    #[cfg(not(windows))]
    {
        let _ = (window, engine, locations, point);
        Err("Windows에서 제공하는 메뉴입니다.".into())
    }
}

#[tauri::command]
async fn ed_request(
    window: tauri::WebviewWindow,
    kind: String,
    mut payload: Value,
    engine: State<'_, Arc<Engine>>,
) -> Result<Value, String> {
    let smoke_report = cfg!(feature = "smoke-test") && matches!(kind.as_str(), "smokeReport" | "smokeOpens" | "smokeShot");
    if window.label() == "quick-search"
        && !smoke_report
        && !matches!(
            kind.as_str(),
            "init"
                | "quickAccess"
                | "quickSuggestions"
                | "quickEntry"
                | "quickPath"
                | "quickPathFormats"
                | "openWithApps"
                | "documentPreview"
                | "versions"
                | "apps"
                | "launchApp"
                | "list"
                | "operation"
        )
    {
        return Err("빠른 검색창에서 허용되지 않는 요청입니다.".into());
    }
    if window.label() == "quick-search"
        && kind == "operation"
        && !matches!(payload["action"].as_str(), Some("open" | "reveal" | "copy" | "rename"))
    {
        return Err("빠른 검색창에서 허용되지 않는 파일 작업입니다.".into());
    }
    #[cfg(feature = "smoke-test")]
    if window.label() == "main" && kind == "smokeResize" {
        let width = payload["width"].as_u64().unwrap_or(1440).clamp(900, 2400);
        let height = payload["height"].as_u64().unwrap_or(960).clamp(640, 1800);
        window.set_size(tauri::LogicalSize::new(width as f64, height as f64)).map_err(|error| error.to_string())?;
        return Ok(json!({"width":width,"height":height}));
    }
    // 화면 확인용 그림. EVERY_DIRECTORY_SHOTS 폴더를 지정했을 때만 남긴다.
    #[cfg(feature = "smoke-test")]
    if kind == "smokeShot" {
        #[cfg(target_os = "macos")]
        if let (Ok(folder), Some(name)) = (std::env::var("EVERY_DIRECTORY_SHOTS"), payload["name"].as_str()) {
            smoke::snapshot(window.as_ref(), &std::path::Path::new(&folder).join(format!("{name}.png")));
            return Ok(true.into());
        }
        return Ok(false.into());
    }
    #[cfg(all(windows,feature="smoke-test"))]
    if window.label()=="main"&&kind=="smokeShellNew"{
        match payload["action"].as_str(){
            Some("next")=>{windows_menu::test_choice(payload["verb"].as_str().ok_or("검증 명령이 필요합니다.")?)?;return Ok(Value::Null);}
            Some("status")=>return Ok(json!({"tracked":windows_menu::test_tracked()})),
            Some("items")=>{let location:Location=serde_json::from_value(payload["location"].clone()).map_err(|error|error.to_string())?;let engine=engine.inner().clone();return tauri::async_runtime::spawn_blocking(move||windows_new_menu::test_items(&engine,&location).map(|items|json!(items))).await.map_err(|error|error.to_string())?;}
            Some("close")=>return Ok(json!(windows_file_menu::test_close_window(payload["name"].as_str().unwrap_or("\u{0}")))),
            _=>return Err("지원하지 않는 검증 요청입니다.".into()),
        }
    }
    if kind=="search" {
        let p=window.app_handle().state::<preferences::PreferenceStore>().value.lock().unwrap().clone();
        payload["showHidden"]=json!(p.show_hidden);payload["showTemporary"]=json!(p.show_temporary);payload["showRecycleBin"]=json!(p.show_recycle_bin);
    }
    let changed =
        kind == "quickAccess" && payload["action"].as_str().is_some_and(|a| a != "snapshot");
    let engine = engine.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || dispatch(&engine, &kind, payload))
        .await
        .map_err(|e| e.to_string())??;
    if changed {
        use tauri::Emitter;
        let _ = window.app_handle().emit("ed-quick-changed", &result);
    }
    Ok(result)
}

// 최신 검색만 실행하고 학습한 선택 기록·즐겨찾기·최근 사용 순위를 검색 엔진에 전달한다.
#[tauri::command]
async fn quick_search(
    app:tauri::AppHandle,
    engine: State<'_, Arc<Engine>>,
    mut options: SearchOptions,
) -> Result<Value, String> {
    let p=app.state::<preferences::PreferenceStore>().value.lock().unwrap().clone();
    options.show_hidden=p.show_hidden;options.show_temporary=p.show_temporary;options.show_recycle_bin=p.show_recycle_bin;
    let learn=p.learn_ranking;
    use std::sync::atomic::Ordering;
    let engine = engine.inner().clone();
    let epoch = engine.quick_search_epoch.fetch_add(1, Ordering::SeqCst) + 1;
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_ready()?;
        let access = quick_access::request(&engine, json!({}))
            .unwrap_or_else(|_| json!(quick_access::QuickAccess::default()));
        // 순위 가산점(작을수록 앞): 이 검색어로 골랐던 항목 0~49, 즐겨찾기 50, 최근 연 항목 100부터.
        let mut boosts = std::collections::HashMap::new();
        let location_id = |value: &Value| format!("{}:{}", value["rootId"].as_str().unwrap_or(""), value["path"].as_str().unwrap_or(""));
        for (n, value) in access["opened"].as_array().into_iter().flatten().enumerate() {
            boosts.insert(location_id(value), 100 + n);
        }
        for value in access["favorites"].as_array().into_iter().flatten() {
            boosts.insert(location_id(value), 50);
        }
        if learn {
            if let Ok(saved) = serde_json::from_value::<quick_access::QuickAccess>(access.clone()) {
                for (id, boost) in quick_access::learned(&saved, &options.query) {
                    boosts.insert(id, boost);
                }
            }
        }
        let cancelled = || engine.quick_search_epoch.load(Ordering::SeqCst) != epoch;
        if cancelled() {
            return Err("검색 요청이 취소되었습니다.".into());
        }
        let mut options = options;
        options.limit = Some(options.limit.unwrap_or(30).clamp(1, 50));
        let store = engine.store.lock().unwrap();
        if cancelled() {
            return Err("검색 요청이 취소되었습니다.".into());
        }
        serde_json::to_value(store.index.quick_search(&options, &boosts, &cancelled)?)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

// 현재 창을 클립보드 소유자로 사용해 네이티브 파일 복사를 실행한다.
#[tauri::command]
async fn copy_files(
    window: tauri::WebviewWindow,
    engine: State<'_, Arc<Engine>>,
    locations: Vec<Location>,
    cut: Option<bool>,
) -> Result<(), String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = {
        let _ = window;
        0
    };
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_roots()?;
        file_clipboard::copy(&engine, &locations, owner, cut.unwrap_or(false))
    })
    .await
    .map_err(|e| e.to_string())?
}

// 고른 앱(macOS) 또는 운영체제 ‘연결 프로그램’ 창(Windows)으로 파일을 연다.
#[tauri::command]
async fn open_with(window: tauri::WebviewWindow, engine: State<'_, Arc<Engine>>, location: Location, app: Option<String>) -> Result<(), String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = { let _ = &window; 0 };
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || quick_actions::open_with(&engine, &location, app.as_deref(), owner))
        .await
        .map_err(|e| e.to_string())?
}

// 선택한 항목을 ZIP으로 묶어 파일 클립보드에 올린다. 메일·메신저에 붙여넣어 보낸다.
#[tauri::command]
async fn zip_to_clipboard(window: tauri::WebviewWindow, engine: State<'_, Arc<Engine>>, locations: Vec<Location>) -> Result<String, String> {
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|e| e.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = { let _ = &window; 0 };
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_roots()?;
        let output = quick_actions::zip_for_sending(&engine, &locations)?;
        file_clipboard::write_files(std::slice::from_ref(&output), owner, false)?;
        Ok(output.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    })
    .await
    .map_err(|e| e.to_string())?
}

// 설정에 등록한 사용자 동작을 실행한다. 처음 실행하면 실행할 명령을 돌려주고 확인을 받는다.
#[tauri::command]
async fn user_action(app: tauri::AppHandle, engine: State<'_, Arc<Engine>>, index: usize, location: Location, confirm: bool) -> Result<Value, String> {
    let action = app.state::<preferences::PreferenceStore>().value.lock().unwrap().user_actions.get(index).cloned().ok_or("사용자 동작을 찾지 못했습니다. 설정을 확인해 주세요.")?;
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || quick_actions::run_user_action(&engine, &action, &location, confirm))
        .await
        .map_err(|e| e.to_string())?
}

// 선택한 파일을 운영체제 드래그로 넘긴다. 창 밖의 다른 앱에 놓으면 복사로 받는다.
#[tauri::command]
async fn drag_files(
    window: tauri::WebviewWindow,
    engine: State<'_, Arc<Engine>>,
    locations: Vec<Location>,
) -> Result<(), String> {
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_roots()?;
        let paths = locations
            .iter()
            .map(|location| engine.resolve(location))
            .collect::<Result<Vec<_>, _>>()?;
        drag_out::start(&window, paths)
    })
    .await
    .map_err(|e| e.to_string())?
}

// 운영체제에서 복사한 파일을 연결된 폴더에 붙여넣고 앱 내부 잘라내기도 확인한다.
#[tauri::command]
async fn paste_files(
    window: tauri::WebviewWindow,
    engine: State<'_, Arc<Engine>>,
    destination: Location,
    clipboard: Option<model::FileClipboard>,
    conflict: Option<transfer::Conflict>,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("붙여넣기는 메인 탐색창에서 실행해 주세요.".into());
    }
    let conflict = conflict.unwrap_or_default();
    #[cfg(windows)]
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    #[cfg(not(windows))]
    let owner = 0;
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_roots()?;
        let sequence = file_clipboard::sequence();
        let paths = file_clipboard::read_files(owner)?;
        // 파일이 아니라 글이나 그림을 복사했으면 새 파일로 만든다.
        if paths.is_empty() {
            let (name, content) = clipboard_history::file_content(window.app_handle())?.ok_or("붙여넣을 것이 없습니다. 파일이나 글, 캡처한 그림을 먼저 복사해 주세요.")?;
            return operations::paste_content(&engine, &name, &content, &destination);
        }
        if let Some(clipboard) = clipboard {
            let selected = clipboard.entries.iter().map(|location| engine.resolve(location)).collect::<Result<Vec<_>, _>>();
            let native = paths.iter().map(|path| path.canonicalize().map_err(|error| error.to_string())).collect::<Result<Vec<_>, _>>()?;
            if selected.as_ref().is_ok_and(|selected| selected.len() == native.len() && selected.iter().all(|path| native.contains(path))) {
                let mut result = operations::operate(&engine, Operation {
                    action: if clipboard.cut { "move" } else { "copy" }.into(),
                    entries: clipboard.entries,
                    destination: Some(destination),
                    conflict,
                    ..Default::default()
                })?;
                // 이름이 겹쳐 아직 옮기지 않았으면 잘라내기 상태를 그대로 둔다.
                if clipboard.cut && result.get("conflicts").is_none() { file_clipboard::finish_cut(owner, sequence); }
                result["cut"] = json!(clipboard.cut);
                return Ok(result);
            }
        }
        operations::paste_external(&engine, &paths, &destination, &conflict)
    }).await.map_err(|error| error.to_string())?
}

// 등록된 파일만 범위 요청으로 읽어 미리보기로 전달한다.
#[tauri::command]
async fn import_files(
    window: tauri::WebviewWindow,
    engine: State<'_, Arc<Engine>>,
    paths: Vec<std::path::PathBuf>,
    destination: Location,
    conflict: Option<transfer::Conflict>,
) -> Result<Value, String> {
    if window.label() != "main" {
        return Err("파일 가져오기는 메인 탐색창에서 실행해 주세요.".into());
    }
    // Finder에서 끌어온 경로는 분리형 한글일 수 있어 조합형 이름으로 가져온다.
    #[cfg(target_os = "macos")]
    let paths: Vec<std::path::PathBuf> = paths.iter().map(|path| file_clipboard::nfc_path(&path.to_string_lossy())).collect();
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        engine.wait_roots()?;
        operations::paste_external(&engine, &paths, &destination, &conflict.unwrap_or_default())
    })
    .await
    .map_err(|error| error.to_string())?
}

pub fn file_response(engine: &Engine, request: Request<Vec<u8>>) -> Response<Vec<u8>> {
    let result = (|| -> Result<Response<Vec<u8>>, String> {
        let decoded =
            percent_encoding::percent_decode_str(request.uri().path().trim_start_matches('/'))
                .decode_utf8()
                .map_err(|e| e.to_string())?;
        let (root_id, path) = decoded
            .split_once('/')
            .ok_or("파일 경로가 올바르지 않습니다.")?;
        let filename = engine.resolve(&Location {
            root_id: root_id.into(),
            path: path.into(),
        })?;
        let metadata = fs::metadata(&filename).map_err(|e| e.to_string())?;
        if !metadata.is_file() {
            return Err("파일을 선택해 주세요.".into());
        }
        let size = metadata.len();
        let range = request.headers().get("range").and_then(|v| v.to_str().ok());
        let (start, end, partial) = if let Some(range) = range {
            let Some((start, end)) = range.strip_prefix("bytes=").and_then(|v| v.split_once('-'))
            else {
                return Err("범위 요청이 올바르지 않습니다.".into());
            };
            let start = start
                .parse::<u64>()
                .map_err(|_| "범위 시작이 올바르지 않습니다.")?;
            let end = if end.is_empty() {
                size.saturating_sub(1)
            } else {
                end.parse::<u64>()
                    .map_err(|_| "범위 끝이 올바르지 않습니다.")?
                    .min(size.saturating_sub(1))
            };
            if start >= size || start > end {
                return Ok(Response::builder()
                    .status(416)
                    .header("Content-Range", format!("bytes */{size}"))
                    .header("Access-Control-Allow-Origin", "*")
                    .body(vec![])
                    .unwrap());
            }
            (start, end, true)
        } else {
            (0, size.saturating_sub(1), false)
        };
        let count = if size == 0 { 0 } else { end - start + 1 };
        if count > 256 * 1024 * 1024 {
            return Err("미리보기는 한 번에 256MB까지 읽을 수 있습니다.".into());
        }
        let mut bytes = Vec::with_capacity(count as usize);
        if request.method() != tauri::http::Method::HEAD {
            let mut file = File::open(&filename).map_err(|e| e.to_string())?;
            file.seek(SeekFrom::Start(start))
                .map_err(|e| e.to_string())?;
            file.take(count)
                .read_to_end(&mut bytes)
                .map_err(|e| e.to_string())?;
        }
        let mut response = Response::builder()
            .status(if partial { 206 } else { 200 })
            .header(
                "Content-Type",
                mime_guess::from_path(&filename)
                    .first_or_octet_stream()
                    .as_ref(),
            )
            .header("Content-Length", count)
            .header("Accept-Ranges", "bytes")
            .header("Access-Control-Allow-Origin", "*")
            .header(
                "Access-Control-Expose-Headers",
                "Content-Length, Content-Range, Accept-Ranges",
            )
            .header("X-Content-Type-Options", "nosniff")
            .header(
                "Content-Security-Policy",
                "sandbox; default-src 'none'; style-src 'unsafe-inline'",
            );
        if partial {
            response = response.header("Content-Range", format!("bytes {start}-{end}/{size}"));
        }
        Ok(response.body(bytes).unwrap())
    })();
    result.unwrap_or_else(|error| {
        Response::builder()
            .status(400)
            .header("Content-Type", "application/json")
            .header("Access-Control-Allow-Origin", "*")
            .body(json!({"error":error}).to_string().into_bytes())
            .unwrap()
    })
}

// 기존 인덱스가 있으면 별도 앱 데이터 공간에 한 번만 가져온다.
fn import_legacy(data: &Path) {
    if data.join("index.json").exists() {
        return;
    }
    if let Some(home) = dirs::home_dir() {
        let legacy = home.join(".every-directory/index.json");
        if let Ok(bytes) = fs::read(legacy) {
            if serde_json::from_slice::<store::DiskIndex>(&bytes).is_ok() {
                let _ = fs::create_dir_all(data);
                let _ = fs::write(data.join("index.json"), bytes);
            }
        }
    }
}

// 외부 서버 없이 앱 창과 검증된 Rust 명령만 시작한다.
pub fn run() {
    // 검증용 앱은 시험 폴더를 지정하지 않으면 뜨지 않는다. 비정상 종료 창의 ‘다시 열기’로 실행돼도 실제 사용자 데이터를 열지 않는다.
    #[cfg(feature = "smoke-test")]
    if std::env::var_os("EVERY_DIRECTORY_DATA").is_none() && preferences::portable_directory().is_none() {
        eprintln!("검증용 앱입니다. EVERY_DIRECTORY_DATA에 시험 폴더를 지정해 실행해 주세요.");
        return;
    }
    let context = {
        let mut context=tauri::generate_context!();
        if let Some(data)=preferences::portable_directory(){
            for window in &mut context.config_mut().app.windows {window.data_directory=Some(data.join("webview"));}
        }
        context
    };
    #[cfg(feature = "smoke-test")]
    let context = {
        let mut context = context;
        // 자동 검증에서 숨겨진 WebView의 타이머가 중단되지 않도록 한다.
        for window in &mut context.config_mut().app.windows {
            window.background_throttling =
                Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
            window.data_store_identifier = Some(*uuid::Uuid::new_v4().as_bytes());
            if let Some(data) = std::env::var_os("EVERY_DIRECTORY_DATA") {
                window.data_directory = Some(std::path::PathBuf::from(data).join("webview"));
            }
            // macOS WKWebView는 숨긴 창의 화면 갱신을 멈추므로 검증 창을 보이게 둔다.
            if cfg!(windows) && (std::env::var_os("EVERY_DIRECTORY_WINDOWS_UI").is_some()
                || std::env::var_os("EVERY_DIRECTORY_E2E_SUITE").is_some())
            {
                window.visible = false;
            }
        }
        context
    };
    let builder = tauri::Builder::default();
    #[cfg(not(feature = "smoke-test"))]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        desktop::show(app, "search")
    }));
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let data = std::env::var_os("EVERY_DIRECTORY_DATA")
                .map(std::path::PathBuf::from)
                .or_else(preferences::portable_directory)
                .unwrap_or(app.path().app_data_dir()?);
            let engine = Engine::start(data, std::env::var_os("EVERY_DIRECTORY_DATA").is_none()&&preferences::portable_directory().is_none()).map_err(std::io::Error::other)?;
            #[cfg(feature = "smoke-test")]
            if let Some(root) = std::env::var_os("EVERY_DIRECTORY_SMOKE_ROOT") {
                engine.wait_ready().map_err(std::io::Error::other)?;
                engine
                    .scan(&json!({"absolutePath":root.to_string_lossy()}))
                    .map_err(std::io::Error::other)?;
            }
            let preference_store=preferences::PreferenceStore::load(&engine.data).map_err(std::io::Error::other)?;
            // 본문 검색을 켜 두었으면 저장한 본문 색인을 읽고 변경을 반영한다.
            if preference_store.value.lock().unwrap().content_search {content::set_enabled(&engine,true);}
            app.manage(preference_store);
            app.manage(engine);
            app.manage(Arc::new(codec::Jobs::default()));
            clipboard_history::start(app.handle()).map_err(std::io::Error::other)?;
            desktop::setup(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "quick-search" {
                match event {
                    tauri::WindowEvent::CloseRequested { api, .. } => { api.prevent_close(); let _ = window.hide(); },
                    tauri::WindowEvent::Focused(false) => { if !window.app_handle().state::<desktop::DesktopState>().quick_dialog.load(std::sync::atomic::Ordering::SeqCst){let _ = window.hide();} },
                    _ => {},
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.state::<desktop::DesktopState>().keep_running.load(std::sync::atomic::Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                } else {
                    window.app_handle().exit(0);
                }
            }
        })
        .on_page_load(|webview, payload| {
            #[cfg(all(target_os = "macos", feature = "smoke-test"))]
            if payload.event() == tauri::webview::PageLoadEvent::Started {
                smoke::stay_in_front(webview);
            }
            #[cfg(feature = "smoke-test")]
            {
                let engine = webview.state::<Arc<Engine>>();
                let _ = fs::write(engine.data.join("smoke-page.json"), json!({"event":format!("{:?}",payload.event()),"url":payload.url().as_str()}).to_string());
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && std::env::var_os("EVERY_DIRECTORY_SKIP_SMOKE").is_none() && payload.event() == tauri::webview::PageLoadEvent::Finished
                && (std::env::var_os("EVERY_DIRECTORY_SMOKE_ROOT").is_some() || std::env::var_os("EVERY_DIRECTORY_SMOKE_EMPTY").is_some())
            {
                if std::env::var_os("EVERY_DIRECTORY_SMOKE_EMPTY").is_some() {
                    let _ = webview.eval("window.__edSmokeEmpty=true;");
                }
                let data = webview.state::<Arc<Engine>>().data.clone();
                let _ = webview.eval_with_callback("JSON.stringify({native:!!window.__TAURI_INTERNALS__,body:document.body.innerText})", move |value| { let _ = fs::write(data.join("smoke-dom.json"), value); });
                let _ = webview.eval(include_str!("../../scripts/desktop-smoke.js"));
            }
            #[cfg(feature = "smoke-test")]
            if std::env::var_os("EVERY_DIRECTORY_QUICK_SMOKE").is_some() && payload.event() == tauri::webview::PageLoadEvent::Finished {
                let script = if webview.label() == "main" { include_str!("../../scripts/quick-smoke-main.js") } else { include_str!("../../scripts/quick-smoke-window.js") };
                let _ = webview.eval(script);
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished {
                if let Some(root) = std::env::var_os("EVERY_DIRECTORY_RELIABILITY_ROOT") {
                    let root = serde_json::to_string(&root.to_string_lossy()).unwrap();
                    let _ = webview.eval(format!("window.__edReliabilityRoot={root};").as_str());
                    let _ = webview.eval(include_str!("../../scripts/reliability-smoke.js"));
                }
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("ux") {
                let _ = webview.eval(include_str!("../../scripts/ux-e2e.js"));
            }
            // 업무 기능 검증 묶음: 공용 도우미(e2e-kit.js)를 먼저 넣고 묶음별 스크립트를 실행한다.
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished {
                let script = match std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() {
                    Ok("undo") => Some(include_str!("../../scripts/undo-e2e.js")),
                    Ok("documents") => Some(include_str!("../../scripts/documents-e2e.js")),
                    Ok("find") => Some(include_str!("../../scripts/find-e2e.js")),
                    Ok("work") => Some(include_str!("../../scripts/work-e2e.js")),
                    _ => None,
                };
                if let Some(script) = script {
                    let _ = webview.eval(include_str!("../../scripts/e2e-kit.js"));
                    let _ = webview.eval(script);
                }
            }
            #[cfg(feature = "smoke-test")]
            if webview.label()=="main"&&payload.event()==tauri::webview::PageLoadEvent::Finished&&std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref()==Ok("history"){
                let restart=std::env::var_os("EVERY_DIRECTORY_HISTORY_RESTART").is_some();
                let _=webview.eval(&format!("window.__historyRestart={restart};"));
                let _=webview.eval(include_str!("../../scripts/history-e2e.js"));
            }
            #[cfg(all(windows,feature="smoke-test"))]
            if webview.label()=="main"&&payload.event()==tauri::webview::PageLoadEvent::Finished&&std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref()==Ok("history-monitor"){
                let _=webview.eval(include_str!("../../scripts/history-monitor-e2e.js"));
            }
            #[cfg(feature="smoke-test")]
            if webview.label()=="main"&&payload.event()==tauri::webview::PageLoadEvent::Finished&&std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref()==Ok("portable"){
                let restart=std::env::var_os("EVERY_DIRECTORY_HISTORY_RESTART").is_some();
                let _=webview.eval(&format!("window.__portableRestart={restart};"));
                let _=webview.eval(include_str!("../../scripts/portable-e2e.js"));
            }
            #[cfg(not(feature = "smoke-test"))]
            let _ = (webview, payload);
            #[cfg(all(windows, feature = "smoke-test"))]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("shell-new") {
                let _ = webview.eval(include_str!("../../scripts/shell-new-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("explorer") {
                let _ = webview.eval(include_str!("../../scripts/explorer-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("audit") {
                let _ = webview.eval(include_str!("../../scripts/audit-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("tree") {
                let _ = webview.eval(include_str!("../../scripts/tree-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("columns") {
                let _ = webview.eval(include_str!("../../scripts/columns-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("layout") {
                let _ = webview.eval(include_str!("../../scripts/layout-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("transfer") {
                let _ = webview.eval(include_str!("../../scripts/transfer-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("drag") {
                let _ = webview.eval(include_str!("../../scripts/drag-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("grid") {
                let _ = webview.eval(include_str!("../../scripts/grid-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("clipboard") {
                let _ = webview.eval(include_str!("../../scripts/clipboard-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("actions") {
                let _ = webview.eval(include_str!("../../scripts/actions-e2e.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("desktop") {
                let _ = webview.eval("window.__edE2E=true;");
                let _ = webview.eval(include_str!("../../scripts/desktop-smoke.js"));
            }
            #[cfg(feature = "smoke-test")]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var("EVERY_DIRECTORY_E2E_SUITE").as_deref() == Ok("search") {
                let _ = webview.eval(include_str!("../../scripts/search-e2e.js"));
            }
            #[cfg(all(windows, feature = "smoke-test"))]
            if webview.label() == "main" && payload.event() == tauri::webview::PageLoadEvent::Finished && std::env::var_os("EVERY_DIRECTORY_WINDOWS_UI").is_some() {
                let _ = webview.eval(include_str!("../../scripts/windows-ui-smoke.js"));
            }
        })
        .invoke_handler(tauri::generate_handler![ed_request, connect_location, shell_new_menu, shell_file_menu, quick_search, copy_files, open_with, zip_to_clipboard, user_action, drag_files, paste_files, import_files, desktop::desktop_control, desktop::quick_control, preferences_control, clipboard_history::clipboard_control, codec::codec_job, codec::codec_cancel])
        .register_asynchronous_uri_scheme_protocol("edfile", |context, request, responder| {
            let engine = context.app_handle().state::<Arc<Engine>>().inner().clone();
            std::thread::spawn(move || responder.respond(file_response(&engine, request)));
        })
        .register_asynchronous_uri_scheme_protocol("edicon", |context, request, responder| {
            let app = context.app_handle().clone();
            let engine = app.state::<Arc<Engine>>().inner().clone();
            std::thread::spawn(move || {
                // macOS AppKit 이미지는 주 스레드에서 그리고, 경로 확인·캐시는 작업 스레드에서 처리한다.
                let render = |target: file_icons::IconTarget, path: Option<std::path::PathBuf>, size: u32| {
                    #[cfg(target_os = "macos")]
                    {
                        let (sender, receiver) = std::sync::mpsc::channel();
                        app.run_on_main_thread(move || { let _ = sender.send(file_icons::native_png(&target, path, size)); }).ok()?;
                        receiver.recv().ok().flatten()
                    }
                    #[cfg(not(target_os = "macos"))]
                    file_icons::native_png(&target, path, size)
                };
                responder.respond(file_icons::response(&engine, &request, &render));
            });
        })
        .build(context)
        .map(|app| app.run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { has_visible_windows: false, .. } = event { desktop::show(app, "show"); }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        }))
        .expect("Every Directory를 시작하지 못했습니다.");
}

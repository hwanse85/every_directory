//! Windows가 등록한 파일 형식·서식으로 새 파일을 만드는 메뉴. 목록·마법사·이름 짓기를 셸의 ‘새로 만들기’에 맡긴다.
use crate::{
    model::Location,
    store::Engine,
    windows_menu::{shell_path, Menu, MenuPoint, Opened},
};
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};
use windows::{
    core::{Interface, PCWSTR},
    Win32::{
        Foundation::HWND,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{CLSID_NewMenu, IContextMenu, IShellExtInit, SHParseDisplayName, CMF_NORMAL},
    },
};

// 만든 항목과 명령 실행 여부
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewResult {
    pub invoked: bool,
    pub created: Vec<Location>,
    // 되돌릴 수 있으면 작업 이름과 번호
    pub undo: Option<String>,
    pub undo_id: Option<u64>,
}
// 셸을 쓰는 동안만 COM을 준비한다.
struct Apartment;
impl Apartment {
    unsafe fn new() -> Result<Self, String> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE)
                .ok()
                .map_err(|error| error.to_string())?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

// 폴더 안에 새 파일을 만드는 메뉴를 준비한다.
unsafe fn new_menu(path: &Path, owner: HWND) -> Result<Menu, String> {
    unsafe {
        let context: IContextMenu =
            CoCreateInstance(&CLSID_NewMenu, None, CLSCTX_INPROC_SERVER).map_err(|error| {
                format!("Windows 새로 만들기를 불러오지 못했습니다: {error}")
            })?;
        let mut pidl = std::ptr::null_mut();
        let wide = shell_path(path);
        SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None)
            .map_err(|error| error.to_string())?;
        let initialized = context
            .cast::<IShellExtInit>()
            .and_then(|init| init.Initialize(Some(pidl), None, None));
        CoTaskMemFree(Some(pidl.cast()));
        initialized.map_err(|error| error.to_string())?;
        Menu::open(context, owner, CMF_NORMAL)
    }
}
// 고른 새로 만들기 항목을 폴더에서 실행한다.
unsafe fn create(menu: &Menu, id: u32, path: &Path) -> Result<(), String> {
    unsafe { menu.invoke(id, path, menu.window) }.map_err(|error| format!("Windows 새 파일 생성에 실패했습니다: {error}"))
}

// 폴더 안의 이름들
fn names(path: &Path) -> Result<HashSet<std::ffi::OsString>, String> {
    fs::read_dir(path)
        .map_err(|error| error.to_string())?
        .map(|item| {
            item.map(|item| item.file_name())
                .map_err(|error| error.to_string())
        })
        .collect()
}

// 새로 만들기 메뉴를 띄우고, 새로 생긴 항목을 찾아 실행 취소 기록에 남긴다.
pub fn show(
    engine: Arc<Engine>,
    location: Location,
    owner: isize,
    point: Option<MenuPoint>,
) -> Result<NewResult, String> {
    let _open = Opened::new()?;
    engine.wait_roots()?;
    let path = engine.resolve(&location)?;
    if !path.is_dir() {
        return Err("새 파일을 만들 폴더를 선택해 주세요.".into());
    }
    std::thread::Builder::new()
        .name("windows-shell-new".into())
        .spawn(move || unsafe {
            let _apartment = Apartment::new()?;
            let owner = HWND(owner as *mut _);
            let menu = new_menu(&path, owner)?;
            let id = menu.select(owner, MenuPoint::on_screen(point, owner)?)?;
            if id == 0 {
                return Ok(NewResult::default());
            }
            let mut created: Vec<PathBuf> = vec![];
            let result = crate::operations::perform(&engine, |log| {
                if engine.resolve(&location)? != path {
                    return Err("메뉴를 연 뒤 폴더 위치가 변경되었습니다. 다시 시도해 주세요.".into());
                }
                let before = names(&path)?;
                let command = create(&menu, id, &path);
                created = names(&path)?.difference(&before).map(|name| path.join(name)).collect();
                log.label = crate::undo::label(&created, "만들기");
                for path in &created {
                    let path = path.clone();
                    log.add(if path.is_dir() { crate::undo::Change::Folder(path) } else { crate::undo::Change::Created(path) });
                }
                command.map(|_| serde_json::json!({}))
            });
            *engine.progress.lock().unwrap() = None;
            let done = result?;
            Ok(NewResult {
                undo: done["undo"].as_str().map(str::to_owned),
                undo_id: done["undoId"].as_u64(),
                invoked: true,
                created: created
                    .iter()
                    .filter_map(|path| path.file_name())
                    .map(|name| Location {
                        root_id: location.root_id.clone(),
                        path: if location.path.is_empty() {
                            name.to_string_lossy().into_owned()
                        } else {
                            format!("{}/{}", location.path, name.to_string_lossy())
                        },
                    })
                    .collect(),
            })
        })
        .map_err(|error| error.to_string())?
        .join()
        .map_err(|_| "Windows 새로 만들기 스레드가 종료되었습니다.".to_owned())?
}

// 이 PC에 등록된 새로 만들기 항목(자동 검증용)
#[cfg(feature = "smoke-test")]
pub fn test_items(
    engine: &Engine,
    location: &Location,
) -> Result<Vec<(u32, String, String)>, String> {
    let path = engine.resolve(location)?;
    if !path.is_dir() {
        return Err("폴더가 필요합니다.".into());
    }
    std::thread::spawn(move || unsafe {
        let _apartment = Apartment::new()?;
        Ok(new_menu(&path, HWND::default())?.items())
    })
    .join()
    .map_err(|_| "검증 메뉴 스레드가 종료되었습니다.".to_owned())?
}

// 메인 창의 탐색창에서 새로 만들기 메뉴를 연다.
pub async fn show_for_window(
    window: tauri::WebviewWindow,
    engine: tauri::State<'_, Arc<Engine>>,
    location: Location,
    point: Option<MenuPoint>,
) -> Result<NewResult, String> {
    if window.label() != "main" {
        return Err("새 파일은 메인 창에서 만들어 주세요.".into());
    }
    MenuPoint::check(point)?;
    let owner = window.hwnd().map_err(|error| error.to_string())?.0 as isize;
    let engine = engine.inner().clone();
    tauri::async_runtime::spawn_blocking(move || show(engine, location, owner, point))
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_menu::{test_choice, test_tracked, TURN};
    use windows::Win32::Foundation::POINT;
    #[test]
    fn inspect_system_new_menu() {
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            let _apartment = Apartment::new().unwrap();
            let menu = new_menu(temp.path(), HWND::default()).unwrap();
            let items = menu.items();
            assert!(!items.is_empty());
            for (id, label, verb) in items {
                println!("SHELL_NEW {id}: {label} [{verb}]");
            }
        }
    }
    #[test]
    fn system_new_handler_creates_templates_and_numbered_copies() {
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            let _apartment = Apartment::new().unwrap();
            let menu = new_menu(temp.path(), HWND::default()).unwrap();
            let items = menu.items();
            for verb in [
                "NewFolder",
                ".txt",
                ".bmp",
                ".docx",
                ".xlsx",
                ".pptx",
                ".hwpx",
            ] {
                let Some((id, _, _)) = items.iter().find(|(_, _, item)| item == verb) else {
                    continue;
                };
                let before = names(temp.path()).unwrap();
                create(&menu, *id, temp.path()).unwrap();
                let after = names(temp.path()).unwrap();
                let created: Vec<_> = after.difference(&before).collect();
                assert_eq!(created.len(), 1, "{verb}");
                let path = temp.path().join(created[0]);
                if verb == "NewFolder" {
                    assert!(path.is_dir());
                    continue;
                }
                std::thread::sleep(std::time::Duration::from_millis(400));
                let bytes = fs::read(&path).unwrap();
                println!("NATIVE_TEMPLATE {verb}: {} bytes", bytes.len());
                if verb == ".bmp" && !bytes.is_empty() {
                    assert!(bytes.starts_with(b"BM"));
                }
                if [".docx", ".xlsx", ".pptx", ".hwpx"].contains(&verb) && !bytes.is_empty() {
                    assert!(
                        bytes.starts_with(b"PK"),
                        "{verb} template must be a document package"
                    );
                }
                if verb == ".txt" {
                    fs::write(&path, b"existing content").unwrap();
                    create(&menu, *id, temp.path()).unwrap();
                    assert_eq!(fs::read(path).unwrap(), b"existing content");
                    assert_eq!(names(temp.path()).unwrap().len(), after.len() + 1);
                }
            }
        }
    }
    #[test]
    fn native_popup_opens_and_cancels_without_creating_files() {
        let temp = tempfile::tempdir().unwrap();
        unsafe {
            let _apartment = Apartment::new().unwrap();
            let menu = new_menu(temp.path(), HWND::default()).unwrap();
            let _turn = TURN.lock().unwrap();
            test_choice("__popup_cancel").unwrap();
            let selected = menu
                .select(HWND::default(), POINT { x: 100, y: 100 })
                .unwrap();
            assert_eq!(selected, 0);
            assert!(
                test_tracked(),
                "TrackPopupMenuEx must enter native menu tracking"
            );
            assert!(names(temp.path()).unwrap().is_empty());
        }
    }
}

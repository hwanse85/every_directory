//! Windows 셸 메뉴(IContextMenu)를 앱 창 위에 띄우고 고른 명령을 실행한다. ‘새로 만들기’와 탐색기 파일 메뉴가 함께 쓴다.
use serde::Deserialize;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    core::{w, Interface, PCSTR, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{IContextMenu, IContextMenu2, IContextMenu3, CMINVOKECOMMANDINFOEX, SEE_MASK_UNICODE},
            WindowsAndMessaging::*,
        },
    },
};

const FIRST: u32 = 1;
const LAST: u32 = 0x7fff;

static OPEN: AtomicBool = AtomicBool::new(false);
// 메뉴가 열려 있는 동안 다른 메뉴를 막는다.
pub struct Opened;
impl Opened {
    pub fn new() -> Result<Self, String> {
        if OPEN.swap(true, Ordering::SeqCst) {
            return Err("Windows 메뉴가 이미 열려 있습니다.".into());
        }
        Ok(Self)
    }
}
impl Drop for Opened {
    fn drop(&mut self) {
        OPEN.store(false, Ordering::SeqCst);
    }
}

// 자동 검증에서 사람 대신 고를 항목과, 실제 메뉴가 화면에 떴는지의 기록
#[cfg(any(test, feature = "smoke-test"))]
static NEXT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
#[cfg(any(test, feature = "smoke-test"))]
static TRACKED: AtomicBool = AtomicBool::new(false);
// 고를 항목은 프로그램 전체에 하나뿐이므로, 메뉴를 고르는 시험은 차례로 실행한다.
#[cfg(test)]
pub static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(any(test, feature = "smoke-test"))]
pub fn test_choice(choice: &str) -> Result<(), String> {
    if ![".txt", ".xlsx", "NewFolder", "link", "properties", "__cancel", "__popup_cancel"].contains(&choice) {
        return Err("지원하지 않는 검증 명령입니다.".into());
    }
    *NEXT.lock().unwrap() = Some(choice.to_owned());
    TRACKED.store(false, Ordering::SeqCst);
    Ok(())
}
#[cfg(any(test, feature = "smoke-test"))]
pub fn test_tracked() -> bool {
    TRACKED.load(Ordering::SeqCst)
}

// 화면이 알려 준 메뉴 위치(창 안쪽 좌표)
#[derive(Clone, Copy, Deserialize)]
pub struct MenuPoint {
    pub x: i32,
    pub y: i32,
}
impl MenuPoint {
    // 터무니없는 좌표를 걸러 낸다.
    pub fn check(point: Option<Self>) -> Result<(), String> {
        match point {
            Some(point) if point.x.unsigned_abs() > 100_000 || point.y.unsigned_abs() > 100_000 => Err("메뉴 위치가 올바르지 않습니다.".into()),
            _ => Ok(()),
        }
    }
    // 창 안쪽 좌표를 화면 좌표로 바꾼다. 위치를 주지 않았으면 마우스가 있는 곳을 쓴다.
    pub unsafe fn on_screen(point: Option<Self>, owner: HWND) -> Result<POINT, String> {
        let mut at = POINT::default();
        unsafe {
            if let Some(point) = point {
                at = POINT { x: point.x, y: point.y };
                windows::Win32::Graphics::Gdi::ClientToScreen(owner, &mut at).ok().map_err(|error| error.to_string())?;
            } else {
                GetCursorPos(&mut at).map_err(|error| error.to_string())?;
            }
        }
        Ok(at)
    }
}

// 셸 함수에 넘길 경로(끝에 0을 붙인 UTF-16)
pub fn shell_path(path: &Path) -> Vec<u16> {
    crate::file_clipboard::path_text(path).encode_utf16().chain(Some(0)).collect()
}

// 메뉴 안의 아이콘·하위 메뉴를 그리는 셸 쪽 상대
struct Host {
    context2: Option<IContextMenu2>,
    context3: Option<IContextMenu3>,
}
// 하위 메뉴를 채우고 그리는 메시지를 셸에 넘긴다.
unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Host;
        if !pointer.is_null()
            && [WM_INITMENUPOPUP, WM_DRAWITEM, WM_MEASUREITEM, WM_MENUCHAR].contains(&message)
        {
            let host = &*pointer;
            if let Some(context) = &host.context3 {
                let mut result = LRESULT(0);
                if context
                    .HandleMenuMsg2(message, wparam, lparam, Some(&mut result))
                    .is_ok()
                {
                    return result;
                }
            } else if let Some(context) = &host.context2 {
                if context.HandleMenuMsg(message, wparam, lparam).is_ok() {
                    return LRESULT(if message == WM_DRAWITEM || message == WM_MEASUREITEM {
                        1
                    } else {
                        0
                    });
                }
            }
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

// 셸이 만든 메뉴와, 메뉴 메시지를 받는 숨은 창
pub struct Menu {
    pub window: HWND,
    menu: HMENU,
    popup: HMENU,
    context: IContextMenu,
    host: Box<Host>,
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            let _ = DestroyMenu(self.menu);
            let _ = DestroyWindow(self.window);
        }
    }
}
impl Menu {
    // 셸 메뉴에 항목을 채운다. 항목이 하위 메뉴 하나뿐이면 그 안을 바로 보여 준다.
    pub unsafe fn open(context: IContextMenu, owner: HWND, flags: u32) -> Result<Self, String> {
        unsafe {
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Every Directory Shell Menu"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                Some(owner),
                None,
                None,
                None,
            )
            .map_err(|error| error.to_string())?;
            let menu = match CreatePopupMenu() {
                Ok(menu) => menu,
                Err(error) => {
                    let _ = DestroyWindow(window);
                    return Err(error.to_string());
                }
            };
            let mut host = Box::new(Host {
                context2: context.cast().ok(),
                context3: context.cast().ok(),
            });
            SetWindowLongPtrW(window, GWLP_USERDATA, (&mut *host as *mut Host) as isize);
            SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as isize);
            let mut result = Self {
                window,
                menu,
                popup: menu,
                context,
                host,
            };
            result
                .context
                .QueryContextMenu(menu, 0, FIRST, LAST, flags)
                .ok()
                .map_err(|error| error.to_string())?;
            if GetMenuItemCount(Some(menu)) == 1 {
                let submenu = GetSubMenu(menu, 0);
                if !submenu.is_invalid() {
                    result.popup = submenu;
                    result.fill()?;
                }
            }
            if GetMenuItemCount(Some(result.popup)) <= 0 {
                return Err("Windows가 보여 줄 메뉴 항목이 없습니다.".into());
            }
            Ok(result)
        }
    }
    // 하위 메뉴는 열릴 때 채워지므로, 바로 보여 줄 하위 메뉴를 미리 채운다.
    unsafe fn fill(&self) -> Result<(), String> {
        let popup = WPARAM(self.popup.0 as usize);
        unsafe {
            match (&self.host.context3, &self.host.context2) {
                (Some(context), _) => context.HandleMenuMsg2(WM_INITMENUPOPUP, popup, LPARAM(0), None),
                (_, Some(context)) => context.HandleMenuMsg(WM_INITMENUPOPUP, popup, LPARAM(0)),
                _ => Ok(()),
            }
        }
        .map_err(|error| error.to_string())
    }
    // 메뉴를 띄우고 고른 항목 번호를 돌려준다. 고르지 않았으면 0이다.
    pub unsafe fn select(&self, owner: HWND, at: POINT) -> Result<u32, String> {
        unsafe {
            #[cfg(any(test, feature = "smoke-test"))]
            let choice = NEXT.lock().unwrap().take();
            #[cfg(any(test, feature = "smoke-test"))]
            if let Some(choice) = choice.as_deref() {
                if choice == "__cancel" {
                    return Ok(0);
                }
                if choice != "__popup_cancel" {
                    return self
                        .items()
                        .into_iter()
                        .find(|(_, _, verb)| verb == choice)
                        .map(|item| item.0)
                        .ok_or_else(|| "이 PC의 메뉴에 검증할 항목이 없습니다.".into());
                }
            }
            #[cfg(any(test, feature = "smoke-test"))]
            let timer = if choice.as_deref() == Some("__popup_cancel") {
                let handle = self.window.0 as isize;
                let thread = GetWindowThreadProcessId(self.window, None);
                Some(std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let hwnd = HWND(handle as *mut _);
                    let mut info = GUITHREADINFO {
                        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
                        ..Default::default()
                    };
                    if GetGUIThreadInfo(thread, &mut info).is_ok() {
                        TRACKED.store(info.hwndMenuOwner == hwnd, Ordering::SeqCst);
                    }
                    let _ = PostMessageW(Some(hwnd), WM_CANCELMODE, WPARAM(0), LPARAM(0));
                }))
            } else {
                None
            };
            let _ = SetForegroundWindow(owner);
            let id = TrackPopupMenuEx(
                self.popup,
                (TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                at.x,
                at.y,
                self.window,
                None,
            )
            .0 as u32;
            #[cfg(any(test, feature = "smoke-test"))]
            if let Some(timer) = timer {
                let _ = timer.join();
            }
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
            if id > LAST {
                return Err("Windows 메뉴 명령이 올바르지 않습니다.".into());
            }
            Ok(id)
        }
    }
    // 고른 항목을 실행한다. 속성 창처럼 새로 뜨는 창은 owner에 붙는다.
    pub unsafe fn invoke(&self, id: u32, directory: &Path, owner: HWND) -> windows::core::Result<()> {
        unsafe {
            let directory = shell_path(directory);
            let mut info: CMINVOKECOMMANDINFOEX = std::mem::zeroed();
            info.cbSize = std::mem::size_of_val(&info) as u32;
            info.fMask = SEE_MASK_UNICODE;
            info.hwnd = owner;
            info.lpVerb = PCSTR((id - FIRST) as usize as *const u8);
            info.lpVerbW = PCWSTR((id - FIRST) as usize as *const u16);
            info.lpDirectoryW = PCWSTR(directory.as_ptr());
            info.nShow = SW_SHOWNORMAL.0;
            self.context.InvokeCommand((&info as *const CMINVOKECOMMANDINFOEX).cast())
        }
    }
    // 메뉴 항목의 번호·이름·명령 이름. 자동 검증에서만 쓴다.
    #[cfg(any(test, feature = "smoke-test"))]
    pub unsafe fn items(&self) -> Vec<(u32, String, String)> {
        unsafe {
            let mut items = vec![];
            for position in 0..GetMenuItemCount(Some(self.popup)) {
                let mut label = [0u16; 1024];
                let mut item = MENUITEMINFOW {
                    cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                    fMask: MIIM_ID | MIIM_STRING | MIIM_FTYPE | MIIM_STATE,
                    dwTypeData: windows::core::PWSTR(label.as_mut_ptr()),
                    cch: label.len() as u32,
                    ..Default::default()
                };
                if GetMenuItemInfoW(self.popup, position as u32, true, &mut item).is_err()
                    || item.fType.contains(MFT_SEPARATOR)
                    || item.wID < FIRST
                    || item.wID > LAST
                {
                    continue;
                }
                let text = String::from_utf16_lossy(
                    &label[..label
                        .iter()
                        .position(|&char| char == 0)
                        .unwrap_or(label.len())],
                );
                let mut verb = [0u16; 512];
                let _ = self.context.GetCommandString(
                    (item.wID - FIRST) as usize,
                    windows::Win32::UI::Shell::GCS_VERBW,
                    None,
                    windows::core::PSTR(verb.as_mut_ptr().cast()),
                    verb.len() as u32,
                );
                items.push((
                    item.wID,
                    text,
                    String::from_utf16_lossy(
                        &verb[..verb
                            .iter()
                            .position(|&char| char == 0)
                            .unwrap_or(verb.len())],
                    ),
                ));
            }
            items
        }
    }
}

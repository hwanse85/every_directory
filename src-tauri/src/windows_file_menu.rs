//! 고른 파일의 Windows 탐색기 메뉴를 앱 안에서 연다. 문서 보안·압축·백신 프로그램이 더한 항목도 그대로 쓴다.
use crate::windows_menu::{shell_path, Menu, MenuPoint, Opened};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, LazyLock},
};
use windows::{
    core::{w, HRESULT, PCWSTR},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::{Com::CoTaskMemFree, Ole::OleInitialize},
        UI::{
            Shell::{
                BHID_SFUIObject, Common::ITEMIDLIST, IContextMenu, SHCreateShellItemArrayFromIDLists,
                SHParseDisplayName, CMF_EXTENDEDVERBS, CMF_ITEMMENU, CMF_NORMAL,
            },
            WindowsAndMessaging::*,
        },
    },
};

type Work = Box<dyn FnOnce() + Send>;
const WORK: u32 = WM_APP + 1;

// 메뉴 스레드로 보낸 일을 실행한다.
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe {
        if message == WORK {
            let work: Box<Work> = Box::from_raw(lparam.0 as *mut Work);
            work();
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

// 속성 창이나 압축 진행 창은 명령이 끝난 뒤에도 메뉴를 만든 스레드가 메시지를 처리해 주어야 움직인다.
// 그래서 스레드 하나를 처음 쓸 때 만들어 앱이 끝날 때까지 둔다. 값은 일을 받는 숨은 창이다.
static WORKER: LazyLock<Option<isize>> = LazyLock::new(|| {
    let (send, receive) = mpsc::channel();
    std::thread::Builder::new()
        .name("windows-file-menu".into())
        .spawn(move || unsafe {
            // 복사·잘라내기 항목이 클립보드를 쓰려면 COM이 아니라 OLE를 준비해야 한다.
            let window = OleInitialize(None).and_then(|()| {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
            });
            let Ok(window) = window else {
                let _ = send.send(None);
                return;
            };
            SetWindowLongPtrW(window, GWLP_WNDPROC, procedure as *const () as isize);
            let _ = send.send(Some(window.0 as isize));
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        })
        .ok()?;
    receive.recv().ok().flatten()
});

// 메뉴 스레드에서 일을 실행하고 결과를 기다린다.
fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let worker = (*WORKER).ok_or("Windows 메뉴를 준비하지 못했습니다.")?;
    let (send, receive) = mpsc::channel();
    let work: Box<Work> = Box::new(Box::new(move || {
        let _ = send.send(work());
    }));
    unsafe { PostMessageW(Some(HWND(worker as *mut _)), WORK, WPARAM(0), LPARAM(Box::into_raw(work) as isize)) }
        .map_err(|error| format!("Windows 메뉴를 열지 못했습니다: {error}"))?;
    receive.recv().map_err(|_| "Windows 메뉴 스레드가 종료되었습니다.".to_owned())
}

// 같은 폴더에 있는 항목들의 탐색기 메뉴를 얻는다.
unsafe fn file_menu(paths: &[PathBuf], owner: HWND) -> Result<Menu, String> {
    unsafe {
        let mut items: Vec<*mut ITEMIDLIST> = vec![];
        let mut found = Ok(());
        for path in paths {
            let mut item = std::ptr::null_mut();
            found = SHParseDisplayName(PCWSTR(shell_path(path).as_ptr()), None, &mut item, 0, None);
            if found.is_err() {
                break;
            }
            items.push(item);
        }
        let list: Vec<*const ITEMIDLIST> = items.iter().map(|item| item.cast_const()).collect();
        let context = found
            .and_then(|()| SHCreateShellItemArrayFromIDLists(&list))
            .and_then(|array| array.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject));
        for item in items {
            CoTaskMemFree(Some(item.cast()));
        }
        let context = context.map_err(|error| format!("Windows 메뉴를 불러오지 못했습니다: {error}"))?;
        Menu::open(context, owner, CMF_NORMAL | CMF_ITEMMENU | CMF_EXTENDEDVERBS)
    }
}

// 확인 창에서 취소를 누른 것은 오류가 아니다.
fn cancelled(error: &windows::core::Error) -> bool {
    const ERROR_CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);
    const COPY_CANCELLED: HRESULT = HRESULT(0x8027_0000_u32 as i32);
    [ERROR_CANCELLED, COPY_CANCELLED].contains(&error.code())
}

// 고른 항목의 탐색기 메뉴를 띄우고 고른 명령을 실행한다. 아무것도 고르지 않았으면 false다.
pub fn show(paths: Vec<PathBuf>, owner: isize, point: Option<MenuPoint>) -> Result<bool, String> {
    let first = paths.first().ok_or("항목을 먼저 선택해 주세요.")?;
    // 드라이브 맨 위(C:\)는 부모가 없으므로 그 자리에서 실행한다.
    let folder: PathBuf = first.parent().unwrap_or(first).to_path_buf();
    if paths.iter().any(|path| path.parent().unwrap_or(path) != folder) {
        return Err("Windows 메뉴는 같은 폴더에 있는 항목끼리만 함께 열 수 있습니다.".into());
    }
    MenuPoint::check(point)?;
    let _open = Opened::new()?;
    run(move || unsafe { choose(&paths, &folder, HWND(owner as *mut _), point) })?
}

// 메뉴 스레드에서 메뉴를 띄우고 고른 명령을 실행한다.
unsafe fn choose(paths: &[PathBuf], folder: &Path, owner: HWND, point: Option<MenuPoint>) -> Result<bool, String> {
    unsafe {
        let menu = file_menu(paths, owner)?;
        let id = menu.select(owner, MenuPoint::on_screen(point, owner)?)?;
        if id == 0 {
            return Ok(false);
        }
        match menu.invoke(id, folder, owner) {
            Err(error) if !cancelled(&error) => Err(format!("Windows 메뉴 명령을 실행하지 못했습니다: {error}")),
            _ => Ok(true),
        }
    }
}

// 이름이 제목에 든 이 앱의 창(속성 창)을 찾아 닫고, 찾았는지 돌려준다(자동 검증용).
#[cfg(any(test, feature = "smoke-test"))]
pub fn test_close_window(name: &str) -> bool {
    use windows::{core::BOOL, Win32::System::Threading::GetCurrentProcessId};
    struct Search(String, u32, bool);
    unsafe extern "system" fn visit(hwnd: HWND, search: LPARAM) -> BOOL {
        unsafe {
            let search = &mut *(search.0 as *mut Search);
            let (mut owner, mut title) = (0, [0u16; 512]);
            GetWindowThreadProcessId(hwnd, Some(&mut owner));
            let length = GetWindowTextW(hwnd, &mut title) as usize;
            if owner == search.1 && IsWindowVisible(hwnd).as_bool() && String::from_utf16_lossy(&title[..length]).contains(&search.0) {
                search.2 = true;
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        true.into()
    }
    let mut search = Search(name.to_owned(), unsafe { GetCurrentProcessId() }, false);
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM((&mut search as *mut Search) as isize));
    }
    search.2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows_menu::{test_choice, TURN};
    use std::{fs, time::{Duration, Instant}};

    // 두 파일의 탐색기 메뉴를 불러오면 복사·속성 같은 기본 명령이 들어 있다.
    #[test]
    fn lists_the_explorer_menu_of_files() {
        let temp = tempfile::tempdir().unwrap();
        let files: Vec<PathBuf> = ["보고서 1.txt", "보고서 2.txt"].iter().map(|name| temp.path().join(name)).collect();
        for file in &files {
            fs::write(file, "내용").unwrap();
        }
        let items = run(move || unsafe { file_menu(&files, HWND::default()).map(|menu| menu.items()) }).unwrap().unwrap();
        for (id, label, verb) in &items {
            println!("SHELL_FILE {id}: {label} [{verb}]");
        }
        for verb in ["copy", "cut", "link", "properties"] {
            assert!(items.iter().any(|(_, _, found)| found == verb), "{verb}");
        }
    }

    // 고른 명령이 실제로 실행된다: 바로 가기는 파일이 생기고, 속성은 명령이 끝난 뒤에 창이 뜬다.
    #[test]
    fn runs_the_chosen_command() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("계약 원본.txt");
        fs::write(&file, "내용").unwrap();
        let _turn = TURN.lock().unwrap();
        let desktop = unsafe { GetDesktopWindow() }.0 as isize;
        let choose = |choice: &str| {
            test_choice(choice).unwrap();
            show(vec![file.clone()], desktop, Some(MenuPoint { x: 10, y: 10 })).unwrap()
        };
        assert!(choose("link"));
        assert!(waits(|| fs::read_dir(temp.path()).unwrap().any(|item| item.unwrap().path().extension().is_some_and(|name| name == "lnk"))));
        assert!(choose("properties"));
        assert!(waits(|| test_close_window("계약 원본")));
        assert!(!choose("__cancel"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "내용");
    }

    // 폴더가 다른 항목은 한 메뉴로 열 수 없다.
    #[test]
    fn refuses_items_from_different_folders() {
        let error = show(vec![r"C:\가\1.txt".into(), r"C:\나\2.txt".into()], 0, None).unwrap_err();
        assert!(error.contains("같은 폴더"), "{error}");
        assert!(show(vec![], 0, None).is_err());
    }

    // 셸은 명령을 다른 스레드에서 끝내기도 하므로 조건이 맞을 때까지 기다린다.
    fn waits(check: impl Fn() -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if check() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }
}

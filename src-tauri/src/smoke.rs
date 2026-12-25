// 자동 검증용 빌드(smoke-test)에만 들어가는 macOS 도우미
use objc2::{
    class, ffi, msg_send,
    runtime::{AnyClass, AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_foundation::NSString;
use std::{
    path::Path,
    sync::atomic::{AtomicPtr, Ordering},
};

// 검증하는 메인 창
static MAIN: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());

// 화면이 잠기거나 다른 앱이 앞에 있어도 창이 보이는 것처럼 그리고, 메인 창은 초점도 가진 것처럼 그리게 한다.
// 이 처리가 없으면 WebKit이 화면 갱신(requestAnimationFrame)과 초점 표시를 멈춰 검증 결과가 화면 상태에 따라 달라진다.
pub fn stay_in_front(webview: &tauri::Webview) {
    let main = webview.label() == "main";
    let _ = webview.with_webview(move |platform| {
        // SAFETY: 두 포인터는 주 스레드에서 살아 있는 WKWebView와 그 창이다.
        unsafe {
            let view: &AnyObject = &*platform.inner().cast();
            let window: &AnyObject = &*platform.ns_window().cast();
            let known: bool = msg_send![view, respondsToSelector: sel!(_setWindowOcclusionDetectionEnabled:)];
            if known {
                let _: () = msg_send![view, _setWindowOcclusionDetectionEnabled: false];
            }
            // 보임 상태를 다시 계산하게 한다.
            let _: () = msg_send![view, setHidden: true];
            let _: () = msg_send![view, setHidden: false];
            // 빠른 검색 창은 초점을 잃으면 닫히는 동작을 검증하므로 초점은 그대로 둔다.
            if !main {
                return;
            }
            // 창 클래스에 isKeyWindow를 한 번만 더한다. 이미 있으면 아무 일도 하지 않는다.
            MAIN.store(platform.ns_window().cast(), Ordering::SeqCst);
            let answer: extern "C-unwind" fn(&AnyObject, Sel) -> Bool = key_window;
            ffi::class_addMethod(window.class() as *const AnyClass as *mut AnyClass, sel!(isKeyWindow), std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel) -> Bool, Imp>(answer), c"B@:".as_ptr());
            // 초점 상태를 다시 계산하게 한다.
            let _: bool = msg_send![window, makeFirstResponder: view];
            let center: &AnyObject = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center, postNotificationName: &*NSString::from_str("NSWindowDidBecomeKeyNotification"), object: window];
        }
    });
}

// 메인 창은 늘 키 창이라고 답하고, 다른 창은 원래대로 답한다.
extern "C-unwind" fn key_window(window: &AnyObject, _selector: Sel) -> Bool {
    if std::ptr::eq(window, MAIN.load(Ordering::SeqCst)) {
        return Bool::YES;
    }
    // SAFETY: 이 메서드는 NSWindow의 하위 클래스에만 더한다.
    unsafe { msg_send![super(window, class!(NSWindow)), isKeyWindow] }
}

// 지금 화면을 PNG 파일로 남긴다. 화면이 잠겨 있어도 WebKit이 그린 그대로 확인할 수 있다.
pub fn snapshot(webview: &tauri::Webview, path: &Path) {
    let path = path.to_string_lossy().into_owned();
    let _ = webview.with_webview(move |platform| {
        // SAFETY: 완료 처리는 주 스레드에서 살아 있는 NSImage 포인터(실패하면 null)로 한 번 불린다.
        unsafe {
            let view: &AnyObject = &*platform.inner().cast();
            let done = block2::RcBlock::new(move |image: *mut AnyObject, _error: *mut AnyObject| {
                if image.is_null() {
                    return;
                }
                let tiff: *mut AnyObject = msg_send![image, TIFFRepresentation];
                let bitmap: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
                let options: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
                // 4는 NSBitmapImageFileTypePNG
                let png: *mut AnyObject = msg_send![bitmap, representationUsingType: 4usize, properties: options];
                let _: bool = msg_send![png, writeToFile: &*NSString::from_str(&path), atomically: true];
            });
            let _: () = msg_send![view, takeSnapshotWithConfiguration: std::ptr::null::<AnyObject>(), completionHandler: &*done];
        }
    });
}

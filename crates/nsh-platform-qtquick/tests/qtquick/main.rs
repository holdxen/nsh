//! Native tests run on the process's main thread so Qt can own its event loop.

use std::{ffi::c_void, panic, ptr::NonNull};

use nsh_core::{element::Root, prelude::*};
use nsh_engine::EngineConfig;
use nsh_platform_qtquick::AppView;

const HOST: u32 = 0x101010;
const INITIAL: u32 = 0x175d73;
const PRESSED_ONCE: u32 = 0xc84d2d;
const PRESSED_TWICE: u32 = 0x4f8021;

#[component]
fn Counter() -> impl IntoElement {
    let count = signal(0);
    view()
        .flex_1()
        .bg(move || {
            rgb(match count.get() {
                0 => INITIAL,
                1 => PRESSED_ONCE,
                _ => PRESSED_TWICE,
            })
        })
        .on_press(move |_: &()| count.update(|value| *value += 1))
        .child(text(move || count.get().to_string()))
}

fn config() -> EngineConfig {
    EngineConfig::new(Root::of::<Counter>())
}

unsafe extern "C" {
    fn nsh_qt_test_host(
        context: *mut c_void,
        test: extern "C" fn(*mut c_void, NonNull<c_void>, NonNull<c_void>, NonNull<c_void>) -> bool,
    ) -> bool;
    fn nsh_qt_test_click(window: NonNull<c_void>, x: i32, y: i32);
    fn nsh_qt_test_color(window: NonNull<c_void>, x: i32, y: i32, color: u32) -> bool;
    fn nsh_qt_test_resize(parent: NonNull<c_void>, width: i32, height: i32);
}

fn embedded_apps_share_a_window(
    window: NonNull<c_void>,
    left: NonNull<c_void>,
    right: NonNull<c_void>,
) {
    let mut first = AppView::new().unwrap();
    let mut second = AppView::new().unwrap();
    // SAFETY: The native host lends these two live QQuickItems for this test.
    unsafe {
        first.set_parent_item(Some(left));
        second.set_parent_item(Some(right));
    }
    first.load(config()).unwrap();
    second.load(config()).unwrap();

    let color = |x, expected| {
        // SAFETY: The test runs on the GUI thread while the window stays live.
        assert!(unsafe { nsh_qt_test_color(window, x, 60, expected) });
    };
    let click = |x| {
        // SAFETY: The Qt test event goes to this test's live window.
        unsafe { nsh_qt_test_click(window, x, 60) };
    };
    color(50, INITIAL);
    color(195, INITIAL);
    click(50);
    color(50, PRESSED_ONCE);
    color(195, INITIAL);
    click(195);
    color(195, PRESSED_ONCE);

    // Reload before Qt has delivered input's mount batch. Only the new app
    // should be present when the GUI loop runs again.
    click(50);
    first.load(config()).unwrap();
    color(50, INITIAL);
    color(195, PRESSED_ONCE);
    click(50);
    color(50, PRESSED_ONCE);

    // SAFETY: The right-hand host item remains live for the whole test.
    unsafe { nsh_qt_test_resize(right, 160, 80) };
    color(295, PRESSED_ONCE);
    first.stop();
    color(50, HOST);
    first.load(config()).unwrap();
    color(50, INITIAL);
    drop(first);
    color(50, HOST);
    click(195);
    color(195, PRESSED_TWICE);
}

extern "C" fn test(
    context: *mut c_void,
    window: NonNull<c_void>,
    left: NonNull<c_void>,
    right: NonNull<c_void>,
) -> bool {
    let result = panic::catch_unwind(|| embedded_apps_share_a_window(window, left, right));
    let ok = result.is_ok();
    // SAFETY: `main` lends this result slot for the duration of the Qt call.
    *unsafe { &mut *context.cast::<Option<std::thread::Result<()>>>() } = Some(result);
    ok
}

fn main() {
    assert!(AppView::new().is_err());
    let mut result: Option<std::thread::Result<()>> = None;
    // SAFETY: Qt uses the callback and result slot synchronously on this thread.
    let ok = unsafe { nsh_qt_test_host((&raw mut result).cast(), test) };
    if let Some(Err(payload)) = result {
        panic::resume_unwind(payload);
    }
    assert!(ok, "could not run the QML embedding test");
    println!("Qt Quick embedding test passed");
}

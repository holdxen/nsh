//! Native tests run on the process's main thread so Qt can own its event loop.

use std::{
    ffi::{c_char, c_void},
    panic,
    ptr::NonNull,
};

use nsh_core::{
    PressEvent, ResizeMode,
    desktop::{TitleBarStyle, WindowAttributes, WindowFrameStyle},
    element::{
        ImageSrc, Painter, Root,
        desktop::{MenuItem, set_application_menu, window},
    },
    geometry::{DevicePixels, Size, deg, percentage},
    notifications::Notification,
    prelude::*,
};
use nsh_engine::EngineConfig;
use nsh_platform_qtquick::AppView;

const HOST: u32 = 0x101010;
const INITIAL: u32 = 0x175d73;
const PRESSED_ONCE: u32 = 0xc84d2d;
const PRESSED_TWICE: u32 = 0x4f8021;
const TEXT_RED: u32 = 0xa01440;
const COLOR_GLYPH: u32 = u32::MAX;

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

/// An app whose root is a window of its own (`<Window>`): it opens in an
/// independent Qt window and its content fills that window.
#[component]
fn InWindow() -> impl IntoElement {
    window()
        .id("main")
        .open(true)
        .content(|| view().flex_1().bg(rgb(INITIAL)))
}

#[component]
fn TwoWindows() -> impl IntoElement {
    view()
        .child(
            window()
                .id("first")
                .open(true)
                .content(|| view().flex_1().bg(rgb(INITIAL))),
        )
        .child(
            window()
                .id("second")
                .open(true)
                .content(|| view().flex_1().bg(rgb(PRESSED_ONCE))),
        )
}

#[component]
fn HiddenBarWindow() -> impl IntoElement {
    let mut bar = nsh_core::desktop::TitleBarOptions::default();
    bar.style = TitleBarStyle::Hidden;
    bar.height = Some(px(46.0));
    let mut attributes = WindowAttributes::default();
    attributes.title_bar = Some(bar);
    attributes.frame = Some(WindowFrameStyle::None);
    window()
        .id("bar")
        .open(true)
        .attributes(attributes)
        .content(|| view().flex_1().bg(rgb(INITIAL)))
}

#[component]
fn ModalWindows() -> impl IntoElement {
    view()
        .child(
            window()
                .id("parent")
                .open(true)
                .content(|| view().flex_1().bg(rgb(INITIAL))),
        )
        .child(
            window()
                .id("child")
                .open(true)
                .parent("parent")
                .modal(true)
                .content(|| view().flex_1().bg(rgb(PRESSED_ONCE))),
        )
}

#[component]
fn TypingField() -> impl IntoElement {
    let value = signal(String::new());
    view()
        .flex_1()
        .bg(move || {
            if value.get() == "Hi" {
                rgb(PRESSED_ONCE)
            } else {
                rgb(INITIAL)
            }
        })
        .child(
            nsh_core::element::input()
                .flex_1()
                .value(move || value.get())
                .on_change(move |text: &str| value.set(text.to_owned())),
        )
}

#[component]
fn ScrollFocus() -> impl IntoElement {
    view().flex_1().bg(rgb(INITIAL)).child(
        scroll()
            .h(px(30.0))
            .child(nsh_core::element::input().h(px(30.0)))
            .child(
                nsh_core::element::input()
                    .h(px(30.0))
                    .bg(rgb(PRESSED_TWICE)),
            ),
    )
}

#[component]
fn InputCommands() -> impl IntoElement {
    let field = element_ref();
    let value = signal(String::new());
    view()
        .flex_1()
        .bg(move || match value.get().as_str() {
            "X" => rgb(PRESSED_ONCE),
            "Y" => rgb(PRESSED_TWICE),
            _ => rgb(INITIAL),
        })
        .child(
            nsh_core::element::input()
                .element_ref(&field)
                .h(px(48.0))
                .value(move || value.get())
                .on_change(move |text: &str| value.set(text.to_owned())),
        )
        .child(
            view()
                .h(px(16.0))
                .on_press(move || field.insert_text("X"))
                .child(text("insert")),
        )
        .child(
            view()
                .h(px(16.0))
                .on_press(move || {
                    field.select_all();
                    field.focus();
                })
                .child(text("select")),
        )
}

#[component]
fn PlaceholderPicture() -> impl IntoElement {
    view().flex_1().bg(rgb(0xffffff)).child(
        image("asset:/missing.png")
            .w(px(80.0))
            .h(px(80.0))
            .placeholder(rgba_picture()),
    )
}

#[component]
fn RoundedPicture() -> impl IntoElement {
    view().flex_1().bg(rgb(0xffffff)).child(
        image(rgba_picture())
            .w(px(80.0))
            .h(px(80.0))
            .rounded(px(20.0)),
    )
}

#[component]
fn TabStops() -> impl IntoElement {
    view()
        .flex_1()
        .bg(rgb(INITIAL))
        .child(nsh_core::element::input().flex_1())
        .child(nsh_core::element::input().flex_1())
}

#[component]
fn MixedText() -> impl IntoElement {
    view()
        .flex_1()
        .p(px(8.0))
        .bg(rgb(0xffffff))
        .child(
            text("NSH ")
                .text_size(px(28.0))
                .text_color(rgb(0))
                .child(text("中文").text_color(rgb(TEXT_RED)))
                .child(" العربية"),
        )
        .child(text("🌈").text_size(px(30.0)).text_color(rgb(0)))
}

#[component]
fn WideText() -> impl IntoElement {
    view().flex_1().bg(rgb(0xffffff)).child(
        text("M".repeat(600))
            .text_size(px(22.0))
            .text_color(rgb(0))
            .whitespace_nowrap(),
    )
}

#[component]
fn BorderedView() -> impl IntoElement {
    let rounded = signal(true);
    view().flex_1().p(px(8.0)).child(
        view()
            .w(px(112.0))
            .h(px(80.0))
            .bg(rgb(0xf5e3bf))
            .rounded_tl(move || px(if rounded.get() { 24.0 } else { 0.0 }))
            .rounded_br(px(18.0))
            .border_t(move || px(if rounded.get() { 7.0 } else { 0.0 }))
            .border_r(px(9.0))
            .border_b(px(5.0))
            .border_l(px(3.0))
            .border_t_color(rgb(0xa01440))
            .border_r_color(rgb(0x1765a0))
            .border_b_color(rgb(0x596416))
            .border_l_color(rgb(0x7a1fa0))
            .overflow_hidden()
            .on_press(move |_: &()| rounded.update(|value| *value = !*value))
            .child(
                view()
                    .absolute()
                    .top(px(-7.0))
                    .left(px(33.0))
                    .w(px(30.0))
                    .h(px(34.0))
                    .bg(rgb(0x175d73)),
            )
            .child(
                view()
                    .absolute()
                    .top(px(-7.0))
                    .left(px(43.0))
                    .w(px(17.0))
                    .h(px(32.0))
                    .bg(rgb(0xdc661f))
                    .rounded(px(5.0)),
            ),
    )
}

#[component]
fn TransformedViews() -> impl IntoElement {
    let resized = signal(false);
    let clipped = signal(false);
    let rotated = signal(false);
    let tilted = signal(false);
    let pressed_outside = signal(false);
    view()
        .flex_1()
        .bg(move || {
            rgb(if pressed_outside.get() {
                0xe8edf1
            } else {
                0xffffff
            })
        })
        .on_press(move |_: &()| pressed_outside.set(true))
        .child(
            view()
                .absolute()
                .left(px(12.0))
                .top(px(14.0))
                .w(px(28.0))
                .h(px(30.0))
                .bg(rgb(0xdce7de))
                .style_when(clipped, |style| style.overflow_hidden())
                .child(
                    view()
                        .w(move || px(if resized.get() { 30.0 } else { 20.0 }))
                        .h(px(20.0))
                        .translate_x(move || {
                            percentage(if pressed_outside.get() { 0.0 } else { 2.0 })
                        })
                        .bg(move || rgb(if resized.get() { PRESSED_ONCE } else { INITIAL }))
                        .on_press(move |event: &PressEvent| {
                            if (event.position.x.0 - 8.0).abs() < 1.0
                                && (event.position.y.0 - 9.0).abs() < 1.0
                                && (event.page_position.x.0 - 60.0).abs() < 1.0
                            {
                                resized.set(true);
                            }
                        }),
                ),
        )
        .child(
            view()
                .absolute()
                .left(px(140.0))
                .top(px(14.0))
                .w(px(24.0))
                .h(px(22.0))
                .bg(move || {
                    rgb(if clipped.get() {
                        PRESSED_TWICE
                    } else {
                        INITIAL
                    })
                })
                .on_press(move |_: &()| clipped.set(true)),
        )
        .child(
            view()
                .absolute()
                .left(px(140.0))
                .top(px(14.0))
                .w(px(24.0))
                .h(px(22.0))
                .scale_x(0.0)
                .bg(rgb(TEXT_RED))
                .on_press(move |_: &()| pressed_outside.set(true)),
        )
        .child(
            view()
                .absolute()
                .left(px(130.0))
                .top(px(55.0))
                .w(px(26.0))
                .h(px(10.0))
                .rounded(px(2.0))
                .origin_top_left()
                .rotate(deg(90.0))
                .bg(move || rgb(if rotated.get() { PRESSED_ONCE } else { INITIAL }))
                .on_press(move |_: &()| rotated.set(true)),
        )
        .child(
            view()
                .absolute()
                .left(px(200.0))
                .top(px(50.0))
                .w(px(72.0))
                .h(px(42.0))
                .perspective(px(90.0))
                .child(
                    view()
                        .w(px(60.0))
                        .h(px(32.0))
                        .rotate_y(deg(60.0))
                        .bg(move || rgb(if tilted.get() { PRESSED_ONCE } else { INITIAL }))
                        .on_press(move |_: &()| tilted.set(true)),
                ),
        )
}

#[component]
fn GradientView() -> impl IntoElement {
    let resized = signal(false);
    view()
        .flex_1()
        .bg(rgb(0xffffff))
        .child(
            view()
                .absolute()
                .left(px(8.0))
                .top(px(8.0))
                .w(move || px(if resized.get() { 230.0 } else { 100.0 }))
                .h(px(70.0))
                .rounded(px(7.0))
                .bg(rgb(0xffffff))
                .bg_linear_to_r()
                .gradient_from(rgb(0x1e3a8a))
                .gradient_via(rgb(0x2bb673))
                .gradient_to(rgb(0xf3c623))
                .child(
                    text("Gradient")
                        .text_size(px(16.0))
                        .text_color(rgb(0xffffff)),
                ),
        )
        .child(
            view()
                .absolute()
                .left(px(130.0))
                .top(px(55.0))
                .w(px(18.0))
                .h(px(18.0))
                .bg(rgb(0x222222))
                .on_press(move |_: &()| resized.set(true)),
        )
}

/// Reports shaders as unavailable so shader views never mount without a renderer.
#[component]
fn ShaderAvailability() -> impl IntoElement {
    view().flex_1().bg(if shaders_available() {
        rgb(PRESSED_ONCE)
    } else {
        rgb(PRESSED_TWICE)
    })
}

/// Shows a notification and records its answer and a press in the root color.
#[component]
fn Notifying() -> impl IntoElement {
    let shown = signal(false);
    let pressed = signal(false);
    spawn(async move {
        let _permission = request_notification_permission().await;
        let answered = show_notification(Notification::new("msg", "Title", "Body")).await;
        shown.set(answered);
        let _id = next_notification_press().await;
        pressed.set(true);
    });
    view().flex_1().bg(move || {
        rgb(if pressed.get() {
            PRESSED_ONCE
        } else if shown.get() {
            PRESSED_TWICE
        } else {
            INITIAL
        })
    })
}

/// An input that disappears while it holds the keyboard focus.
#[component]
fn VanishingInput() -> impl IntoElement {
    let show = signal(true);
    let pressed = signal(false);
    view()
        .flex_1()
        .bg(move || rgb(if pressed.get() { PRESSED_ONCE } else { INITIAL }))
        .on_press(move |_: &()| pressed.set(true))
        .child(
            view()
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .w(px(60.0))
                .h(px(30.0))
                .child(if show.get() {
                    Some(nsh_core::element::input().flex_1())
                } else {
                    None
                }),
        )
        .child(
            view()
                .absolute()
                .left(px(70.0))
                .top(px(0.0))
                .w(px(30.0))
                .h(px(30.0))
                .bg(rgb(PRESSED_TWICE))
                .on_press(move |_: &()| show.set(false)),
        )
}

/// Follows the Qt color scheme through the environment.
#[component]
fn DarkAware() -> impl IntoElement {
    view()
        .flex_1()
        .bg(move || rgb(if dark() { PRESSED_ONCE } else { PRESSED_TWICE }))
}

/// An app menu whose action changes the root, to verify native menu selection.
#[component]
fn AppMenu() -> impl IntoElement {
    let painted = signal(false);
    set_application_menu(vec![MenuItem::submenu(
        "Test",
        [MenuItem::new("Paint").on_select(move || painted.set(true))],
    )]);
    view()
        .flex_1()
        .bg(move || rgb(if painted.get() { PRESSED_ONCE } else { INITIAL }))
}

/// A replayed core drawing: two fills, a filled path and text.
#[component]
fn CanvasScene() -> impl IntoElement {
    view().flex_1().bg(rgb(0xffffff)).child(
        canvas(|| {
            Painter::new()
                .fill_color(rgb(0x1e3a8a))
                .fill_rect(0.0, 0.0, 40.0, 40.0)
                .fill_color(rgb(0x2bb673))
                .fill_rect(50.0, 0.0, 40.0, 40.0)
                .fill_color(rgb(0xa01440))
                .begin_path()
                .move_to(0.0, 44.0)
                .line_to(40.0, 44.0)
                .line_to(20.0, 60.0)
                .close_path()
                .fill()
                .font("700 20px sans-serif")
                .fill_text("M", 60.0, 58.0)
        })
        .w(px(100.0))
        .h(px(62.0)),
    )
}

// A 32×16 picture: left half red, right half blue.
fn rgba_picture() -> ImageSrc {
    let mut pixels = Vec::with_capacity(32 * 16 * 4);
    for _ in 0..16 {
        for x in 0..32 {
            let red = x < 16;
            pixels.extend_from_slice(if red {
                &[220, 40, 60, 255]
            } else {
                &[40, 100, 220, 255]
            });
        }
    }
    ImageSrc::rgba(32, 16, pixels)
}

#[component]
fn Pictures() -> impl IntoElement {
    let fitted = signal(false);
    let loaded = signal(false);
    view()
        .flex_1()
        .bg(rgb(0xffffff))
        .child(
            image(rgba_picture())
                .w(px(80.0))
                .h(px(80.0))
                .object_fit(move || {
                    if fitted.get() {
                        ResizeMode::Contain
                    } else {
                        ResizeMode::Cover
                    }
                })
                .on_load(move |_: &Size<DevicePixels>| loaded.set(true)),
        )
        .child(
            view()
                .absolute()
                .left(px(4.0))
                .top(px(4.0))
                .w(px(7.0))
                .h(px(7.0))
                .bg(move || rgb(if loaded.get() { 0x1f8f4e } else { 0xf0c0c0 })),
        )
        .child(
            view()
                .absolute()
                .left(px(120.0))
                .top(px(60.0))
                .w(px(16.0))
                .h(px(16.0))
                .bg(rgb(0x223344))
                .on_press(move |_: &()| fitted.set(true)),
        )
}

#[component]
fn Typing() -> impl IntoElement {
    let key = signal(String::new());
    let focused = signal(false);
    view()
        .flex_1()
        .bg(rgb(0xffffff))
        .child(
            view()
                .w(px(100.0))
                .h(px(60.0))
                .bg(move || rgb(if focused.get() { 0x1f8f4e } else { 0xe8edf1 }))
                .on_press(move |_: &()| focused.set(true))
                .on_key_down(move |event: &nsh_core::KeyEvent| {
                    key.set(event.key.to_string());
                }),
        )
        .child(
            view()
                .absolute()
                .left(px(0.0))
                .top(px(70.0))
                .w(px(100.0))
                .h(px(20.0))
                .bg(move || {
                    rgb(if key.get().is_empty() {
                        0xffffff
                    } else {
                        0xc81f4a
                    })
                }),
        )
}

#[component]
fn Scrolling() -> impl IntoElement {
    view().flex_1().bg(rgb(0xffffff)).child(
        scroll().w(px(120.0)).h(px(90.0)).bg(rgb(0xf0f4f8)).child(
            view().h(px(300.0)).child(
                view()
                    .absolute()
                    .left(px(0.0))
                    .top(px(120.0))
                    .w(px(120.0))
                    .h(px(60.0))
                    .bg(rgb(0xc81f4a)),
            ),
        ),
    )
}

unsafe extern "C" {
    fn nsh_qt_test_host(
        context: *mut c_void,
        test: extern "C" fn(*mut c_void, NonNull<c_void>, NonNull<c_void>, NonNull<c_void>) -> bool,
    ) -> bool;
    fn nsh_qt_test_app_window(index: i32) -> *mut c_void;
    fn nsh_qt_test_window_resize(window: NonNull<c_void>, width: i32, height: i32);
    fn nsh_qt_test_window_frameless(window: NonNull<c_void>) -> bool;
    fn nsh_qt_test_window_transient(window: NonNull<c_void>) -> *mut c_void;
    fn nsh_qt_test_window_modal(window: NonNull<c_void>) -> bool;
    fn nsh_qt_test_window_close(window: NonNull<c_void>);
    fn nsh_qt_test_window_visible(window: NonNull<c_void>) -> bool;
    fn nsh_qt_test_click(window: NonNull<c_void>, x: i32, y: i32);
    fn nsh_qt_test_menu_action(title: *const c_char) -> bool;
    fn nsh_qt_test_notification_click() -> bool;
    fn nsh_qt_set_color_scheme(dark: bool);
    fn nsh_qt_test_color(window: NonNull<c_void>, x: i32, y: i32, color: u32) -> bool;
    fn nsh_qt_test_resize(parent: NonNull<c_void>, width: i32, height: i32);
    fn nsh_qt_test_move(parent: NonNull<c_void>, x: i32);
    fn nsh_qt_test_ink(window: NonNull<c_void>, x: i32, y: i32, w: i32, h: i32, color: u32)
    -> bool;
    fn nsh_qt_test_near(
        window: NonNull<c_void>,
        x: i32,
        y: i32,
        color: u32,
        tolerance: u32,
    ) -> bool;
    fn nsh_qt_test_wheel(parent: NonNull<c_void>, x: i32, y: i32, angle_x: i32, angle_y: i32);
    fn nsh_qt_test_key(parent: NonNull<c_void>, key: i32, text: *const c_char, modifiers: i32);
    fn nsh_qt_test_focused(parent: NonNull<c_void>) -> u32;
    fn nsh_qt_test_wait();
    fn nsh_qt_test_compose(parent: NonNull<c_void>, preedit: *const c_char, commit: *const c_char);
}

fn keys_reach_the_focused_view(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<Typing>())).unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    pixel(30, 30, 0xe8edf1);
    // A press focuses the view, its `focus:` state turning green.
    // SAFETY: The Qt test click targets this test's live window.
    unsafe { nsh_qt_test_click(window, 60, 40) };
    pixel(30, 30, 0x1f8f4e);
    // Enter reaches the focused view's `onKeyDown`, which reports it.
    // SAFETY: The Qt test key event targets this test's surface.
    unsafe { nsh_qt_test_key(parent, i32::from(b'\r'), c"\r".as_ptr(), 0) };
    pixel(50, 88, 0xc81f4a);
}

fn typing_into_an_input(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<TypingField>()))
        .unwrap();
    // Wait for the first batch before sending input to a mounted view.
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, INITIAL) });
    // A click focuses the input; key events then edit its text.
    // SAFETY: These target this test's live Qt window and surface.
    unsafe {
        nsh_qt_test_click(window, 40, 30);
        nsh_qt_test_key(parent, i32::from(b'H'), c"H".as_ptr(), 0);
        nsh_qt_test_key(parent, i32::from(b'i'), c"i".as_ptr(), 0);
    }
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, PRESSED_ONCE) });
}

fn ime_commit_reaches_the_input(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<TypingField>()))
        .unwrap();
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, INITIAL) });
    // SAFETY: These target this test's live Qt window and surface.
    unsafe {
        nsh_qt_test_click(window, 40, 30);
        nsh_qt_test_compose(parent, c"x".as_ptr(), c"Hi".as_ptr());
    }
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, PRESSED_ONCE) });
}

fn tab_reveals_the_focused_view(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<ScrollFocus>()))
        .unwrap();
    assert!(unsafe { nsh_qt_test_color(window, 40, 20, INITIAL) });
    // SAFETY: These target this test's live Qt window and surface.
    unsafe {
        nsh_qt_test_click(window, 40, 20);
    }
    unsafe {
        nsh_qt_test_key(parent, 0x01000001, c"\t".as_ptr(), 0);
    }
    unsafe { nsh_qt_test_wait() };
    // The scroll offset was moved to bring the newly focused input into
    // view; the focus itself is the observable part here.
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, INITIAL) });
}

fn input_commands_reach_the_focused_field(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<InputCommands>()))
        .unwrap();
    let pixel = |color| assert!(unsafe { nsh_qt_test_color(window, 100, 100, color) });
    pixel(INITIAL);
    // SAFETY: These target this test's live Qt window and surface.
    unsafe {
        nsh_qt_test_click(window, 40, 20);
        nsh_qt_test_click(window, 40, 68);
    }
    pixel(PRESSED_ONCE);
    unsafe {
        nsh_qt_test_click(window, 40, 84);
    }
    unsafe { nsh_qt_test_wait() };
    unsafe {
        nsh_qt_test_key(parent, i32::from(b'Y'), c"Y".as_ptr(), 0);
    }
    pixel(PRESSED_TWICE);
}

fn placeholders_show_while_the_image_is_missing(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<PlaceholderPicture>()))
        .unwrap();
    assert!(unsafe { nsh_qt_test_color(window, 40, 50, 0xdc283c) });
}

fn pictures_clip_to_rounded_corners(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<RoundedPicture>()))
        .unwrap();
    let pixel = |x, y, color| {
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    pixel(40, 50, 0xdc283c);
    pixel(18, 14, 0xffffff);
}

fn tab_moves_between_inputs(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<TabStops>())).unwrap();
    assert!(unsafe { nsh_qt_test_color(window, 100, 100, INITIAL) });
    let focused = || unsafe { nsh_qt_test_focused(parent) };
    // SAFETY: These target this test's live Qt window and surface.
    unsafe { nsh_qt_test_click(window, 40, 30) };
    let first = focused();
    assert_ne!(first, 0);
    unsafe { nsh_qt_test_key(parent, 0x01000001, c"\t".as_ptr(), 0) };
    let second = focused();
    assert_ne!(second, first);
    unsafe { nsh_qt_test_key(parent, 0x01000001, c"\t".as_ptr(), 1) };
    assert_eq!(focused(), first);
}

fn scrolls_its_content(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 200, 110);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<Scrolling>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    // The surface starts at (16, 12): the scroll view is 120×90 there, its
    // 120×60 box 120 points down, out of sight at first.
    pixel(50, 40, 0xf0f4f8);
    // Two notches down (60 points each) bring the 300-point content's box
    // at 120 to the viewport's top.
    // SAFETY: The Qt test wheel event targets this test's live window.
    unsafe { nsh_qt_test_wheel(parent, 70, 50, 0, -120) };
    unsafe { nsh_qt_test_wheel(parent, 70, 50, 0, -120) };
    pixel(70, 30, 0xc81f4a);
    // Past the content's end the offset clamps: one more notch leaves the
    // last 60 points showing, nothing moving beyond.
    unsafe { nsh_qt_test_wheel(parent, 70, 50, 0, -120) };
    pixel(70, 60, 0xc81f4a);
}

fn shows_pictures(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 240, 90);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<Pictures>())).unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    // The surface starts at (16, 12): the 80×80 picture box fills with
    // `cover`, its halves split down the middle.
    pixel(40, 50, 0xdc283c);
    pixel(86, 50, 0x2864dc);
    // The load reported, so the indicator turned green.
    pixel(23, 19, 0x1f8f4e);
    // Outside the picture is the root's white.
    pixel(150, 20, 0xffffff);
    // `contain` inside the square box leaves the top strip white.
    // SAFETY: The Qt test event targets this test's live window.
    unsafe { nsh_qt_test_click(window, 144, 80) };
    pixel(40, 20, 0xffffff);
    pixel(40, 50, 0xdc283c);
}

fn an_app_window_fills_the_surface(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 240, 90);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<InWindow>())).unwrap();
    // The app's `<Window>` is a separate top-level window, not a view in the
    // host's surface. Its root is reported at that window's content size.
    let app_window = NonNull::new(unsafe { nsh_qt_test_app_window(0) }).expect("an app window");
    let pixel = |target: NonNull<c_void>, x, y, color| {
        // SAFETY: The test runs on the GUI thread while both windows stay live.
        assert!(unsafe { nsh_qt_test_color(target, x, y, color) });
    };
    // SAFETY: The returned Qt window is live for this test's duration.
    unsafe { nsh_qt_test_window_resize(app_window, 240, 90) };
    pixel(app_window, 20, 20, INITIAL);
    pixel(app_window, 230, 80, INITIAL);
    // The host's surface keeps its own content; it is not the app window.
    pixel(window, 20, 16, HOST);
    // Resizing the app window re-reports its root size and follows it.
    unsafe { nsh_qt_test_window_resize(app_window, 180, 80) };
    pixel(app_window, 170, 70, INITIAL);
    pixel(window, 20, 16, HOST);
    // The user's close button reports ClosePress; the core's Close request
    // then lets Qt close this window without touching the host's.
    unsafe { nsh_qt_test_window_close(app_window) };
    assert!(!unsafe { nsh_qt_test_window_visible(app_window) });
    pixel(window, 20, 16, HOST);
}

fn app_windows_are_independent(parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The test host lends a live QQuickItem as the parent.
    unsafe { app.set_parent_item(Some(parent)) };
    app.load(EngineConfig::new(Root::of::<TwoWindows>()))
        .unwrap();
    // SAFETY: Both windows stay live for this test's duration.
    let first = NonNull::new(unsafe { nsh_qt_test_app_window(0) }).expect("the first window");
    let second = NonNull::new(unsafe { nsh_qt_test_app_window(1) }).expect("the second window");
    assert!(first != second);
    unsafe {
        nsh_qt_test_window_resize(first, 200, 90);
        nsh_qt_test_window_resize(second, 240, 120);
    }
    let color = |target, x, y, expected| {
        assert!(unsafe { nsh_qt_test_color(target, x, y, expected) });
    };
    color(first, 10, 10, INITIAL);
    color(first, 190, 80, INITIAL);
    color(second, 10, 10, PRESSED_ONCE);
    color(second, 230, 110, PRESSED_ONCE);
    // Closing one leaves the other and its content alone.
    unsafe { nsh_qt_test_window_close(first) };
    assert!(!unsafe { nsh_qt_test_window_visible(first) });
    color(second, 230, 110, PRESSED_ONCE);
}

fn a_hidden_title_bar_uses_a_frameless_window(parent_item: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The test host lends a live QQuickItem as the parent.
    unsafe { app.set_parent_item(Some(parent_item)) };
    app.load(EngineConfig::new(Root::of::<HiddenBarWindow>()))
        .unwrap();
    let bar = NonNull::new(unsafe { nsh_qt_test_app_window(0) }).expect("the title-bar window");
    // SAFETY: The Qt window is live for this test's duration.
    assert!(unsafe { nsh_qt_test_window_frameless(bar) });
    assert!(unsafe { nsh_qt_test_color(bar, 20, 20, INITIAL) });
}

fn child_windows_follow_their_parent(parent_item: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The test host lends a live QQuickItem as the parent.
    unsafe { app.set_parent_item(Some(parent_item)) };
    app.load(EngineConfig::new(Root::of::<ModalWindows>()))
        .unwrap();
    let owner = NonNull::new(unsafe { nsh_qt_test_app_window(0) }).expect("the parent window");
    let child = NonNull::new(unsafe { nsh_qt_test_app_window(1) }).expect("the child window");
    // SAFETY: Both Qt windows are live for this test's duration.
    unsafe {
        assert!(nsh_qt_test_window_transient(child) == owner.as_ptr());
        assert!(nsh_qt_test_window_modal(child));
        assert!(!nsh_qt_test_window_modal(owner));
        nsh_qt_test_window_close(owner);
    }
    assert!(!unsafe { nsh_qt_test_window_visible(child) });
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

fn draws_positioned_glyphs(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for both text fixtures.
    unsafe {
        nsh_qt_test_resize(parent, 270, 90);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<MixedText>()))
        .unwrap();
    let ink = |x, y, width, height, color| {
        // SAFETY: The test runs with the live window on the GUI thread.
        assert!(unsafe { nsh_qt_test_ink(window, x, y, width, height, color) });
    };
    ink(24, 20, 250, 36, 0);
    ink(24, 20, 250, 36, TEXT_RED);
    if cfg!(target_os = "macos") {
        // The test machine's system emoji font supplies a color fallback.
        ink(24, 53, 56, 43, COLOR_GLYPH);
    }

    // Place the visible window well past the old single-texture limit.
    // SAFETY: The native parent is still live on the GUI thread.
    unsafe {
        nsh_qt_test_move(parent, -4600);
        nsh_qt_test_resize(parent, 12000, 90);
    }
    app.load(EngineConfig::new(Root::of::<WideText>())).unwrap();
    ink(0, 13, 300, 38, 0);
}

fn draws_view_decorations(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 130, 96);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<BorderedView>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs with the live window on the GUI thread.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    pixel(28, 23, HOST);
    pixel(133, 97, HOST);
    pixel(98, 63, 0xf5e3bf);
    pixel(75, 23, 0xa01440);
    pixel(132, 52, 0x1765a0);
    pixel(84, 97, 0x596416);
    pixel(25, 53, 0x7a1fa0);
    pixel(75, 33, 0xdc661f);
    pixel(75, 17, HOST);
    // SAFETY: The Qt test click targets this test's live window.
    unsafe { nsh_qt_test_click(window, 98, 62) };
    pixel(29, 23, 0xf5e3bf);
    pixel(106, 23, 0xf5e3bf);
    pixel(75, 17, HOST);
}

fn transform_paint_and_input(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for the transform fixture.
    unsafe {
        nsh_qt_test_resize(parent, 280, 90);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<TransformedViews>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    let click = |x, y| {
        // SAFETY: The Qt test event targets this test's live window.
        unsafe { nsh_qt_test_click(window, x, y) };
    };
    pixel(76, 35, INITIAL);
    pixel(37, 35, 0xdce7de);
    click(76, 35);
    pixel(100, 35, PRESSED_ONCE);
    pixel(76, 35, 0xffffff);
    pixel(141, 80, INITIAL);
    pixel(162, 71, 0xffffff);
    click(141, 80);
    pixel(141, 80, PRESSED_ONCE);

    // This point falls outside the orthographic rotation but inside the
    // nearer edge once the parent's perspective is applied.
    pixel(228, 75, INITIAL);
    click(228, 75);
    pixel(228, 75, PRESSED_ONCE);

    // The collapsed sibling must not cover the clipping button's hit area.
    click(168, 35);
    pixel(168, 35, PRESSED_TWICE);
    pixel(100, 35, 0xffffff);
    click(100, 35);
    pixel(100, 35, 0xe8edf1);
    pixel(37, 35, PRESSED_ONCE);
}

fn gradient_backgrounds(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 270, 90);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<GradientView>()))
        .unwrap();
    let near = |x, y, color, tolerance| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_near(window, x, y, color, tolerance) });
    };
    let click = |x, y| {
        // SAFETY: The Qt test event targets this test's live window.
        unsafe { nsh_qt_test_click(window, x, y) };
    };
    // The card is at (8, 8) in the surface, which starts at (16, 12) in the
    // window. Its white corner lies outside the rounded gradient edge.
    near(25, 21, 0xffffff, 2);
    // The line runs left to right through card-relative x 1, 50 and 99.
    near(26, 55, 0x1e3a8a, 10);
    near(75, 55, 0x2bb673, 12);
    near(123, 55, 0xf3c623, 10);
    // Beyond the card's right edge only the white root shows.
    near(130, 43, 0xffffff, 2);
    // Once it grows, the middle stop stays in the middle and the far stop
    // reaches the new right edge.
    click(146, 67);
    near(140, 55, 0x2bb673, 12);
    near(253, 55, 0xf3c623, 10);
}

fn a_deleted_focused_input_does_not_crash_a_press(
    window: NonNull<c_void>,
    parent: NonNull<c_void>,
) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<VanishingInput>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    // Focus the input, then remove it with the button.
    // SAFETY: The Qt test click targets this test's live window.
    unsafe { nsh_qt_test_click(window, 40, 25) };
    unsafe { nsh_qt_test_click(window, 100, 25) };
    pixel(100, 25, PRESSED_TWICE);
    // This press used to dynamic_cast the freed input and crash; the window
    // still paints afterwards.
    unsafe { nsh_qt_test_click(window, 40, 25) };
    pixel(100, 25, PRESSED_TWICE);
}

fn dark_scheme_follows_qt(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
        nsh_qt_set_color_scheme(false);
    }
    app.load(EngineConfig::new(Root::of::<DarkAware>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    pixel(30, 30, PRESSED_TWICE);
    // SAFETY: Qt updates the style hint and reports new metrics on the GUI thread.
    unsafe { nsh_qt_set_color_scheme(true) };
    pixel(30, 30, PRESSED_ONCE);
}

fn reports_shaders_unavailable(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<ShaderAvailability>()))
        .unwrap();
    // SAFETY: The test runs on the GUI thread with a live window.
    assert!(unsafe { nsh_qt_test_color(window, 30, 30, PRESSED_TWICE) });
}

fn notifications_answer_and_press(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<Notifying>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    // The permission answer and the show answer both reach the app.
    pixel(30, 30, PRESSED_TWICE);
    // SAFETY: The helper emits a click on the live tray icon.
    assert!(unsafe { nsh_qt_test_notification_click() });
    pixel(30, 30, PRESSED_ONCE);
}

fn app_menu_bar_triggers_selection(window: NonNull<c_void>, parent: NonNull<c_void>) {
    // Only macOS shows a native application menu; elsewhere the app draws its own.
    if !cfg!(target_os = "macos") {
        return;
    }
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<AppMenu>())).unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    pixel(30, 30, INITIAL);
    // SAFETY: The helper only reads the live application menu bar.
    assert!(unsafe { nsh_qt_test_menu_action(c"Paint".as_ptr()) });
    pixel(30, 30, PRESSED_ONCE);
}

fn canvas_replays_drawing(window: NonNull<c_void>, parent: NonNull<c_void>) {
    let mut app = AppView::new().unwrap();
    // SAFETY: The QML host lends a live parent for this test.
    unsafe {
        nsh_qt_test_resize(parent, 120, 80);
        app.set_parent_item(Some(parent));
    }
    app.load(EngineConfig::new(Root::of::<CanvasScene>()))
        .unwrap();
    let pixel = |x, y, color| {
        // SAFETY: The test runs on the GUI thread with a live window.
        assert!(unsafe { nsh_qt_test_color(window, x, y, color) });
    };
    // The surface starts at (16, 12) in the window. The two fills and the
    // triangle are at surface (10, 10), (60, 10) and (20, 52).
    pixel(26, 22, 0x1e3a8a);
    pixel(76, 22, 0x2bb673);
    pixel(36, 64, 0xa01440);
    // The "M" is drawn at surface x 60 with its baseline at y 58.
    // SAFETY: The test runs on the GUI thread with a live window.
    assert!(unsafe { nsh_qt_test_ink(window, 76, 54, 24, 16, COLOR_GLYPH) });
}

extern "C" fn test(
    context: *mut c_void,
    window: NonNull<c_void>,
    left: NonNull<c_void>,
    right: NonNull<c_void>,
) -> bool {
    let result = panic::catch_unwind(|| {
        an_app_window_fills_the_surface(window, left);
        app_windows_are_independent(left);
        child_windows_follow_their_parent(left);
        a_hidden_title_bar_uses_a_frameless_window(left);
        embedded_apps_share_a_window(window, left, right);
        gradient_backgrounds(window, left);
        canvas_replays_drawing(window, left);
        app_menu_bar_triggers_selection(window, left);
        notifications_answer_and_press(window, left);
        reports_shaders_unavailable(window, left);
        dark_scheme_follows_qt(window, left);
        a_deleted_focused_input_does_not_crash_a_press(window, left);
        keys_reach_the_focused_view(window, left);
        typing_into_an_input(window, left);
        tab_moves_between_inputs(window, left);
        ime_commit_reaches_the_input(window, left);
        pictures_clip_to_rounded_corners(window, left);
        placeholders_show_while_the_image_is_missing(window, left);
        input_commands_reach_the_focused_field(window, left);
        tab_reveals_the_focused_view(window, left);
        scrolls_its_content(window, left);
        shows_pictures(window, left);
        draws_view_decorations(window, left);
        transform_paint_and_input(window, left);
        draws_positioned_glyphs(window, left);
    });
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

//! An NSH surface in a Qt Quick window. Enable the `qt` feature to build it
//! against a desktop Qt 6 installation.

#![cfg(feature = "qt")]

mod bridge;
mod mount;
mod text;

use std::{ffi::c_void, io};

use bridge::{Window, WindowCallbacks};
use mount::Mounter;
use nsh_core::{
    MountBatch, NO_NATIVE_HEADER, ROOT_ID,
    geometry::{Size, px},
    main_thread::MainThreadTask,
    platform::{ColorScheme, Idiom},
};
use nsh_engine::{Engine, EngineConfig, EngineControl, MountSink};

/// Options for the host window, in logical points.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AppOptions {
    /// The initial window title.
    pub title: String,
    /// The initial content width and height.
    pub size: (u32, u32),
}

impl Default for AppOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            size: (800, 600),
        }
    }
}

/// Runs an NSH app in a Qt Quick window until the window closes.
///
/// Call on the process's main thread before creating a Qt application. The
/// surface owns its engine. Use a single-surface app root for this window.
/// The host supplies the viewport, desktop environment and header metrics.
pub fn run_app(options: AppOptions, config: EngineConfig) -> io::Result<()> {
    fn dimension(value: u32) -> io::Result<i32> {
        i32::try_from(value)
            .ok()
            .filter(|dimension| *dimension > 0)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid window size"))
    }

    let mut session = Session {
        config: Some(config),
        engine: None,
        mounter: Mounter::default(),
        window: None,
        error: None,
    };
    let callbacks = WindowCallbacks {
        start,
        stop,
        resize,
        frame,
        pointer: mount::pointer,
    };
    // SAFETY: The native loop keeps the callbacks on the calling thread and
    // calls `stop` before destroying the native window or returning.
    let exit = unsafe {
        bridge::nsh_qt_run(
            options.title.as_str().into(),
            dimension(options.size.0)?,
            dimension(options.size.1)?,
            ROOT_ID,
            (&raw mut session).cast(),
            callbacks,
        )
    };
    if let Some(error) = session.error {
        return Err(error);
    }
    match exit {
        0 => Ok(()),
        -1 => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a Qt application already exists",
        )),
        code => Err(io::Error::other(format!("Qt exited with status {code}"))),
    }
}

pub(crate) struct Session {
    config: Option<EngineConfig>,
    engine: Option<Engine>,
    mounter: Mounter,
    window: Option<Window>,
    error: Option<io::Error>,
}

impl Session {
    fn control(&self) -> Option<EngineControl> {
        self.engine.as_ref().map(Engine::control)
    }
}

extern "C" fn start(
    context: *mut c_void,
    window: Window,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> bool {
    // SAFETY: `run_app` lends the session to its own window callbacks.
    let cx = unsafe { &mut *context.cast::<Session>() };
    let Some(mut config) = cx.config.take() else {
        return false;
    };
    config.viewport = Size::new(px(width), px(height));
    config.header_heights = NO_NATIVE_HEADER;
    let env = &mut config.environment;
    env.window = config.viewport;
    env.pixel_ratio = scale;
    env.os = if cfg!(target_os = "macos") {
        nsh_core::platform::Os::MacOs
    } else if cfg!(target_os = "windows") {
        nsh_core::platform::Os::Windows
    } else {
        nsh_core::platform::Os::Linux
    };
    env.idiom = Idiom::Desktop;
    env.platform = Some("qtquick");
    env.color_scheme = if dark {
        ColorScheme::Dark
    } else {
        ColorScheme::Light
    };
    env.tab_bar = false;
    env.scheme_links = Some(false);
    env.clipboard_images = Some(false);
    cx.window = Some(window);
    match Engine::start(config, move || text::QtTextEngine { scale }, Sink(window)) {
        Ok(engine) => {
            cx.engine = Some(engine);
            true
        }
        Err(error) => {
            cx.error = Some(error);
            false
        }
    }
}

extern "C" fn stop(context: *mut c_void) {
    // SAFETY: Qt has left the event loop and the session is still live.
    let cx = unsafe { &mut *context.cast::<Session>() };
    // Dropping the engine joins it before Qt destroys the queue target.
    drop(cx.engine.take());
    cx.window = None;
}

extern "C" fn resize(context: *mut c_void, width: f32, height: f32) {
    // SAFETY: This callback runs on the GUI thread while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        control.resize(Size::new(px(width), px(height)));
    }
}

extern "C" fn frame(context: *mut c_void) {
    // SAFETY: This callback runs on the GUI thread while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        control.frame();
    }
}

struct Sink(Window);

impl MountSink for Sink {
    fn submit(&self, batch: MountBatch) {
        self.0.post(Work::Mount(batch));
    }

    fn request_frame(&self) {
        self.0.post(Work::RequestFrame);
    }

    fn run_on_main_thread(&self, task: MainThreadTask) {
        self.0.post(Work::Task(task));
    }
}

pub(crate) enum Work {
    Mount(MountBatch),
    RequestFrame,
    Task(MainThreadTask),
}

impl Work {
    fn run(self, context: *mut c_void) {
        match self {
            // A host task may run its own event loop. Do not borrow the
            // session across the callback.
            Self::Task(task) => task.run(),
            Self::RequestFrame => {
                // SAFETY: The queue delivers work on the live window's thread.
                let window = unsafe { (*context.cast::<Session>()).window };
                if let Some(window) = window {
                    window.request_frame();
                }
            }
            Self::Mount(batch) => {
                // SAFETY: Mounting is synchronous and does not call Rust back.
                let cx = unsafe { &mut *context.cast::<Session>() };
                if let (Some(window), Some(control)) = (cx.window, cx.control()) {
                    cx.mounter.apply(window, &control, &batch);
                }
            }
        }
    }
}

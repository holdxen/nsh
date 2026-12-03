//! Surface ownership and the standalone Qt host.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    io,
    marker::PhantomData,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use nsh_core::{
    MountBatch, NO_NATIVE_HEADER, ROOT_ID,
    geometry::{Size, px},
    image::loader::{AssetBase, Context},
    main_thread::MainThreadTask,
    platform::{ColorScheme, Environment, Idiom, Os},
};
use nsh_engine::{Engine, EngineConfig, EngineControl, MountSink};

use crate::{
    bridge::{self, Surface, SurfaceCallbacks, SurfaceMetrics},
    mount::Mounter,
    text::QtTextEngine,
};

/// What a window runs.
pub enum AppSource {
    /// A Rust app: its root component.
    Rust(Box<nsh_core::element::Root>),
    /// A JS bundle.
    Bundle(Box<nsh_engine::Bundle>),
}

/// The UI sets every app this surface runs may import (`nsh/base`, an
/// app's own components). Set before [`run_app`] / [`AppView::load`].
pub fn set_ui_sets(sets: Vec<nsh_core::element::Registry>) {
    UI_SETS.with(|ui| *ui.borrow_mut() = sets);
}

thread_local! {
    static UI_SETS: RefCell<Vec<nsh_core::element::Registry>> = RefCell::default();
}

/// Options for the standalone window, in logical points.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AppOptions {
    /// The initial window title.
    pub title: String,
    /// The initial content width and height.
    pub size: (u32, u32),
    /// Where a packaged app's bundled `asset:/` files are.
    pub asset_base: Option<AssetBase>,
}

impl Default for AppOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            size: (800, 600),
            asset_base: None,
        }
    }
}

/// One NSH app surface owned by the caller on the Qt GUI thread.
///
/// Place it under an existing `QQuickItem` with [`Self::set_parent_item`].
/// Drop it on the GUI thread before destroying the host's `QGuiApplication`.
/// Each view runs its own app and uses the host's event loop.
#[non_exhaustive]
pub struct AppView {
    surface: Surface,
    session: Box<Session>,
    _gui_thread: PhantomData<Rc<()>>,
}

impl AppView {
    /// Creates an empty surface. A `QGuiApplication` must already exist.
    pub fn new() -> io::Result<Self> {
        let mut session = Box::new(Session::default());
        let callbacks = SurfaceCallbacks {
            metrics: update_metrics,
            frame,
            pointer: crate::mount::pointer,
            wheel: crate::scroll::wheel,
            focus: crate::keys::focus,
            key: crate::keys::key,
        };
        // SAFETY: The boxed context lives until the native surface is destroyed.
        let native = unsafe { bridge::nsh_qt_new(ROOT_ID, (&raw mut *session).cast(), callbacks) };
        let surface = Surface::from_raw(native).ok_or_else(|| {
            io::Error::other("an AppView must be created on the Qt application's GUI thread")
        })?;
        let view = Self {
            surface,
            session,
            _gui_thread: PhantomData,
        };
        view.session.surface.set(Some(surface));
        Ok(view)
    }

    /// Attaches the surface to a Qt Quick item and follows that item's size.
    /// Passing `None` detaches the surface. AppView keeps ownership in both cases.
    ///
    /// # Safety
    /// `parent`, when present, must point to a live `QQuickItem` on the GUI
    /// thread. It must be outside this surface's subtree.
    pub unsafe fn set_parent_item(&mut self, parent: Option<NonNull<c_void>>) {
        // SAFETY: The caller supplies a valid visual parent or detaches the item.
        unsafe {
            bridge::nsh_qt_set_parent(
                self.surface,
                parent.map_or(std::ptr::null_mut(), NonNull::as_ptr),
            )
        };
    }

    /// Where bundled `asset:/` files are, before [`Self::load`]: the
    /// app's images resolve them.
    pub fn set_asset_base(&mut self, base: Option<AssetBase>) {
        self.session.asset_base = base;
    }

    /// Starts a single-surface app, replacing the app previously loaded here.
    /// The surface supplies its viewport, desktop environment and header metrics.
    pub fn load(&mut self, mut config: EngineConfig) -> io::Result<()> {
        if config.ui_sets.is_empty() {
            config.ui_sets = UI_SETS.with(|ui| ui.borrow().clone());
        }
        self.stop();
        let metrics = self.surface.metrics();
        config.viewport = metrics.size();
        config.header_heights = NO_NATIVE_HEADER;
        let env = &mut config.environment;
        env.os = if cfg!(target_os = "macos") {
            Os::MacOs
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        };
        env.idiom = Idiom::Desktop;
        env.platform = Some("qtquick");
        env.tab_bar = false;
        env.scheme_links = Some(false);
        env.clipboard_images = Some(false);
        metrics.apply(env);
        self.session.environment.set(*env);
        self.session
            .scale
            .store(env.pixel_ratio.to_bits(), Ordering::Relaxed);
        self.session.access = match &config.app {
            nsh_engine::App::Js(bundle) => bundle.policy.access(),
            nsh_engine::App::Rust(root) => nsh_engine::Policy {
                declared: root.capabilities_ref().cloned(),
                ..nsh_engine::Policy::default()
            }
            .access(),
        };
        let scale = self.session.scale.clone();
        let engine = Engine::start(config, move || QtTextEngine::new(scale), Sink(self.surface))?;
        self.session.image_cache = engine.image_cache();
        self.session.media_files = engine.media_files();
        *self.session.engine.borrow_mut() = Some(engine);
        Ok(())
    }

    /// Stops the app and clears its mounted views. The host item can be reused.
    pub fn stop(&mut self) {
        // Joining the producer before clearing the queue prevents an old app
        // from posting work to the next app's node table.
        let engine = self.session.engine.borrow_mut().take();
        drop(engine);
        self.surface.clear();
        self.session.mounter.replace(Mounter::default());
    }
}

impl Drop for AppView {
    fn drop(&mut self) {
        self.stop();
        // SAFETY: The engine and its queued callbacks are gone, and the
        // boxed callback context remains alive until after this call.
        unsafe { bridge::nsh_qt_delete(self.surface) };
    }
}

/// Runs a single-surface NSH app in a Qt Quick window until it closes.
/// Call on the process's main thread before creating a Qt application.
pub fn run_app(options: AppOptions, config: EngineConfig) -> io::Result<()> {
    fn dimension(value: u32) -> io::Result<i32> {
        i32::try_from(value)
            .ok()
            .filter(|dimension| *dimension > 0)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid window size"))
    }

    struct Launch {
        config: Option<EngineConfig>,
        view: Option<AppView>,
        error: Option<io::Error>,
    }

    extern "C" fn open(context: *mut c_void, parent: NonNull<c_void>) -> bool {
        // SAFETY: The native loop calls this once with the live launch state
        // and its window's content item, both on the GUI thread.
        let cx = unsafe { &mut *context.cast::<Launch>() };
        let Some(config) = cx.config.take() else {
            return false;
        };
        let result = AppView::new().and_then(|mut view| {
            // SAFETY: The content item belongs to the window of this run.
            unsafe { view.set_parent_item(Some(parent)) };
            view.load(config)?;
            Ok(view)
        });
        match result {
            Ok(view) => {
                cx.view = Some(view);
                true
            }
            Err(error) => {
                cx.error = Some(error);
                false
            }
        }
    }

    extern "C" fn close(context: *mut c_void) {
        // SAFETY: Qt calls close on the calling thread before destroying
        // the window and application.
        let cx = unsafe { &mut *context.cast::<Launch>() };
        drop(cx.view.take());
    }

    let mut launch = Launch {
        config: Some(config),
        view: None,
        error: None,
    };
    // SAFETY: The native loop calls open and close on this thread while
    // `launch` is still in scope.
    let exit = unsafe {
        bridge::nsh_qt_run(
            options.title.as_str().into(),
            dimension(options.size.0)?,
            dimension(options.size.1)?,
            (&raw mut launch).cast(),
            open,
            close,
        )
    };
    if let Some(error) = launch.error {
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
    engine: RefCell<Option<Engine>>,
    pub(crate) mounter: RefCell<Mounter>,
    surface: Cell<Option<Surface>>,
    environment: Cell<Environment>,
    scale: Arc<AtomicU32>,
    asset_base: Option<AssetBase>,
    access: nsh_core::access::Access,
    media_files: Arc<nsh_core::access::MediaFiles>,
    image_cache: Option<nsh_core::image::DiskCache>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            engine: RefCell::default(),
            mounter: RefCell::default(),
            surface: Cell::default(),
            environment: Cell::default(),
            scale: Arc::default(),
            asset_base: None,
            access: nsh_core::access::Access::all(),
            media_files: Arc::default(),
            image_cache: None,
        }
    }
}

impl Session {
    pub(crate) fn scale(&self) -> f32 {
        f32::from_bits(self.scale.load(Ordering::Relaxed))
    }

    /// The surface's size in points, as Qt last reported it: the size of
    /// the one Qt surface the app's windows are shown in.
    pub(crate) fn surface_size(&self) -> Size<nsh_core::Points> {
        self.environment.get().window
    }

    /// What a view's image load goes through.
    pub(crate) fn image_context(&self, remote: bool) -> Context {
        Context {
            asset_base: self.asset_base.clone(),
            read_asset: None,
            access: Arc::new(self.access.clone()),
            media_files: self.media_files.clone(),
            disk: remote.then(|| self.image_cache.clone()).flatten(),
            transport: None,
        }
    }

    /// A sender for a load's result that reaches this surface's GUI
    /// thread from any loader thread.
    pub(crate) fn poster(&self) -> impl Fn(crate::image::Loaded) + Send + Copy + 'static {
        let surface = self.surface.get();
        move |loaded| {
            if let Some(surface) = surface {
                surface.post(Work::Image(loaded));
            }
        }
    }
    pub(crate) fn control(&self) -> Option<EngineControl> {
        self.engine.borrow().as_ref().map(Engine::control)
    }
}

impl SurfaceMetrics {
    fn size(&self) -> Size<nsh_core::Points> {
        Size::new(px(self.width), px(self.height))
    }

    fn apply(&self, env: &mut Environment) {
        env.window = self.size();
        env.pixel_ratio = self.scale;
        env.color_scheme = if self.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
    }
}

extern "C" fn update_metrics(context: *mut c_void, metrics: SurfaceMetrics) {
    // SAFETY: Qt runs this callback while the GUI-thread session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        let mut env = cx.environment.get();
        let previous = env;
        metrics.apply(&mut env);
        if env != previous {
            cx.environment.set(env);
            cx.scale.store(env.pixel_ratio.to_bits(), Ordering::Relaxed);
            if env.window != previous.window {
                control.resize(env.window);
                // The app's windows of its own share this one surface, so
                // their roots fill it at its new size.
                cx.mounter
                    .borrow_mut()
                    .surface_resized(&control, env.window);
            }
            control.set_environment(env);
            // The engine lays the app out again at the new size on its own
            // turn; ask for the frame that shows it.
            control.frame();
        }
    }
}

extern "C" fn frame(context: *mut c_void) {
    // SAFETY: Qt runs this callback while the GUI-thread session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        control.frame();
    }
}

struct Sink(Surface);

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
    Image(crate::image::Loaded),
    Wheel {
        id: nsh_core::NodeId,
        dx: f32,
        dy: f32,
    },
}

impl Work {
    pub(crate) fn run(self, context: *mut c_void) {
        // SAFETY: Qt delivers work on the live surface's GUI thread. Use the
        // context only for frame and mount work; a host task can close its surface.
        let session = || unsafe { &*context.cast::<Session>() };
        match self {
            Self::Task(task) => task.run(),
            Self::RequestFrame => {
                if let Some(surface) = session().surface.get() {
                    surface.request_frame();
                }
            }
            Self::Mount(batch) => {
                let cx = session();
                if let (Some(surface), Some(control)) = (cx.surface.get(), cx.control()) {
                    cx.mounter.borrow_mut().apply(surface, &control, &batch, cx);
                }
            }
            Self::Wheel { id, dx, dy } => {
                let cx = session();
                if let Some(surface) = cx.surface.get() {
                    cx.mounter.borrow_mut().wheel(surface, cx, id, dx, dy);
                }
            }
            Self::Image(loaded) => {
                let cx = session();
                if let (Some(surface), Some(control)) = (cx.surface.get(), cx.control()) {
                    cx.mounter.borrow_mut().image(surface, &control, loaded);
                }
            }
        }
    }
}

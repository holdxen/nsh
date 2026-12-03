//! Surface ownership and the standalone Qt host.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    io,
    marker::PhantomData,
    path::PathBuf,
    ptr::NonNull,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use nsh_core::{
    EventKind, EventPayload, MountBatch, NO_NATIVE_HEADER, NodeId, PayloadValue, ROOT_ID,
    geometry::{Bounds, Size, point, px},
    image::loader::{AssetBase, Context},
    main_thread::MainThreadTask,
    platform::{Appearance, ColorScheme, Environment, Idiom, Os},
};
#[cfg(feature = "dev")]
use nsh_dev::DevEvent;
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

pub(crate) fn ui_sets() -> Vec<nsh_core::element::Registry> {
    UI_SETS.with(|ui| ui.borrow().clone())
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
            window_metrics: None,
            input_changed,
            input_submit,
            input_focus,
            input_composing,
            input_composition,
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
    pub fn load(&mut self, config: EngineConfig) -> io::Result<()> {
        self.session.load(config, self.surface)
    }

    /// Connects to a development server, replacing the current app. Its
    /// bundles and hot updates arrive on this surface's Qt GUI thread.
    #[cfg(feature = "dev")]
    pub fn connect_dev_server(&mut self, url: impl Into<String>) -> io::Result<()> {
        self.stop();
        self.session.dev = Some(crate::dev::DevSession::start(url.into(), self.surface)?);
        Ok(())
    }

    /// Stops the app and clears its mounted views. The host item can be reused.
    pub fn stop(&mut self) {
        self.session.stop(self.surface);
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
    run(options, LaunchKind::Config(Box::new(config)))
}

/// Runs a Qt window that follows a development server's app, until it closes.
/// Call on the process's main thread before creating a Qt application.
#[cfg(feature = "dev")]
pub fn run_dev(options: AppOptions, url: impl Into<String>) -> io::Result<()> {
    run(options, LaunchKind::Dev(url.into()))
}

enum LaunchKind {
    Config(Box<EngineConfig>),
    #[cfg(feature = "dev")]
    Dev(String),
}

fn run(options: AppOptions, kind: LaunchKind) -> io::Result<()> {
    fn dimension(value: u32) -> io::Result<i32> {
        i32::try_from(value)
            .ok()
            .filter(|dimension| *dimension > 0)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid window size"))
    }

    struct Launch {
        kind: Option<LaunchKind>,
        asset_base: Option<AssetBase>,
        view: Option<AppView>,
        error: Option<io::Error>,
    }

    extern "C" fn open(context: *mut c_void, parent: NonNull<c_void>) -> bool {
        // SAFETY: The native loop calls this once with the live launch state
        // and its window's content item, both on the GUI thread.
        let cx = unsafe { &mut *context.cast::<Launch>() };
        let Some(kind) = cx.kind.take() else {
            return false;
        };
        let result = AppView::new().and_then(|mut view| {
            // SAFETY: The content item belongs to the window of this run.
            unsafe { view.set_parent_item(Some(parent)) };
            view.set_asset_base(cx.asset_base.take());
            match kind {
                LaunchKind::Config(config) => view.load(*config)?,
                #[cfg(feature = "dev")]
                LaunchKind::Dev(url) => view.connect_dev_server(url)?,
            }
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

    // The app declares its windows; the host window is invisible, as on the
    // other desktop hosts. A Rust root renders into the host window itself.
    let show = matches!(&kind, LaunchKind::Config(config) if matches!(config.app, nsh_engine::App::Rust(_)));
    let mut launch = Launch {
        kind: Some(kind),
        asset_base: options.asset_base.clone(),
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
            show,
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
    pub(crate) windows: RefCell<crate::window::Windows>,
    pub(crate) notifications: RefCell<crate::notifications::State>,
    surface: Cell<Option<Surface>>,
    environment: Cell<Environment>,
    /// The app's forced appearance, from `MountItem::Appearance`.
    appearance: Cell<Appearance>,
    /// What Qt last reported about the system's appearance.
    system_dark: Cell<bool>,
    scale: Arc<AtomicU32>,
    asset_base: Option<AssetBase>,
    access: nsh_core::access::Access,
    media_files: Arc<nsh_core::access::MediaFiles>,
    image_cache: Option<nsh_core::image::DiskCache>,
    #[cfg(feature = "dev")]
    dev: Option<crate::dev::DevSession>,
    #[cfg(feature = "dev")]
    pub(crate) test_model: Option<std::sync::Arc<nsh_testing::agent::Model>>,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            engine: RefCell::default(),
            mounter: RefCell::default(),
            windows: RefCell::default(),
            notifications: RefCell::default(),
            surface: Cell::default(),
            environment: Cell::default(),
            appearance: Cell::default(),
            system_dark: Cell::default(),
            scale: Arc::default(),
            asset_base: None,
            access: nsh_core::access::Access::all(),
            media_files: Arc::default(),
            image_cache: None,
            #[cfg(feature = "dev")]
            dev: None,
            #[cfg(feature = "dev")]
            test_model: None,
        }
    }
}

impl Session {
    /// Starts `config` on this surface, replacing the app previously loaded.
    pub(crate) fn load(&mut self, mut config: EngineConfig, surface: Surface) -> io::Result<()> {
        if config.ui_sets.is_empty() {
            config.ui_sets = ui_sets();
        }
        self.stop(surface);
        let metrics = surface.metrics();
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
        env.notifications = true;
        metrics.apply(env);
        self.system_dark.set(metrics.dark);
        env.color_scheme = self.appearance.get().resolve(env.color_scheme);
        self.environment.set(*env);
        self.scale
            .store(env.pixel_ratio.to_bits(), Ordering::Relaxed);
        self.access = match &config.app {
            nsh_engine::App::Js(bundle) => bundle.policy.access(),
            nsh_engine::App::Rust(root) => nsh_engine::Policy {
                declared: root.capabilities_ref().cloned(),
                ..nsh_engine::Policy::default()
            }
            .access(),
        };
        config.clipboard = Some(Arc::new(QtClipboard));
        config.picker = Some(Arc::new(QtPicker { surface }));
        #[cfg(feature = "dev")]
        if let Some(model) = &self.test_model {
            model.set_up_engine(&mut config);
        }
        let scale = self.scale.clone();
        #[cfg(feature = "dev")]
        let sink = Sink {
            surface,
            model: self.test_model.clone(),
        };
        #[cfg(not(feature = "dev"))]
        let sink = Sink { surface };
        let engine = Engine::start(config, move || QtTextEngine::new(scale), sink)?;
        // This backend has no shader renderer: let the app see shaders as
        // unavailable instead of mounting shader views that draw nothing.
        engine.control().shaders_unavailable();
        #[cfg(feature = "dev")]
        if let Some(model) = &self.test_model {
            model.engine_started(engine.control());
        }
        self.image_cache = engine.image_cache();
        self.media_files = engine.media_files();
        *self.engine.borrow_mut() = Some(engine);
        Ok(())
    }

    /// Joins the producer before clearing the queue, so an old app cannot
    /// post work to the next app's node table. The dev connection stays.
    pub(crate) fn stop(&mut self, surface: Surface) {
        let engine = self.engine.borrow_mut().take();
        drop(engine);
        // Release the mounted views before their windows: Qt owns the items
        // parented into a window and destroys them with it.
        surface.clear();
        self.with_windows(|windows| windows.clear());
        self.mounter.replace(Mounter::default());
        *self.notifications.borrow_mut() = crate::notifications::State::default();
    }

    pub(crate) fn scale(&self) -> f32 {
        f32::from_bits(self.scale.load(Ordering::Relaxed))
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

    /// The app forced an appearance: every surface follows it, as the GTK
    /// backend's CSS classes do for its windows.
    pub(crate) fn set_appearance(&self, control: &EngineControl, appearance: Appearance) {
        if self.appearance.replace(appearance) == appearance {
            return;
        }
        self.apply_appearance(control);
    }

    fn apply_appearance(&self, control: &EngineControl) {
        let mut env = self.environment.get();
        let system = if self.system_dark.get() {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        };
        env.color_scheme = self.appearance.get().resolve(system);
        self.environment.set(env);
        control.set_environment(env);
        // SAFETY: Appearance changes are applied on Qt's GUI thread.
        unsafe { bridge::nsh_qt_set_color_scheme(env.color_scheme == ColorScheme::Dark) };
        control.frame();
    }

    /// A test's `set_dark` step changes the system appearance the app sees.
    #[cfg(feature = "dev")]
    pub(crate) fn set_dark(&self, dark: bool) -> Result<(), String> {
        let Some(control) = self.control() else {
            return Err("the app's engine is not running".into());
        };
        if self.system_dark.replace(dark) != dark {
            self.apply_appearance(&control);
        }
        Ok(())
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
    #[cfg(feature = "dev")]
    pub(crate) fn window_state(
        &self,
        root: nsh_core::NodeId,
    ) -> Option<nsh_core::desktop::WindowState> {
        self.windows.borrow().state_of(root)
    }

    #[cfg(feature = "dev")]
    pub(crate) fn window_surface(&self, root: nsh_core::NodeId) -> Option<crate::bridge::Surface> {
        self.windows.borrow().surface_of(root)
    }

    #[cfg(feature = "dev")]
    pub(crate) fn resize_window(
        &self,
        root: nsh_core::NodeId,
        width: nsh_core::geometry::Points,
        height: nsh_core::geometry::Points,
    ) -> Result<(), String> {
        self.with_windows(|windows| windows.resize(root, width, height))
    }

    #[cfg(feature = "dev")]
    pub(crate) fn close_window(&self, root: nsh_core::NodeId) -> Result<(), String> {
        let Some(control) = self.control() else {
            return Err("the app's engine is not running".into());
        };
        self.with_windows(|windows| {
            windows.request(&control, root, &nsh_core::desktop::WindowRequest::Close)
        });
        Ok(())
    }

    pub(crate) fn surface(&self) -> Option<Surface> {
        self.surface.get()
    }

    pub(crate) fn control(&self) -> Option<EngineControl> {
        self.engine.borrow().as_ref().map(Engine::control)
    }

    /// Applies a window command. Taking the table out lets Qt's callbacks
    /// re-enter this surface while a window is being created or destroyed.
    pub(crate) fn with_windows<R>(&self, f: impl FnOnce(&mut crate::window::Windows) -> R) -> R {
        let mut windows = self.windows.take();
        let result = f(&mut windows);
        let nested = self.windows.take();
        windows.merge(nested);
        self.windows.replace(windows);
        result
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

pub(crate) extern "C" fn pick_done(context: *mut c_void, bytes: crate::bridge::Bytes) {
    // SAFETY: The context is the boxed sender posted by `QtPicker::pick`.
    let sender = unsafe { Box::from_raw(context.cast::<std::sync::mpsc::Sender<Vec<PathBuf>>>()) };
    let paths = if bytes.is_null() {
        Vec::new()
    } else {
        // SAFETY: Qt handed us an owned buffer for this call.
        unsafe { bytes.into_owned() }
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| PathBuf::from(String::from_utf8_lossy(path).into_owned()))
            .collect()
    };
    let _ = sender.send(paths);
}

pub(crate) extern "C" fn tray_clicked(context: *mut c_void, id: NodeId) {
    // SAFETY: Qt calls on the GUI thread with a live session.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    control.dispatch_event(
        nsh_core::ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(f64::from(id)))]),
    );
}

pub(crate) extern "C" fn menu_selected(context: *mut c_void, id: NodeId) {
    // SAFETY: Qt calls on the GUI thread with a live session.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    control.dispatch_event(
        nsh_core::ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(f64::from(id)))]),
    );
}

pub(crate) extern "C" fn menu_bar_selected(context: *mut c_void, id: NodeId, role: u8) {
    // SAFETY: Qt calls on the GUI thread with a live session.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    if let Some(role) = crate::mount::role_from_index(role) {
        if let Some(surface) = cx.surface.get() {
            crate::mount::perform_role(surface, &control, role);
        }
        return;
    }
    control.dispatch_event(
        nsh_core::ROOT_ID,
        EventKind::Menu,
        EventPayload::Map(vec![("id", PayloadValue::Number(f64::from(id)))]),
    );
}

pub(crate) extern "C" fn input_composing(
    context: *mut c_void,
    _surface: Surface,
    id: NodeId,
    bytes: crate::bridge::Bytes,
) {
    // SAFETY: Qt calls with a live session and UTF-8 bytes for this call.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    let text = unsafe { bytes.as_str() }.to_owned();
    control.input_composing(id, (!text.is_empty()).then_some(text));
}

pub(crate) extern "C" fn input_composition(
    context: *mut c_void,
    _surface: Surface,
    id: NodeId,
    composing: bool,
    bytes: crate::bridge::Bytes,
) {
    // SAFETY: Qt calls with a live session and UTF-8 bytes for this call.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    let text = unsafe { bytes.as_str() }.to_owned();
    control.dispatch_event(
        id,
        EventKind::CompositionChange,
        EventPayload::Map(vec![
            ("composing", PayloadValue::Bool(composing)),
            ("text", PayloadValue::Str(text)),
        ]),
    );
}

/// The platform clipboard behind `nsh/clipboard` calls.
struct QtClipboard;

impl nsh_core::clipboard::ClipboardBackend for QtClipboard {
    fn text(&self) -> Option<String> {
        // SAFETY: Qt returns an owned buffer for this call.
        unsafe {
            let bytes = bridge::nsh_qt_clipboard_text();
            if bytes.is_null() {
                return None;
            }
            String::from_utf8(bytes.into_owned()).ok()
        }
    }

    fn set_text(&self, text: Option<String>) {
        // SAFETY: The bytes live for this synchronous call.
        unsafe { bridge::nsh_qt_clipboard_set_text(text.as_deref().unwrap_or("").into()) };
    }
}

/// A posted pick request's reply channel, owned by the Qt callback.
struct PickContext(usize);

// SAFETY: The pointer is only dereferenced on the Qt GUI thread by
// `pick_done`, after the channel was moved to that thread.
unsafe impl Send for PickContext {}

/// The native file dialog through NSH's picker API. Calls happen on the
/// engine thread but the dialog runs on Qt's GUI thread.
struct QtPicker {
    surface: Surface,
}

// SAFETY: The handle only posts work through Qt's thread-safe invocation.
unsafe impl Send for QtPicker {}
unsafe impl Sync for QtPicker {}

impl QtPicker {
    fn pick(&self, images: bool, multiple: bool, limit: u32) -> Vec<nsh_core::picker::PickedFile> {
        use std::sync::mpsc;
        let (sender, receiver): (mpsc::Sender<Vec<PathBuf>>, _) = mpsc::channel();
        let context = PickContext(Box::into_raw(Box::new(sender)) as usize);
        self.surface.post(Work::Gui(Box::new(move || {
            // SAFETY: Qt calls back with this pointer on the GUI thread.
            unsafe {
                bridge::nsh_qt_pick_files(context.0 as *mut c_void, images, multiple, pick_done)
            };
        })));
        let paths = receiver.recv().unwrap_or_default();
        use nsh_core::picker::PickedFile;
        paths
            .into_iter()
            .take(limit as usize)
            .filter_map(|path| {
                let bytes = std::fs::read(&path).ok()?;
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let mut file = PickedFile::new(name, "", nsh_core::image::ImageData::new(bytes));
                file.last_modified = std::fs::metadata(&path)
                    .and_then(|meta| meta.modified())
                    .ok();
                Some(file)
            })
            .collect()
    }
}

impl nsh_core::picker::PickerBackend for QtPicker {
    fn pick_images(&self, request: nsh_core::picker::PickRequest) -> nsh_core::picker::PickFuture {
        let picked = self.pick(true, request.multiple(), request.limit);
        Box::pin(std::future::ready(picked))
    }

    fn pick_files(
        &self,
        request: nsh_core::picker::FilePickRequest,
    ) -> nsh_core::picker::PickFuture {
        let picked = self.pick(false, request.limit > 1, request.limit);
        Box::pin(std::future::ready(picked))
    }
}

fn input_bounds(rect: crate::bridge::Rect) -> Bounds<nsh_core::Points> {
    Bounds::new(
        point(px(rect.x), px(rect.y)),
        Size::new(px(rect.width), px(rect.height)),
    )
}

/// An input's text, caret or selection changed on the Qt GUI thread.
pub(crate) extern "C" fn input_changed(
    context: *mut c_void,
    _surface: Surface,
    id: NodeId,
    bytes: crate::bridge::Bytes,
    count: u32,
    start: u32,
    end: u32,
    caret: crate::bridge::Rect,
    reason: u8,
) {
    // SAFETY: Qt calls with a live session and UTF-8 bytes valid for this call.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    if reason == 1 {
        let text = unsafe { bytes.as_str() }.to_owned();
        control.dispatch_event(
            id,
            EventKind::ChangeText,
            EventPayload::Text { text, count },
        );
    }
    control.dispatch_event(
        id,
        EventKind::SelectionChange,
        EventPayload::Map(vec![
            ("start", PayloadValue::Number(f64::from(start))),
            ("end", PayloadValue::Number(f64::from(end))),
        ]),
    );
    control.dispatch_event(
        id,
        EventKind::CaretMove,
        EventPayload::caret(input_bounds(caret)),
    );
}

pub(crate) extern "C" fn input_submit(
    context: *mut c_void,
    _surface: Surface,
    id: NodeId,
    bytes: crate::bridge::Bytes,
    count: u32,
) {
    // SAFETY: Qt calls with a live session and UTF-8 bytes valid for this call.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    let text = unsafe { bytes.as_str() }.to_owned();
    control.dispatch_event(
        id,
        EventKind::SubmitEditing,
        EventPayload::Text { text, count },
    );
}

pub(crate) extern "C" fn input_focus(
    context: *mut c_void,
    _surface: Surface,
    id: NodeId,
    focused: bool,
) {
    if id == 0 {
        return;
    }
    // SAFETY: Qt calls with a live session on the GUI thread.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    control.dispatch_event(
        id,
        if focused {
            EventKind::Focus
        } else {
            EventKind::Blur
        },
        EventPayload::None,
    );
}

extern "C" fn update_metrics(context: *mut c_void, metrics: SurfaceMetrics) {
    // SAFETY: Qt runs this callback while the GUI-thread session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        let mut env = cx.environment.get();
        let previous = env;
        cx.system_dark.set(metrics.dark);
        metrics.apply(&mut env);
        env.color_scheme = cx.appearance.get().resolve(if metrics.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        });
        if env != previous {
            cx.environment.set(env);
            // SAFETY: Qt calls metrics on the GUI thread.
            unsafe { bridge::nsh_qt_set_color_scheme(env.color_scheme == ColorScheme::Dark) };
            cx.scale.store(env.pixel_ratio.to_bits(), Ordering::Relaxed);
            if env.window != previous.window {
                control.resize(env.window);
            }
            control.set_environment(env);
            // The engine lays the app out again at the new size on its own
            // turn; ask for the frame that shows it.
            control.frame();
        }
    }
}

pub(crate) extern "C" fn frame(context: *mut c_void) {
    // SAFETY: Qt runs this callback while the GUI-thread session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    if let Some(control) = cx.control() {
        control.frame();
    }
}

struct Sink {
    surface: Surface,
    #[cfg(feature = "dev")]
    model: Option<std::sync::Arc<nsh_testing::agent::Model>>,
}

impl MountSink for Sink {
    fn submit(&self, batch: MountBatch) {
        #[cfg(feature = "dev")]
        if let Some(model) = &self.model {
            model.apply(&nsh_core::MountBatch {
                items: batch.items.clone(),
            });
        }
        self.surface.post(Work::Mount(batch));
    }

    fn request_frame(&self) {
        self.surface.post(Work::RequestFrame);
    }

    fn run_on_main_thread(&self, task: MainThreadTask) {
        self.surface.post(Work::Task(task));
    }
}

pub(crate) enum Work {
    Mount(MountBatch),
    RequestFrame,
    Task(MainThreadTask),
    Gui(Box<dyn FnOnce() + Send>),
    Image(crate::image::Loaded),
    #[cfg(feature = "dev")]
    Dev(Box<DevEvent>),
    #[cfg(feature = "dev")]
    Agent(Box<dyn FnOnce(&mut Session) + Send>),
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
            Self::Gui(task) => task(),
            Self::RequestFrame => {
                if let Some(surface) = session().surface.get() {
                    let cx = unsafe { &mut *context.cast::<Session>() };
                    cx.mounter.borrow_mut().sync_scrolls();
                    cx.mounter.borrow_mut().flush_moved(surface);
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
            #[cfg(feature = "dev")]
            Self::Agent(task) => {
                // SAFETY: Qt delivers this on the surface's GUI thread.
                let cx = unsafe { &mut *context.cast::<Session>() };
                task(cx);
            }
            #[cfg(feature = "dev")]
            Self::Dev(event) => {
                // SAFETY: Qt delivers this on the surface's GUI thread, where
                // the session is not otherwise borrowed.
                let cx = unsafe { &mut *context.cast::<Session>() };
                // Take the connection out so its event can replace the app
                // without two mutable borrows of the session.
                let mut dev = cx.dev.take();
                if let Some(dev) = &mut dev {
                    dev.event(cx, *event);
                }
                cx.dev = dev;
            }
        }
    }
}

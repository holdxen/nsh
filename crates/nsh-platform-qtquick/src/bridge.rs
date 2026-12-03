//! The C ABI shared with `cpp/shared.h`. Qt objects stay behind opaque pointers.

use std::{ffi::c_void, panic::AssertUnwindSafe, ptr::NonNull};

use nsh_core::{
    NodeId, Points, ViewStyle,
    geometry::{Bounds, DefiniteLength, REM_SIZE},
};

use crate::app::Work;

#[repr(C)]
pub(crate) struct Bytes {
    data: *const u8,
    len: usize,
}

impl Bytes {
    /// The bytes as a string (Qt lends valid UTF-8).
    ///
    /// # Safety
    /// `data` must point to `len` bytes of UTF-8 that stay alive for the
    /// call, as Qt lends them.
    pub(crate) fn is_null(&self) -> bool {
        self.data.is_null()
    }

    pub(crate) unsafe fn as_slice(&self) -> &[u8] {
        // SAFETY: The caller vouches for the pointer and its lifetime.
        unsafe { std::slice::from_raw_parts(self.data, self.len) }
    }

    pub(crate) unsafe fn into_owned(self) -> Vec<u8> {
        // SAFETY: Qt hands us an owned buffer for one call, freed below.
        let bytes = unsafe { self.as_slice() }.to_vec();
        // SAFETY: The pointer came from Qt's owned screenshot buffer.
        unsafe { nsh_qt_drop_bytes(self.data) };
        bytes
    }

    pub(crate) unsafe fn as_str(&self) -> &str {
        // SAFETY: The caller vouches for the pointer and its lifetime.
        unsafe { std::str::from_utf8_unchecked(self.as_slice()) }
    }
}

impl From<&[u8]> for Bytes {
    fn from(value: &[u8]) -> Self {
        Self {
            data: value.as_ptr(),
            len: value.len(),
        }
    }
}

impl From<&str> for Bytes {
    fn from(value: &str) -> Self {
        Self {
            data: value.as_ptr(),
            len: value.len(),
        }
    }
}

#[derive(Default)]
#[repr(C)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl From<Bounds<Points>> for Rect {
    fn from(bounds: Bounds<Points>) -> Self {
        Self {
            x: bounds.origin.x.0,
            y: bounds.origin.y.0,
            width: bounds.size.width.0,
            height: bounds.size.height.0,
        }
    }
}

#[repr(u8)]
pub(crate) enum MountKind {
    View,
    Text,
    Insert,
    Remove,
    Delete,
    Frame,
    Style,
    Content,
    Pointer,
    Overflow,
    Gradients,
    Image,
    Scroll,
    Input,
}

#[repr(C)]
pub(crate) struct Decoration {
    pub(crate) background: u32,
    pub(crate) radii: [f32; 4],
    pub(crate) widths: [f32; 4],
    pub(crate) colors: [u32; 4],
}

#[repr(C)]
pub(crate) struct Transform {
    matrix: [f32; 16],
    origin: [f32; 3],
    relative_origin: u8,
}

impl Transform {
    pub(crate) fn from_style(style: &ViewStyle) -> Option<Self> {
        if style.transform.is_identity() {
            return None;
        }
        // Translation fractions have already been resolved by the core.
        let matrix = style.transform.matrix(|_| None).0.map(|value| value as f32);
        let origin = style.transform_origin;
        let mut relative_origin = 0;
        let mut axis = |length, bit| match length {
            DefiniteLength::Absolute(length) => length.to_points(REM_SIZE).0,
            DefiniteLength::Fraction(fraction) => {
                relative_origin |= bit;
                fraction.0
            }
        };
        let origin = [axis(origin.x, 1), axis(origin.y, 2), origin.z.0];
        matrix
            .iter()
            .chain(&origin)
            .all(|value| value.is_finite())
            .then_some(Self {
                matrix,
                origin,
                relative_origin,
            })
    }
}

#[repr(C)]
pub(crate) struct VisualStyle {
    pub(crate) decoration: Decoration,
    pub(crate) transform: u32,
}

#[repr(C)]
pub(crate) struct MountOp {
    pub(crate) kind: MountKind,
    pub(crate) flags: u8,
    pub(crate) id: NodeId,
    pub(crate) parent: NodeId,
    pub(crate) before: NodeId,
    pub(crate) style: u32,
    pub(crate) rect: Rect,
    pub(crate) opacity: f32,
    pub(crate) paint: *const TextPaint,
}

impl MountOp {
    pub(crate) fn new(kind: MountKind, id: NodeId) -> Self {
        Self {
            kind,
            flags: 0,
            id,
            parent: 0,
            before: 0,
            style: 0,
            rect: Rect::default(),
            opacity: 1.0,
            paint: std::ptr::null(),
        }
    }
}

#[repr(C)]
pub(crate) struct GradientLayer {
    pub(crate) x1: f32,
    pub(crate) y1: f32,
    pub(crate) x2: f32,
    pub(crate) y2: f32,
    pub(crate) r0: f32,
    pub(crate) r1: f32,
    pub(crate) kind: u8,
    pub(crate) first_stop: u32,
    pub(crate) stop_count: u32,
}

#[repr(C)]
pub(crate) struct GradientStop {
    pub(crate) position: f32,
    pub(crate) color: u32,
}

#[repr(C)]
struct Gradients {
    layers: *const GradientLayer,
    stops: *const GradientStop,
}

#[repr(C)]
pub(crate) struct Hit {
    pub(crate) id: NodeId,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[repr(C)]
pub(crate) struct PointerEvent {
    pub(crate) phase: u8,
    pub(crate) modifiers: u8,
    pub(crate) clicks: u32,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) hits: *const Hit,
    pub(crate) hit_count: usize,
}

#[repr(C)]
pub(crate) struct SurfaceCallbacks {
    pub(crate) metrics: extern "C" fn(*mut c_void, SurfaceMetrics),
    pub(crate) frame: extern "C" fn(*mut c_void),
    pub(crate) pointer: extern "C" fn(*mut c_void, &PointerEvent) -> NodeId,
    pub(crate) wheel: extern "C" fn(*mut c_void, Surface, NodeId, f32, f32),
    pub(crate) focus: extern "C" fn(*mut c_void, Surface, NodeId),
    pub(crate) key: extern "C" fn(*mut c_void, Surface, NodeId, Bytes, u8, bool, u8),
    /// Set for a window of the app's own: reports its frame and content
    /// bounds, scale, appearance, visibility, focus and minimization.
    pub(crate) window_metrics:
        Option<extern "C" fn(*mut c_void, NodeId, Rect, Rect, f32, bool, bool, bool, bool)>,
    pub(crate) input_changed:
        extern "C" fn(*mut c_void, Surface, NodeId, Bytes, u32, u32, u32, Rect, u8),
    pub(crate) input_submit: extern "C" fn(*mut c_void, Surface, NodeId, Bytes, u32),
    pub(crate) input_focus: extern "C" fn(*mut c_void, Surface, NodeId, bool),
    pub(crate) input_composing: extern "C" fn(*mut c_void, Surface, NodeId, Bytes),
    pub(crate) input_composition: extern "C" fn(*mut c_void, Surface, NodeId, bool, Bytes),
}

#[repr(C)]
pub(crate) struct MenuItemWire {
    // SAFETY: `label` borrows a string moved to the GUI thread alongside it.
    pub(crate) kind: u8,
    pub(crate) flags: u8,
    pub(crate) role: u8,
    pub(crate) reserved: u8,
    pub(crate) parent: i32,
    pub(crate) id: u32,
    pub(crate) label: Bytes,
}

// SAFETY: These wire items borrow labels that are moved together to the
// GUI thread and are only read during the menu call.
unsafe impl Send for MenuItemWire {}

#[repr(C)]
pub(crate) struct SurfaceMetrics {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) scale: f32,
    pub(crate) dark: bool,
}

#[repr(C)]
pub(crate) struct TextRun {
    pub(crate) family: Bytes,
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) color: u32,
    pub(crate) size: f32,
    pub(crate) spacing: f32,
    pub(crate) line_height: f32,
    pub(crate) weight: u16,
    pub(crate) italic: bool,
}

#[repr(C)]
pub(crate) struct Paragraph {
    pub(crate) text: Bytes,
    pub(crate) runs: *const TextRun,
    pub(crate) run_count: usize,
    pub(crate) max_lines: u32,
    pub(crate) alignment: u8,
    pub(crate) direction: u8,
    pub(crate) no_wrap: bool,
}

#[repr(C)]
pub(crate) struct TextMeasure {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
}

#[repr(C)]
pub(crate) struct NativeSurface {
    _private: [u8; 0],
}

#[repr(transparent)]
#[derive(Clone, Copy)]
pub(crate) struct Surface(NonNull<NativeSurface>);

// SAFETY: The engine only uses this handle to queue work via Qt's thread-safe
// invocation. The UI thread joins the engine before destroying the surface.
unsafe impl Send for Surface {}

// SAFETY: The handle is only used to queue work through Qt's thread-safe
// invocation; native calls with it happen on the GUI thread.
unsafe impl Sync for Surface {}

impl Surface {
    pub(crate) fn from_raw(native: *mut NativeSurface) -> Option<Self> {
        NonNull::new(native).map(Self)
    }

    #[cfg(feature = "dev")]
    pub(crate) fn as_usize(self) -> usize {
        self.0.as_ptr() as usize
    }

    #[cfg(feature = "dev")]
    pub(crate) fn from_usize(raw: usize) -> Option<Self> {
        NonNull::new(raw as *mut c_void).map(|ptr| Self(ptr.cast()))
    }

    pub(crate) fn metrics(self) -> SurfaceMetrics {
        // SAFETY: The owner reads these metrics on the GUI thread.
        unsafe { nsh_qt_metrics(self) }
    }

    pub(crate) fn clear(self) {
        // SAFETY: The owner calls this on the GUI thread after joining the engine.
        unsafe { nsh_qt_clear(self) };
    }

    pub(crate) fn post(self, work: Work) {
        let task = Box::into_raw(Box::new(Some(work))).cast();
        // SAFETY: Qt owns the task until it runs or its event is discarded.
        unsafe { post_to_main_thread(self, task, run_work, drop_work) };
    }

    pub(crate) fn apply(
        self,
        ops: &[MountOp],
        styles: &[VisualStyle],
        transforms: &[Transform],
        layers: &[GradientLayer],
        stops: &[GradientStop],
    ) -> bool {
        // SAFETY: This is called on the GUI thread. The operations, styles, transforms and text
        // paint records stay alive throughout the synchronous call.
        unsafe {
            nsh_qt_apply(
                self,
                ops.as_ptr(),
                ops.len(),
                styles.as_ptr(),
                transforms.as_ptr(),
                Gradients {
                    layers: layers.as_ptr(),
                    stops: stops.as_ptr(),
                },
            )
        }
    }

    /// Hands a view's picture to it: straight RGBA and where it goes.
    pub(crate) fn image(
        self,
        id: NodeId,
        rgba: *const u8,
        size: (u32, u32),
        bounds: Bounds<Points>,
    ) -> bool {
        let pixels = ImageData {
            rgba,
            width: size.0,
            height: size.1,
            stride: size.0 * 4,
        };
        // SAFETY: The GUI thread reads the pixels during this call.
        unsafe { nsh_qt_image(self, id, pixels, bounds.into()) }
    }

    pub(crate) fn request_frame(self) {
        // SAFETY: The GUI thread calls this within the surface's lifetime.
        unsafe { nsh_qt_request_frame(self) };
    }
}

extern "C" fn run_work(context: *mut c_void, task: *mut c_void) {
    // SAFETY: `Surface::post` allocated the work and Qt runs it at most once,
    // with the still-live session pointer of the target surface.
    let work = unsafe { &mut *task.cast::<Option<Work>>() }.take();
    if let Some(work) = work
        && std::panic::catch_unwind(AssertUnwindSafe(|| work.run(context))).is_err()
    {
        log::error!("A Qt Quick main thread task panicked");
    }
}

extern "C" fn drop_work(task: *mut c_void) {
    // SAFETY: Qt's task guard releases the allocation once, even on shutdown.
    drop(unsafe { Box::from_raw(task.cast::<Option<Work>>()) });
}

#[repr(C)]
pub(crate) struct GlyphCache {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct PreparedText {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct ImageData {
    pub(crate) rgba: *const u8,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) stride: u32,
}

#[repr(C)]
pub(crate) struct TextPaint {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct NativeWindow {
    _private: [u8; 0],
}

#[repr(transparent)]
#[derive(Clone, Copy)]
pub(crate) struct Window(pub(crate) NonNull<NativeWindow>);

unsafe extern "C" {
    pub(crate) fn nsh_qt_run(
        title: Bytes,
        width: i32,
        height: i32,
        show: bool,
        context: *mut c_void,
        open: extern "C" fn(*mut c_void, NonNull<c_void>) -> bool,
        close: extern "C" fn(*mut c_void),
    ) -> i32;
    pub(crate) fn nsh_qt_new(
        root: NodeId,
        context: *mut c_void,
        callbacks: SurfaceCallbacks,
    ) -> *mut NativeSurface;
    pub(crate) fn nsh_qt_delete(surface: Surface);
    pub(crate) fn nsh_qt_set_parent(surface: Surface, parent: *mut c_void);
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn nsh_qt_window_new(
        surface: Surface,
        root: NodeId,
        title: Bytes,
        width: i32,
        height: i32,
        context: *mut c_void,
        callbacks: SurfaceCallbacks,
        closed: extern "C" fn(*mut c_void, NodeId, u8),
    ) -> *mut NativeWindow;
    pub(crate) fn nsh_qt_window_delete(window: Window);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_window_surface(window: Window) -> *mut c_void;
    pub(crate) fn nsh_qt_window_set_title(window: Window, title: Bytes);
    pub(crate) fn nsh_qt_window_set_visible(window: Window, visible: bool);
    pub(crate) fn nsh_qt_window_focus(window: Window);
    pub(crate) fn nsh_qt_window_minimize(window: Window, minimized: bool);
    pub(crate) fn nsh_qt_window_set_mode(window: Window, mode: u8);
    pub(crate) fn nsh_qt_window_close(window: Window);
    pub(crate) fn nsh_qt_window_set_close_policy(
        window: Window,
        closable: bool,
        close_on_press: bool,
    );
    pub(crate) fn nsh_qt_window_set_bounds(window: Window, frame: Rect);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_window_resize(window: Window, width: i32, height: i32);
    pub(crate) fn nsh_qt_window_set_content_size(window: Window, width: f32, height: f32);
    pub(crate) fn nsh_qt_window_set_resizable(window: Window, resizable: bool);
    pub(crate) fn nsh_qt_window_set_transient(window: Window, parent: Option<Window>, modal: bool);
    pub(crate) fn nsh_qt_window_set_frame(window: Window, system_frame: bool);
    pub(crate) fn nsh_qt_window_center(window: Window, display: i32);
    pub(crate) fn nsh_qt_window_attention(window: Window, critical: bool);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_bounds(
        surface: Surface,
        id: NodeId,
        bounds: *mut Rect,
        owner: *mut *const NativeSurface,
    ) -> bool;
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_pointer(surface: Surface, kind: u8, x: f32, y: f32);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_key(surface: Surface, key: Bytes, kind: u8);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_scroll(surface: Surface, x: f32, y: f32, dx: f32, dy: f32);
    #[cfg(feature = "dev")]
    pub(crate) fn nsh_qt_screenshot(surface: Surface) -> Bytes;
    pub(crate) fn nsh_qt_drop_bytes(data: *const u8);
    pub(crate) fn nsh_qt_clipboard_text() -> Bytes;
    pub(crate) fn nsh_qt_clipboard_set_text(text: Bytes);
    pub(crate) fn nsh_qt_pick_files(
        context: *mut c_void,
        images: bool,
        multiple: bool,
        picked: extern "C" fn(*mut c_void, Bytes),
    );
    pub(crate) fn nsh_qt_set_tray(
        surface: Surface,
        context: *mut c_void,
        icon: Bytes,
        tooltip: Bytes,
        click: u32,
        items: *const MenuItemWire,
        count: usize,
        clicked: extern "C" fn(*mut c_void, u32),
    );
    pub(crate) fn nsh_qt_popup_menu(
        surface: Surface,
        items: *const MenuItemWire,
        count: usize,
        x: f32,
        y: f32,
        selected: extern "C" fn(*mut c_void, u32),
    );
    pub(crate) fn nsh_qt_set_app_menu(
        surface: Surface,
        context: *mut c_void,
        items: *const MenuItemWire,
        count: usize,
        selected: extern "C" fn(*mut c_void, u32, u8),
    );
    pub(crate) fn nsh_qt_notification_permission(
        context: *mut c_void,
        id: u32,
        ask: bool,
        answered: extern "C" fn(*mut c_void, u32, Bytes),
    );
    pub(crate) fn nsh_qt_show_notification(
        surface: Surface,
        context: *mut c_void,
        id: u32,
        nid: Bytes,
        title: Bytes,
        body: Bytes,
        silent: bool,
        answered: extern "C" fn(*mut c_void, u32, bool),
    );
    pub(crate) fn nsh_qt_close_notification(surface: Surface, id: Bytes);
    pub(crate) fn nsh_qt_close_all_notifications(surface: Surface);
    pub(crate) fn nsh_qt_listen_notifications(
        surface: Surface,
        context: *mut c_void,
        pressed: extern "C" fn(*mut c_void, Bytes),
    );
    pub(crate) fn nsh_qt_set_badge(count: u32);
    pub(crate) fn nsh_qt_metrics(surface: Surface) -> SurfaceMetrics;
    fn nsh_qt_clear(surface: Surface);
    pub(crate) fn nsh_qt_set_focus(surface: Surface, id: NodeId);
    pub(crate) fn nsh_qt_window_action(surface: Surface, action: u8);
    pub(crate) fn nsh_qt_set_canvas(
        surface: Surface,
        id: NodeId,
        script: Bytes,
        width: f32,
        height: f32,
    );
    pub(crate) fn nsh_qt_canvas_resize(surface: Surface, id: NodeId, width: f32, height: f32);
    pub(crate) fn nsh_qt_key_with_modifiers(surface: Surface, key: Bytes, modifiers: u8, kind: u8);
    pub(crate) fn nsh_qt_input_value(surface: Surface, id: NodeId, text: Bytes, count: u32);
    pub(crate) fn nsh_qt_input_content(surface: Surface, id: NodeId, content: Rect);
    pub(crate) fn nsh_qt_input_select_all(surface: Surface, id: NodeId);
    pub(crate) fn nsh_qt_input_insert_text(surface: Surface, id: NodeId, text: Bytes);
    pub(crate) fn nsh_qt_set_color_scheme(dark: bool);
    fn post_to_main_thread(
        surface: Surface,
        task: *mut c_void,
        call: extern "C" fn(*mut c_void, *mut c_void),
        drop: extern "C" fn(*mut c_void),
    );
    fn nsh_qt_apply(
        surface: Surface,
        ops: *const MountOp,
        len: usize,
        styles: *const VisualStyle,
        transforms: *const Transform,
        gradients: Gradients,
    ) -> bool;
    fn nsh_qt_request_frame(surface: Surface);
    fn nsh_qt_image(surface: Surface, id: NodeId, pixels: ImageData, bounds: Rect) -> bool;
    pub(crate) fn nsh_qt_prepare_text(paragraph: &Paragraph) -> *mut PreparedText;
    pub(crate) fn nsh_qt_drop_text(prepared: NonNull<PreparedText>);
    pub(crate) fn nsh_qt_measure_text(prepared: NonNull<PreparedText>, width: f32) -> TextMeasure;
    pub(crate) fn nsh_qt_new_glyph_cache() -> *mut GlyphCache;
    pub(crate) fn nsh_qt_drop_glyph_cache(cache: NonNull<GlyphCache>);
    pub(crate) fn nsh_qt_layout_text(
        prepared: NonNull<PreparedText>,
        cache: NonNull<GlyphCache>,
        width: f32,
        scale: f32,
    ) -> *mut TextPaint;
    pub(crate) fn nsh_qt_drop_text_paint(paint: NonNull<TextPaint>);
}

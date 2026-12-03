//! The C ABI shared with `cpp/shared.h`. Qt objects stay behind opaque pointers.

use std::{ffi::c_void, panic::AssertUnwindSafe, ptr::NonNull};

use nsh_core::{NodeId, Points, geometry::Bounds};

#[repr(C)]
pub(crate) struct Bytes {
    data: *const u8,
    len: usize,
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
}

#[repr(C)]
pub(crate) struct MountOp {
    pub(crate) kind: MountKind,
    pub(crate) flags: u8,
    pub(crate) id: NodeId,
    pub(crate) parent: NodeId,
    pub(crate) before: NodeId,
    pub(crate) color: u32,
    pub(crate) rect: Rect,
    pub(crate) radius: f32,
    pub(crate) opacity: f32,
    pub(crate) image: *const TextImage,
}

impl MountOp {
    pub(crate) fn new(kind: MountKind, id: NodeId) -> Self {
        Self {
            kind,
            flags: 0,
            id,
            parent: 0,
            before: 0,
            color: 0,
            rect: Rect::default(),
            radius: 0.0,
            opacity: 1.0,
            image: std::ptr::null(),
        }
    }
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
pub(crate) struct WindowCallbacks {
    pub(crate) start: extern "C" fn(*mut c_void, Window, f32, f32, f32, bool) -> bool,
    pub(crate) stop: extern "C" fn(*mut c_void),
    pub(crate) resize: extern "C" fn(*mut c_void, f32, f32),
    pub(crate) frame: extern "C" fn(*mut c_void),
    pub(crate) pointer: extern "C" fn(*mut c_void, &PointerEvent) -> NodeId,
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
pub(crate) struct NativeWindow {
    _private: [u8; 0],
}

#[repr(transparent)]
#[derive(Clone, Copy)]
pub(crate) struct Window(NonNull<NativeWindow>);

// SAFETY: The engine only uses this handle to queue work via Qt's thread-safe
// invocation. The UI thread joins the engine before destroying the window.
unsafe impl Send for Window {}

impl Window {
    pub(crate) fn post(self, work: crate::Work) {
        let task = Box::into_raw(Box::new(Some(work))).cast();
        // SAFETY: Qt owns the task until it runs or its event is discarded.
        unsafe { post_to_main_thread(self, task, run_work, drop_work) };
    }

    pub(crate) fn apply(self, ops: &[MountOp]) -> bool {
        // SAFETY: This is called on the GUI thread. `ops` and the text images
        // it points at stay alive throughout the synchronous call.
        unsafe { nsh_qt_apply(self, ops.as_ptr(), ops.len()) }
    }

    pub(crate) fn request_frame(self) {
        // SAFETY: The GUI thread calls this within the window's lifetime.
        unsafe { nsh_qt_request_frame(self) };
    }
}

extern "C" fn run_work(context: *mut c_void, task: *mut c_void) {
    // SAFETY: `Window::post` allocated the work and Qt runs it at most once,
    // with the still-live session pointer of the target window.
    let work = unsafe { &mut *task.cast::<Option<crate::Work>>() }.take();
    if let Some(work) = work
        && std::panic::catch_unwind(AssertUnwindSafe(|| work.run(context))).is_err()
    {
        log::error!("A Qt Quick main thread task panicked");
    }
}

extern "C" fn drop_work(task: *mut c_void) {
    // SAFETY: Qt's task guard releases the allocation once, even on shutdown.
    drop(unsafe { Box::from_raw(task.cast::<Option<crate::Work>>()) });
}

#[repr(C)]
pub(crate) struct PreparedText {
    _private: [u8; 0],
}

#[repr(C)]
pub(crate) struct TextImage {
    _private: [u8; 0],
}

unsafe extern "C" {
    pub(crate) fn nsh_qt_run(
        title: Bytes,
        width: i32,
        height: i32,
        root: NodeId,
        context: *mut c_void,
        callbacks: WindowCallbacks,
    ) -> i32;
    fn post_to_main_thread(
        window: Window,
        task: *mut c_void,
        call: extern "C" fn(*mut c_void, *mut c_void),
        drop: extern "C" fn(*mut c_void),
    );
    fn nsh_qt_apply(window: Window, ops: *const MountOp, len: usize) -> bool;
    fn nsh_qt_request_frame(window: Window);
    pub(crate) fn nsh_qt_prepare_text(paragraph: &Paragraph) -> *mut PreparedText;
    pub(crate) fn nsh_qt_drop_text(prepared: NonNull<PreparedText>);
    pub(crate) fn nsh_qt_measure_text(prepared: NonNull<PreparedText>, width: f32) -> TextMeasure;
    pub(crate) fn nsh_qt_layout_text(
        prepared: NonNull<PreparedText>,
        width: f32,
        scale: f32,
    ) -> *mut TextImage;
    pub(crate) fn nsh_qt_drop_text_image(image: NonNull<TextImage>);
}

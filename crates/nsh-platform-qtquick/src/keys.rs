//! Keyboard focus and key events: the core's view of them.

use std::ffi::c_void;

use nsh_core::{
    EventKind, EventPayload, NodeId, keyboard::KeyEvent as CoreKeyEvent, keymap::Modifiers,
};

use crate::{app::Session, bridge::Surface};

/// The focused view changed: the mounter reports `FOCUSED` for it.
pub(crate) extern "C" fn focus(context: *mut c_void, surface: Surface, id: NodeId) {
    // SAFETY: Qt runs this on the GUI thread, while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    let _ = surface;
    cx.mounter.borrow_mut().focus_changed(&control, id);
}

/// A key went down (`kind` 1) or up (2) on the focused view.
pub(crate) extern "C" fn key(
    context: *mut c_void,
    surface: Surface,
    id: NodeId,
    bytes: crate::bridge::Bytes,
    modifiers: u8,
    repeat: bool,
    kind: u8,
) {
    // SAFETY: Qt runs this on the GUI thread, while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    // SAFETY: Qt lends the key's bytes for this call.
    let key = unsafe { bytes.as_str() };
    if kind == 1 && key == "Tab" {
        let backward = modifiers & 1 != 0;
        // A view that declared `captureKeys: "tab"` keeps its own key.
        if cx.mounter.borrow().captures_tab(id, backward) {
            // fall through to the normal key dispatch below
        } else {
            let next = cx.mounter.borrow().focus_next(backward);
            if let Some(next) = next {
                // SAFETY: Qt calls with a live surface on its GUI thread.
                cx.mounter.borrow_mut().reveal_focus(next, cx);
                unsafe { crate::bridge::nsh_qt_set_focus(surface, next) };
            }
            return;
        }
    }
    let mut event = CoreKeyEvent::default();
    event.key = nsh_core::element::SharedString::from(key.to_owned());
    event.modifiers = Modifiers {
        shift: modifiers & 1 != 0,
        ctrl: modifiers & 2 != 0,
        alt: modifiers & 4 != 0,
        cmd: modifiers & 8 != 0,
        ..Modifiers::default()
    };
    event.repeat = repeat;
    let kind = if kind == 1 {
        EventKind::KeyDown
    } else {
        EventKind::KeyUp
    };
    control.dispatch_event(id, kind, EventPayload::Key(event));
}

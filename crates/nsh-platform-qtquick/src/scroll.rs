//! Scroll views: the core's scroll state, moved by the wheel and the
//! surface's frames.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

use nsh_core::{
    EventKind, EventMask, EventPayload, Points,
    geometry::{Point, Size, point},
    scroll::{self, KeyMove, ScrollHost, ScrollState},
};

use crate::app::Session;

/// A view that scrolls: the core's state and the offset its children are
/// placed at.
pub(crate) struct ScrollView {
    /// The core's scroll state.
    pub(crate) state: RefCell<ScrollState>,
    /// Where the content's top-left is in the view (its offset as last
    /// applied, which the children are placed by).
    pub(crate) offset: Cell<Point<Points>>,
}

impl Default for ScrollView {
    fn default() -> Self {
        Self {
            state: RefCell::new({
                let mut state = ScrollState::default();
                state.can_zoom = false;
                state
            }),
            offset: Cell::new(point(Points::ZERO, Points::ZERO)),
        }
    }
}

/// What one view's scroll functions need: its id, size and events, and
/// what reports back to the engine.
pub(crate) struct Host<'a> {
    pub(crate) id: u32,
    pub(crate) size: Size<Points>,
    pub(crate) view: &'a ScrollView,
    pub(crate) events: EventMask,
    pub(crate) session: &'a Session,
}

impl ScrollHost for Host<'_> {
    fn scroll<R>(&self, f: impl FnOnce(&ScrollState, Size<Points>) -> R) -> Option<R> {
        Some(f(&self.view.state.borrow(), self.size))
    }

    fn scroll_mut<R>(&self, f: impl FnOnce(&mut ScrollState, Size<Points>) -> R) -> Option<R> {
        let mut state = self.view.state.borrow_mut();
        Some(f(&mut state, self.size))
    }

    fn now(&self) -> f64 {
        static START: std::sync::LazyLock<nsh_core::time::Instant> =
            std::sync::LazyLock::new(nsh_core::time::now);
        nsh_core::time::now()
            .saturating_duration_since(*START)
            .as_secs_f64()
            * 1000.0
    }

    fn listens(&self, kind: EventKind) -> bool {
        self.events.contains(kind)
    }

    fn event(&self, kind: EventKind, payload: EventPayload) {
        if let Some(control) = self.session.control() {
            control.dispatch_event(self.id, kind, payload);
        }
    }

    fn report(&self, offset: Point<Points>, applied: u32) {
        if let Some(control) = self.session.control() {
            control.scroll(self.id, offset, applied);
        }
    }

    fn key_scrolled(&self, key_move: KeyMove) {
        if let Some(control) = self.session.control() {
            control.key_scrolled(self.id, key_move);
        }
    }

    fn moved(&self, offset: Point<Points>) {
        self.view.offset.set(offset);
    }

    fn pulled(&self, _: Points) {}

    fn relayout(&self) {}

    fn redraw(&self) {
        if let Some(surface) = self.session.surface() {
            surface.request_frame();
        }
    }

    fn attached(&self) -> bool {
        true
    }

    fn start_ticking(&self) {
        if let Some(surface) = self.session.surface() {
            surface.request_frame();
        }
    }

    fn dark(&self) -> bool {
        false
    }
}

/// `ScrollConfig`: the view scrolls from now on, or its config changed.
pub(crate) fn config(host: &Host<'_>, horizontal: bool, indicator: bool, mirrored: bool) {
    scroll::config(host, horizontal, indicator, false, mirrored);
}

/// `ScrollContent`: the size the view scrolls.
pub(crate) fn content(host: &Host<'_>, size: Size<Points>) {
    scroll::content(host, size);
}

/// `ScrollBy`: the core shifted the offset, keeping the content in place.
pub(crate) fn by(host: &Host<'_>, dx: f32, dy: f32) {
    scroll::scroll_by(host, point(Points(dx), Points(dy)));
}

/// A mouse wheel's notch: `(x, y)` points, positive towards the start.
pub(crate) fn notch(host: &Host<'_>, delta: Point<Points>) {
    // A wheel notch moves the offset at once (no glide): the desktops'
    // scroll views follow it in the same frame.
    scroll::scroll_by(host, delta);
}

/// A wheel notch on the scroll view under the pointer, in points. The
/// core moves the offset on the surface's own turn.
pub(crate) extern "C" fn wheel(
    context: *mut c_void,
    surface: crate::bridge::Surface,
    id: u32,
    dx: f32,
    dy: f32,
) {
    // SAFETY: Qt runs this on the GUI thread, while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    let _ = cx;
    surface.post(crate::app::Work::Wheel { id, dx, dy });
}

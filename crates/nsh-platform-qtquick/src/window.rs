//! Windows of the app's own. Each `<Window>` root gets a `QQuickWindow`
//! with its own surface; all surfaces share the engine's mounted views.

use std::{collections::BTreeMap, ffi::c_void, ptr::NonNull};

use nsh_core::{
    EventKind, EventPayload, NodeId,
    desktop::{
        CloseReason, OpenWindow, WindowAttributes, WindowCloseCause, WindowEvent, WindowPlacement,
        WindowPosition, WindowRequest, WindowState,
    },
    geometry::{Bounds, Point, point, px, size},
};
use nsh_engine::EngineControl;

use crate::{
    app::Session,
    bridge::{self, Rect, Surface, SurfaceCallbacks, SurfaceMetrics, Window},
};

/// A Qt window and what the app last asked of it.
struct WindowHost {
    raw: Window,
    attributes: WindowAttributes,
    placement: WindowPlacement,
    state: WindowState,
    /// Set when the app asked for the close, so Qt may accept it at once.
    close_accepted: bool,
}

/// The app's windows, keyed by their root node. GUI-thread owned.
#[derive(Default)]
pub(crate) struct Windows {
    hosts: BTreeMap<NodeId, WindowHost>,
}

impl Windows {
    /// Windows created while a command is being applied join this table.
    pub(crate) fn merge(&mut self, other: Windows) {
        self.hosts.extend(other.hosts);
    }

    /// Opens a window of the app's own in its own Qt window.
    pub(crate) fn open(
        &mut self,
        control: &EngineControl,
        session: &Session,
        surface: Surface,
        id: NodeId,
        open: &OpenWindow,
    ) {
        if self.hosts.contains_key(&id) {
            return;
        }
        let placement = open.placement.unwrap_or_else(|| {
            let origin = match open.options.default_position {
                Some(WindowPosition::At(at)) => at,
                _ => point(px(0.0), px(0.0)),
            };
            let size = open
                .options
                .default_size
                .unwrap_or_else(|| size(px(800.0), px(600.0)));
            WindowPlacement::new(
                open.options.default_mode.unwrap_or_default(),
                Bounds::new(origin, size),
            )
        });
        let title = open
            .options
            .attributes
            .title
            .as_deref()
            .unwrap_or(&open.options.id);
        let callbacks = SurfaceCallbacks {
            metrics: no_metrics,
            frame: crate::app::frame,
            pointer: crate::mount::pointer,
            wheel: crate::scroll::wheel,
            focus: crate::keys::focus,
            key: crate::keys::key,
            window_metrics: Some(metrics),
        };
        let context = session as *const Session as *mut c_void;
        // SAFETY: All of this runs on the Qt GUI thread with a live session
        // and primary surface. The window owns a surface sharing its nodes.
        let raw = unsafe {
            bridge::nsh_qt_window_new(
                surface,
                id,
                title.into(),
                placement.bounds.size.width.0.round() as i32,
                placement.bounds.size.height.0.round() as i32,
                context,
                callbacks,
                closed,
            )
        };
        let Some(raw) = NonNull::new(raw) else {
            log::error!("cannot create a Qt window for {id}");
            return;
        };
        let raw = Window(raw);
        let mut state = WindowState::default();
        state.mode = placement.mode;
        state.visible = true;
        state.bounds = placement.bounds;
        state.content_bounds = placement.bounds;
        state.placement = placement;
        state.scale_factor = 1.0;
        let root_size = placement.bounds.size;
        let host = WindowHost {
            raw,
            attributes: WindowAttributes::default(),
            placement,
            state,
            close_accepted: false,
        };
        self.hosts.insert(id, host);
        self.set_attributes(control, id, &open.options.attributes);
        control.set_root_size(id, root_size, nsh_core::EdgeInsets::default());
        report(
            control,
            id,
            WindowEvent::State(Box::new(self.hosts[&id].state)),
        );
    }

    /// Applies an attribute diff from the app.
    pub(crate) fn set_attributes(
        &mut self,
        control: &EngineControl,
        id: NodeId,
        diff: &WindowAttributes,
    ) {
        let Some(host) = self.hosts.get_mut(&id) else {
            return;
        };
        host.attributes.merge(diff);
        if let Some(title) = diff.title.as_deref() {
            // SAFETY: GUI thread, window live until the root is deleted.
            unsafe { bridge::nsh_qt_window_set_title(host.raw, title.into()) };
        }
        if let Some(resizable) = diff.resizable {
            // SAFETY: GUI thread, window live until the root is deleted.
            unsafe { bridge::nsh_qt_window_set_resizable(host.raw, resizable) };
        }
        if diff.closable.is_some() || diff.close_on_press.is_some() {
            // SAFETY: GUI thread, window live until the root is deleted.
            unsafe {
                bridge::nsh_qt_window_set_close_policy(
                    host.raw,
                    host.attributes.closable.unwrap_or(true),
                    host.attributes.close_on_press.unwrap_or(true),
                )
            };
        }
        let _ = control;
    }

    /// Carries out a window request from the app.
    pub(crate) fn request(&mut self, control: &EngineControl, id: NodeId, request: &WindowRequest) {
        let Some(host) = self.hosts.get_mut(&id) else {
            log::debug!("window request {request:?} for a window that is not open: {id}");
            return;
        };
        // SAFETY: Every call here is on the Qt GUI thread, while the window
        // is live; a request to close leaves it alive until its root goes.
        match request {
            WindowRequest::Show => unsafe { bridge::nsh_qt_window_set_visible(host.raw, true) },
            WindowRequest::Hide => {
                unsafe { bridge::nsh_qt_window_set_visible(host.raw, false) };
                report(
                    control,
                    id,
                    WindowEvent::State(Box::new(hidden_state(host))),
                );
            }
            WindowRequest::Focus => unsafe { bridge::nsh_qt_window_focus(host.raw) },
            WindowRequest::Minimize => unsafe { bridge::nsh_qt_window_minimize(host.raw, true) },
            WindowRequest::Restore => unsafe {
                bridge::nsh_qt_window_minimize(host.raw, false);
                bridge::nsh_qt_window_set_mode(host.raw, host.placement.mode as u8);
            },
            WindowRequest::SetMode(mode) => {
                host.placement.mode = *mode;
                unsafe { bridge::nsh_qt_window_set_mode(host.raw, *mode as u8) };
            }
            WindowRequest::SetBounds(frame) => {
                let bounds = host.placement.bounds;
                let bounds = Bounds::new(
                    point(
                        frame.x.unwrap_or(bounds.origin.x),
                        frame.y.unwrap_or(bounds.origin.y),
                    ),
                    size(
                        frame.width.unwrap_or(bounds.size.width),
                        frame.height.unwrap_or(bounds.size.height),
                    ),
                );
                host.placement.bounds = bounds;
                unsafe { bridge::nsh_qt_window_set_bounds(host.raw, bounds.into()) };
            }
            WindowRequest::SetPlacement(placement) => {
                host.placement = *placement;
                unsafe {
                    bridge::nsh_qt_window_set_bounds(host.raw, placement.bounds.into());
                    bridge::nsh_qt_window_set_mode(host.raw, placement.mode as u8);
                }
            }
            WindowRequest::SetContentSize { width, height } => {
                let content = host.state.content_bounds.size;
                unsafe {
                    bridge::nsh_qt_window_set_content_size(
                        host.raw,
                        width.unwrap_or(content.width).0,
                        height.unwrap_or(content.height).0,
                    )
                };
            }
            WindowRequest::Close => {
                host.close_accepted = true;
                unsafe { bridge::nsh_qt_window_close(host.raw) };
                report(
                    control,
                    id,
                    WindowEvent::Closed {
                        cause: WindowCloseCause::Close,
                    },
                );
            }
            WindowRequest::Center { .. } | WindowRequest::RequestAttention { .. } => {
                log::debug!("window request {request:?} is not supported by Qt Quick yet");
            }
        }
    }

    /// The root went away: close its window with it.
    pub(crate) fn remove(&mut self, id: NodeId) {
        if let Some(host) = self.hosts.remove(&id) {
            // SAFETY: GUI thread, after the engine stopped touching the root.
            unsafe { bridge::nsh_qt_window_delete(host.raw) };
        }
    }

    pub(crate) fn clear(&mut self) {
        for (_, host) in std::mem::take(&mut self.hosts) {
            // SAFETY: GUI thread, before the surface and its context go away.
            unsafe { bridge::nsh_qt_window_delete(host.raw) };
        }
    }
}

fn hidden_state(host: &WindowHost) -> WindowState {
    let mut state = host.state;
    state.visible = false;
    state
}

fn report(control: &EngineControl, id: NodeId, event: WindowEvent) {
    control.dispatch_event(id, EventKind::Window, EventPayload::Window(Box::new(event)));
}

/// The main surface has no window metrics; app windows report through the
/// `window_metrics` callback instead.
extern "C" fn no_metrics(_: *mut c_void, _: SurfaceMetrics) {}

/// The app window's content size and frame changed.
pub(crate) extern "C" fn metrics(
    context: *mut c_void,
    id: NodeId,
    frame: Rect,
    content: Rect,
    scale: f32,
    dark: bool,
    visible: bool,
    focused: bool,
    minimized: bool,
) {
    // SAFETY: Qt calls this on the GUI thread while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    control.set_root_size(
        id,
        size(px(content.width), px(content.height)),
        nsh_core::EdgeInsets::default(),
    );
    let bounds = |r: Rect| {
        Bounds::new(
            Point::new(px(r.x), px(r.y)),
            size(px(r.width), px(r.height)),
        )
    };
    let mut windows = cx.windows.borrow_mut();
    let Some(host) = windows.hosts.get_mut(&id) else {
        return;
    };
    let mut state = WindowState::default();
    state.mode = host.state.mode;
    state.minimized = minimized;
    state.visible = visible && !minimized;
    state.focused = focused;
    state.bounds = bounds(frame);
    state.content_bounds = bounds(content);
    state.placement = host.placement;
    state.scale_factor = scale;
    let _ = dark;
    if state != host.state {
        host.state = state;
        report(&control, id, WindowEvent::State(Box::new(state)));
    }
}

/// The user asked to close the window. `closeOnPress` says whether Qt may
/// close it now; either way the app hears the press or the close.
pub(crate) extern "C" fn closed(context: *mut c_void, id: NodeId, reason: u8) {
    // SAFETY: Qt calls this on the GUI thread while the session is live.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    let reason = if reason == 0 {
        CloseReason::CloseButton
    } else {
        CloseReason::Shortcut
    };
    let mut event = None;
    cx.with_windows(|windows| {
        let Some(host) = windows.hosts.get_mut(&id) else {
            return;
        };
        if host.close_accepted {
            host.close_accepted = false;
            return;
        }
        let closes = host.attributes.closable.unwrap_or(true)
            && host.attributes.close_on_press.unwrap_or(true);
        event = Some(if closes {
            WindowEvent::Closed {
                cause: WindowCloseCause::ClosePress,
            }
        } else {
            WindowEvent::ClosePress { reason }
        });
    });
    if let Some(event) = event {
        report(&control, id, event);
    }
}

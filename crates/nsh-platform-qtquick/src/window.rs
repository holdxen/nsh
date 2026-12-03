//! Windows of the app's own. Each `<Window>` root gets a `QQuickWindow`
//! with its own surface; all surfaces share the engine's mounted views.

use std::{collections::BTreeMap, ffi::c_void, ptr::NonNull};

use nsh_core::{
    EventKind, EventPayload, NodeId,
    desktop::{
        CloseReason, OpenWindow, TitleBarStyle, WindowAttributes, WindowCloseCause, WindowEvent,
        WindowFrameStyle, WindowMode, WindowPlacement, WindowPosition, WindowRequest, WindowState,
    },
    geometry::{Bounds, Edges, Point, Points, point, px, size},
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
    /// The window that owns this one, if any.
    parent: Option<NodeId>,
    /// The area the app may draw its own title bar in.
    title_bar: Edges<Points>,
}

/// The app's windows, keyed by their root node. GUI-thread owned.
#[derive(Default)]
pub(crate) struct Windows {
    hosts: BTreeMap<NodeId, WindowHost>,
}

impl Windows {
    /// The surface showing the window whose root is `root`.
    #[cfg(feature = "dev")]
    pub(crate) fn surface_of(&self, root: NodeId) -> Option<Surface> {
        let host = self.hosts.get(&root)?;
        // SAFETY: The window is live until its root is deleted.
        NonNull::new(unsafe { bridge::nsh_qt_window_surface(host.raw) })
            .and_then(|ptr| Surface::from_raw(ptr.as_ptr().cast()))
    }

    /// Resizes the window whose root is `root` to `width` x `height`.
    #[cfg(feature = "dev")]
    pub(crate) fn resize(
        &mut self,
        root: NodeId,
        width: Points,
        height: Points,
    ) -> Result<(), String> {
        let Some(host) = self.hosts.get_mut(&root) else {
            return Err(format!("window {root} is not open"));
        };
        // SAFETY: GUI thread, window live until its root is deleted.
        unsafe {
            bridge::nsh_qt_window_resize(host.raw, width.0.round() as i32, height.0.round() as i32)
        };
        Ok(())
    }

    /// The state of the window whose root is `root`, if it is open.
    #[cfg(feature = "dev")]
    pub(crate) fn state_of(&self, root: NodeId) -> Option<nsh_core::desktop::WindowState> {
        self.hosts.get(&root).map(|host| host.state)
    }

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
            input_changed: crate::app::input_changed,
            input_submit: crate::app::input_submit,
            input_focus: crate::app::input_focus,
            input_composing: crate::app::input_composing,
            input_composition: crate::app::input_composition,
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
        let parent_handle = open
            .parent
            .and_then(|parent| self.hosts.get(&parent).map(|host| host.raw));
        let attributes = open.options.attributes.clone();
        let title_bar = title_bar_edges(&attributes, placement.mode);
        let system_frame = attributes.frame.unwrap_or_default() != WindowFrameStyle::None
            && attributes
                .title_bar
                .map(|bar| bar.style)
                .unwrap_or_default()
                != TitleBarStyle::Hidden;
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
            parent: open.parent,
            title_bar,
        };
        self.hosts.insert(id, host);
        // SAFETY: GUI thread, both windows live until their roots go away.
        unsafe {
            bridge::nsh_qt_window_set_transient(
                raw,
                parent_handle,
                open.options.modal && parent_handle.is_some(),
            );
            bridge::nsh_qt_window_set_frame(raw, system_frame);
        }
        self.set_attributes(control, id, &attributes);
        report(control, id, WindowEvent::TitleBar(title_bar));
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
        let (raw, title, resizable, policy, frame, bar) = {
            let Some(host) = self.hosts.get_mut(&id) else {
                return;
            };
            host.attributes.merge(diff);
            let bar = title_bar_edges(&host.attributes, host.placement.mode);
            let bar_changed = bar != host.title_bar;
            host.title_bar = bar;
            (
                host.raw,
                diff.title.as_deref().map(str::to_owned),
                diff.resizable,
                (diff.closable.is_some() || diff.close_on_press.is_some()).then(|| {
                    (
                        host.attributes.closable.unwrap_or(true),
                        host.attributes.close_on_press.unwrap_or(true),
                    )
                }),
                diff.frame.map(|frame| {
                    frame != WindowFrameStyle::None
                        && host
                            .attributes
                            .title_bar
                            .map(|bar| bar.style)
                            .unwrap_or_default()
                            != TitleBarStyle::Hidden
                }),
                bar_changed.then_some(bar),
            )
        };
        // SAFETY: GUI thread, window live until the root is deleted.
        unsafe {
            if let Some(title) = &title {
                bridge::nsh_qt_window_set_title(raw, title.as_str().into());
            }
            if let Some(resizable) = resizable {
                bridge::nsh_qt_window_set_resizable(raw, resizable);
            }
            if let Some((closable, close_on_press)) = policy {
                bridge::nsh_qt_window_set_close_policy(raw, closable, close_on_press);
            }
            if let Some(system_frame) = frame {
                bridge::nsh_qt_window_set_frame(raw, system_frame);
            }
        }
        if let Some(bar) = bar {
            report(control, id, WindowEvent::TitleBar(bar));
        }
    }

    /// Carries out a window request from the app.
    pub(crate) fn request(&mut self, control: &EngineControl, id: NodeId, request: &WindowRequest) {
        let Some(host) = self.hosts.get_mut(&id) else {
            log::debug!("window request {request:?} for a window that is not open: {id}");
            return;
        };
        let mut closed_parent = false;
        let mut bar_event = None;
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
                let bar = title_bar_edges(&host.attributes, *mode);
                if bar != host.title_bar {
                    host.title_bar = bar;
                    bar_event = Some(bar);
                }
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
                closed_parent = true;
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
            WindowRequest::Center { display } => {
                let display = display
                    .map(|display| i32::try_from(display.0).unwrap_or(i32::MAX))
                    .unwrap_or(-1);
                unsafe { bridge::nsh_qt_window_center(host.raw, display) };
            }
            WindowRequest::RequestAttention { critical } => {
                unsafe { bridge::nsh_qt_window_attention(host.raw, *critical) };
            }
        }
        if let Some(bar) = bar_event {
            report(control, id, WindowEvent::TitleBar(bar));
        }
        if closed_parent {
            self.close_descendants(control, id);
        }
    }

    /// Closes the windows this one owns, as their parent closing does.
    pub(crate) fn close_descendants(&mut self, control: &EngineControl, parent: NodeId) {
        let children: Vec<_> = self
            .hosts
            .iter_mut()
            .filter(|(_, host)| host.parent == Some(parent))
            .map(|(&id, host)| {
                host.close_accepted = true;
                (id, host.raw)
            })
            .collect();
        for (id, raw) in children {
            // SAFETY: GUI thread, windows live until their roots go away.
            unsafe { bridge::nsh_qt_window_close(raw) };
            report(
                control,
                id,
                WindowEvent::Closed {
                    cause: WindowCloseCause::ParentClose,
                },
            );
        }
    }

    /// The root went away: close its window with it.
    pub(crate) fn remove(&mut self, control: &EngineControl, id: NodeId) {
        self.close_descendants(control, id);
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

/// The area the app may draw its own title bar in. Qt draws no native
/// controls in a frameless window, so only the top strip is reserved on
/// non-macOS platforms; on macOS the traffic lights live at its left.
fn title_bar_edges(attributes: &WindowAttributes, mode: WindowMode) -> Edges<Points> {
    if mode == WindowMode::FullScreen
        || attributes
            .title_bar
            .map(|bar| bar.style)
            .unwrap_or_default()
            != TitleBarStyle::Hidden
    {
        return Edges::all(Points(0.0));
    }
    let bar = attributes.title_bar.unwrap_or_default();
    let controls = if cfg!(target_os = "macos") {
        px(72.0)
    } else {
        Points(0.0)
    };
    let offset = bar.controls_offset.unwrap_or_default();
    Edges {
        top: bar.height.unwrap_or(px(46.0)).max(offset.y + px(20.0)),
        right: controls,
        bottom: Points(0.0),
        left: offset.x + controls,
    }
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
        let closes = matches!(
            event,
            WindowEvent::Closed {
                cause: WindowCloseCause::ClosePress,
            }
        );
        report(&control, id, event);
        if closes {
            cx.with_windows(|windows| windows.close_descendants(&control, id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_title_bar_reports_its_area() {
        let mut attributes = WindowAttributes::default();
        assert_eq!(
            title_bar_edges(&attributes, WindowMode::Normal),
            Edges::all(Points(0.0))
        );

        let mut bar = nsh_core::desktop::TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(46.0));
        bar.controls_offset = Some(Point::new(px(18.0), px(8.0)));
        attributes.title_bar = Some(bar);

        let edges = title_bar_edges(&attributes, WindowMode::Normal);
        assert_eq!(edges.top, px(46.0));
        assert_eq!(
            edges.left,
            px(18.0)
                + if cfg!(target_os = "macos") {
                    px(72.0)
                } else {
                    Points(0.0)
                }
        );
        assert_eq!(edges.bottom, Points(0.0));
        assert_eq!(
            title_bar_edges(&attributes, WindowMode::FullScreen),
            Edges::all(Points(0.0))
        );
    }
}

//! Lowers each ordered mount batch to one call into Qt Quick.

use std::{ffi::c_void, sync::Arc};

use nsh_core::{
    BorderStyle, Command, EdgeInsets, Effects, EventKind, EventMask, EventPayload, GradientKind,
    MountBatch, MountItem, NodeId, PayloadValue, PointerEvents, PressEvent, ViewKind,
    canvas::{CanvasGradient, GradientShape},
    geometry::{Bounds, Point, Points, Size, point, px},
    input::{self, Press},
    keymap::Modifiers,
    tailwind::state::{FOCUSED, PRESSED},
};
use nsh_engine::EngineControl;

use crate::{
    app::{Session, Work},
    bridge::{
        self, Decoration, GradientLayer, GradientStop, Hit, MountKind as Kind, MountOp,
        PointerEvent, Rect, Surface, Transform, VisualStyle,
    },
    scroll::{self, Host, ScrollView},
    text::Paint,
};

#[derive(Default)]
struct Interaction {
    events: EventMask,
    hit_slop: EdgeInsets,
    disabled: bool,
    tracks_pressed: bool,
    tracks_focus: bool,
    focusable: Option<bool>,
    input: bool,
    key_capture: nsh_core::KeyCapture,
    canvas: bool,
    parent: NodeId,
    origin: nsh_core::Point<nsh_core::Points>,
    size: Size<Points>,
    gradients: Option<Arc<Effects>>,
    image: crate::image::ImageState,
    /// Its scroll state, once it scrolls.
    scroll: Option<std::rc::Rc<ScrollView>>,
    /// Where its children go: (x, y) in its coordinates.
    children: (f32, f32),
}

#[derive(Default)]
pub(crate) struct Mounter {
    ops: Vec<MountOp>,
    styles: Vec<VisualStyle>,
    transforms: Vec<Transform>,
    layers: Vec<GradientLayer>,
    stops: Vec<GradientStop>,
    interactions: Vec<Interaction>,
    press: Option<Press<NodeId>>,
    scale: f32,
    /// The scroll views whose children moved: the surface places them.
    moved: Vec<(NodeId, f32, f32)>,
    /// The view with the keyboard focus.
    focused: NodeId,
    /// Mount order of views that may be Tab stops.
    focus_order: Vec<NodeId>,
    /// Roots of open modal scenes; Tab stays in the topmost one.
    modals: Vec<NodeId>,
    /// The roots of the app's windows of its own (`<Window>`, `Window.open`)
    /// that are open. They share the surface, so each fills it.
    windows: Vec<NodeId>,
    /// What `SetMenu` gave us, kept so new labels can rebuild the native bar.
    app_menu_items: Option<Arc<[nsh_core::desktop::MenuItem]>>,
    menu_labels: nsh_core::desktop::MenuLabels,
}

impl Mounter {
    /// The keyboard focus moved to `id` (0: none): the views that tracked
    /// `FOCUSED` are told, so `:focus` styles follow it.
    pub(crate) fn focus_changed(&mut self, control: &EngineControl, id: NodeId) {
        let old = std::mem::replace(&mut self.focused, id);
        if old != 0 && old != id && self.tracks_focus(old) {
            control.set_states(old, 0);
        }
        if id != 0 && self.tracks_focus(id) {
            control.set_states(id, FOCUSED);
        }
    }

    /// Whether `id` asks for its focus to be reported (`TrackStates`).
    pub(crate) fn tracks_focus(&self, id: NodeId) -> bool {
        self.interactions
            .get(id as usize)
            .is_some_and(|item| item.tracks_focus)
    }

    /// Whether `id` is inside the focus scope (the topmost open modal,
    /// or the root view when none is open).
    fn in_scope(&self, id: NodeId, scope: NodeId) -> bool {
        let mut at = id;
        loop {
            if at == scope {
                return true;
            }
            if at == nsh_core::ROOT_ID {
                return false;
            }
            let Some(parent) = self.interactions.get(at as usize).map(|item| item.parent) else {
                return false;
            };
            if parent == 0 {
                return false;
            }
            at = parent;
        }
    }

    /// Whether `id` is a stop of the keyboard focus chain.
    fn focus_stop(&self, id: NodeId) -> Option<NodeId> {
        let item = self.interactions.get(id as usize)?;
        let takes_press = item.events.contains(EventKind::Press);
        (!item.disabled && (item.input || item.focusable.unwrap_or(takes_press))).then_some(id)
    }

    /// Whether the focused view's mounted props consume this Tab themselves.
    pub(crate) fn captures_tab(&self, id: NodeId, shift: bool) -> bool {
        let Some(item) = self.interactions.get(id as usize) else {
            return false;
        };
        let stroke = nsh_core::keymap::Keystroke {
            key: nsh_core::keymap::Key::Tab,
            modifiers: nsh_core::keymap::Modifiers {
                shift,
                ..Default::default()
            },
        };
        item.key_capture.captures_key(Some(&stroke))
    }

    /// Scrolls the ancestors so `id` is in view after a keyboard focus move.
    pub(crate) fn reveal_focus(&mut self, id: NodeId, session: &Session) {
        let mut at = id;
        let mut offset = point(Points(0.0), Points(0.0));
        let len = self.interaction(id).size;
        let mut guard = 0;
        while at != nsh_core::ROOT_ID && guard < 256 {
            guard += 1;
            let item = &self.interactions[at as usize];
            offset += item.origin;
            let parent = item.parent;
            let scroll = item.scroll.clone();
            let size = item.size;
            let events = item.events;
            if let Some(view) = scroll {
                let horizontal = view.state.borrow().horizontal;
                let (start, along) = if horizontal {
                    (offset.x, len.width)
                } else {
                    (offset.y, len.height)
                };
                let host = Host {
                    id: at,
                    size,
                    view: &view,
                    events,
                    session,
                };
                let dim = if horizontal { size.width } else { size.height };
                let delta = if start < Points(0.0) {
                    start
                } else if start + along > dim {
                    start + along - dim
                } else {
                    Points(0.0)
                };
                if delta != Points(0.0) {
                    scroll::by(
                        &host,
                        if horizontal { delta.0 } else { 0.0 },
                        if horizontal { 0.0 } else { delta.0 },
                    );
                }
                if horizontal {
                    offset.x += delta;
                } else {
                    offset.y += delta;
                }
                self.move_children(at);
            }
            if parent == 0 {
                break;
            }
            at = parent;
        }
        if let Some(surface) = session.surface() {
            self.flush_moved(surface);
        }
    }

    /// The next (or previous) Tab stop, wrapping around.
    pub(crate) fn focus_next(&self, backward: bool) -> Option<NodeId> {
        let scope = self
            .modals
            .iter()
            .copied()
            .rev()
            .find(|id| self.interactions.get(*id as usize).is_some())
            .unwrap_or(nsh_core::ROOT_ID);
        let stops: Vec<_> = self
            .focus_order
            .iter()
            .filter(|&&id| self.in_scope(id, scope))
            .filter_map(|&id| self.focus_stop(id))
            .collect();
        if stops.is_empty() {
            return None;
        }
        let at = stops.iter().position(|&id| id == self.focused);
        let next = match at {
            Some(index) if backward => (index + stops.len() - 1) % stops.len(),
            Some(index) => (index + 1) % stops.len(),
            None if backward => stops.len() - 1,
            None => 0,
        };
        Some(stops[next])
    }

    /// Places a scroll view's children at its offset: the surface shifts
    /// them by `(dx, dy)` from where their frames put them.
    fn move_children(&mut self, id: NodeId) {
        let Some(view) = self.interactions[id as usize].scroll.clone() else {
            return;
        };
        let offset = view.offset.get();
        let children = (-offset.x.0, -offset.y.0);
        let item = &mut self.interactions[id as usize];
        if item.children == children {
            return;
        }
        item.children = children;
        self.moved.push((id, children.0, children.1));
    }

    /// Picks up offsets changed by a core scroll animation.
    pub(crate) fn sync_scrolls(&mut self) {
        for id in 0..self.interactions.len() {
            if self.interactions[id].scroll.is_some() {
                self.move_children(id as NodeId);
            }
        }
    }

    /// Sends the pending child offsets to Qt.
    pub(crate) fn flush_moved(&mut self, surface: Surface) {
        if self.moved.is_empty() {
            return;
        }
        let ops: Vec<_> = self
            .moved
            .drain(..)
            .map(|(id, dx, dy)| MountOp {
                rect: Rect {
                    x: dx,
                    y: dy,
                    width: 0.0,
                    height: 0.0,
                },
                ..MountOp::new(Kind::Scroll, id)
            })
            .collect();
        surface.apply(&ops, &[], &[], &[], &[]);
    }

    fn interaction(&mut self, id: NodeId) -> &mut Interaction {
        let index = id as usize;
        if index >= self.interactions.len() {
            self.interactions
                .resize_with(index + 1, Interaction::default);
        }
        &mut self.interactions[index]
    }

    /// Rebuilds the native application menu with the core's standard menus
    /// and the labels it translated for the app's language.
    fn build_app_menu(
        &mut self,
        surface: Surface,
        session: &Session,
        items: &[nsh_core::desktop::MenuItem],
    ) {
        use nsh_core::desktop::{MenuItem, MenuLabels};

        fn titled(items: &[MenuItem], labels: &MenuLabels) -> Vec<MenuItem> {
            fn fill(items: &mut [MenuItem], labels: &MenuLabels) {
                for item in items {
                    match item {
                        MenuItem::Action(action) => {
                            if let Some(role) = action.role
                                && action.label.is_empty()
                            {
                                action.label = labels.label(role).replace("%{app}", "Native Shell");
                            }
                        }
                        MenuItem::Submenu { items, .. } => fill(items, labels),
                        MenuItem::Separator => {}
                    }
                }
            }
            let mut bar = nsh_core::desktop::menu_bar(items, true);
            labels.title_menus(&mut bar);
            fill(&mut bar, labels);
            bar
        }

        let bar = titled(items, &self.menu_labels);
        let mut data = MenuData {
            wires: Vec::new(),
            labels: Vec::new(),
        };
        flatten_menu(&bar, -1, &mut data.wires, &mut data.labels);
        let context = SessionContext(session as *const Session as usize);
        // The mounter runs on Qt's GUI thread, so the bar exists for any
        // selection the user makes in the same turn.
        unsafe {
            bridge::nsh_qt_set_app_menu(
                surface,
                context.0 as *mut c_void,
                data.wires.as_ptr(),
                data.wires.len(),
                crate::app::menu_bar_selected,
            )
        };
    }

    /// A command for the main window belongs to the host; a window of the
    /// app's own gets its own Qt window.
    fn command(
        &mut self,
        surface: Surface,
        control: &EngineControl,
        session: &Session,
        id: NodeId,
        command: &Command,
    ) {
        match command {
            Command::Focus => {
                if let Some(node) = self.focus_stop(id) {
                    surface.post(Work::Gui(Box::new(move || unsafe {
                        bridge::nsh_qt_set_focus(surface, node)
                    })));
                }
                return;
            }
            Command::Blur => {
                surface.post(Work::Gui(Box::new(move || unsafe {
                    bridge::nsh_qt_set_focus(surface, 0)
                })));
                return;
            }
            Command::SelectAll => {
                surface.post(Work::Gui(Box::new(move || unsafe {
                    bridge::nsh_qt_input_select_all(surface, id)
                })));
                return;
            }
            Command::InsertText(text) => {
                let text = text.clone();
                surface.post(Work::Gui(Box::new(move || unsafe {
                    bridge::nsh_qt_input_insert_text(surface, id, text.as_str().into())
                })));
                return;
            }
            Command::Notification(notification) => {
                crate::notifications::command(surface, control, session, notification);
                return;
            }
            _ => {}
        }
        let Command::Desktop(desktop) = command else {
            return;
        };
        use nsh_core::desktop::DesktopCommand;
        if let DesktopCommand::PopupMenu { items, at } = &**desktop {
            let mut data = MenuData {
                wires: Vec::new(),
                labels: Vec::new(),
            };
            flatten_menu(items, -1, &mut data.wires, &mut data.labels);
            let origin = at.unwrap_or_else(|| point(px(0.0), px(0.0)));
            let x = origin.x.0;
            let y = origin.y.0;
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_popup_menu(
                    surface,
                    data.wires.as_ptr(),
                    data.wires.len(),
                    x,
                    y,
                    crate::app::menu_selected,
                )
            })));
            return;
        }
        if let DesktopCommand::PerformMenuRole(role) = &**desktop {
            perform_role(surface, control, *role);
            return;
        }
        if let DesktopCommand::SetMenu(items) = &**desktop {
            self.app_menu_items = items.clone();
            let items = items.as_deref().unwrap_or_default();
            self.build_app_menu(surface, session, items);
            return;
        }
        if let DesktopCommand::SetMenuLabels(labels) = &**desktop {
            self.menu_labels = (**labels).clone();
            if let Some(items) = self.app_menu_items.clone() {
                self.build_app_menu(surface, session, &items);
            }
            return;
        }
        match &**desktop {
            DesktopCommand::SetTray(tray) => {
                let mut data = MenuData {
                    wires: Vec::new(),
                    labels: Vec::new(),
                };
                let (icon, tooltip, click) = tray.as_ref().map_or_else(
                    || (String::new(), String::new(), 0),
                    |tray| {
                        flatten_menu(&tray.menu, -1, &mut data.wires, &mut data.labels);
                        (
                            tray.icon
                                .as_ref()
                                .map_or(String::new(), |icon| icon.uri.to_string()),
                            tray.tooltip.clone(),
                            tray.click,
                        )
                    },
                );
                let context = SessionContext(session as *const Session as usize);
                surface.post(Work::Gui(Box::new(move || unsafe {
                    bridge::nsh_qt_set_tray(
                        surface,
                        context.0 as *mut c_void,
                        icon.as_str().into(),
                        tooltip.as_str().into(),
                        click,
                        data.wires.as_ptr(),
                        data.wires.len(),
                        crate::app::tray_clicked,
                    )
                })));
            }
            DesktopCommand::OpenWindow(open) => {
                if !self.windows.contains(&id) {
                    self.windows.push(id);
                }
                session.with_windows(|windows| {
                    windows.open(control, session, surface, id, open);
                });
            }
            DesktopCommand::SetAttributes(attributes) => {
                session.with_windows(|windows| windows.set_attributes(control, id, attributes));
            }
            DesktopCommand::Request(request) => {
                session.with_windows(|windows| windows.request(control, id, request));
            }
            _ => {}
        }
    }

    pub(crate) fn apply(
        &mut self,
        surface: Surface,
        control: &EngineControl,
        batch: &MountBatch,
        session: &crate::app::Session,
    ) {
        self.scale = session.scale();
        // Canvas items are created after the Create ops they belong to are
        // applied to the C++ node table.
        let mut canvases = Vec::new();
        for item in &batch.items {
            let op = match item {
                MountItem::Create { id, kind } => {
                    self.interaction(*id).parent = 0;
                    if *kind == ViewKind::Modal && !self.modals.contains(id) {
                        self.modals.push(*id);
                    }
                    if *id != nsh_core::ROOT_ID && !self.focus_order.contains(id) {
                        self.focus_order.push(*id);
                    }
                    *self.interaction(*id) = Interaction::default();
                    let kind = if matches!(kind, ViewKind::Text) {
                        Kind::Text
                    } else {
                        Kind::View
                    };
                    MountOp::new(kind, *id)
                }
                MountItem::Insert {
                    parent,
                    child,
                    before,
                } => {
                    self.interaction(*child).parent = *parent;
                    MountOp {
                        parent: *parent,
                        before: before.unwrap_or(0),
                        ..MountOp::new(Kind::Insert, *child)
                    }
                }
                MountItem::Remove { id } => MountOp::new(Kind::Remove, *id),
                MountItem::Delete { id } => {
                    *self.interaction(*id) = Interaction::default();
                    self.windows.retain(|window| window != id);
                    self.focus_order.retain(|stop| stop != id);
                    self.modals.retain(|modal| modal != id);
                    session.with_windows(|windows| windows.remove(control, *id));
                    MountOp::new(Kind::Delete, *id)
                }
                MountItem::Frame { id, frame } => {
                    // The surface's own root is the platform's to size, not
                    // the core's.
                    if *id == nsh_core::ROOT_ID {
                        continue;
                    }
                    let scale = self.scale;
                    self.interaction(*id).origin = frame.origin;
                    let size_changed = self.interaction(*id).size != frame.size;
                    self.interaction(*id).size = frame.size;
                    if size_changed && self.interaction(*id).gradients.is_some() {
                        self.update_gradients(*id);
                    }
                    let item = self.interaction(*id);
                    if size_changed && item.canvas {
                        unsafe {
                            bridge::nsh_qt_canvas_resize(
                                surface,
                                *id,
                                frame.size.width.0,
                                frame.size.height.0,
                            )
                        };
                    }
                    if size_changed && item.image.has_source() {
                        item.image.resize(frame.size, scale);
                        if let Some((request, generation)) =
                            item.image.request(&session.image_context(true))
                        {
                            let post = session.poster();
                            let id = *id;
                            item.image.ticket = Some(crate::image::start(request, move |result| {
                                post(crate::image::Loaded {
                                    id,
                                    generation,
                                    placeholder: false,
                                    result,
                                })
                            }));
                        }
                    }
                    if let Some((request, generation)) =
                        item.image.placeholder_request(&session.image_context(true))
                    {
                        let post = session.poster();
                        let id = *id;
                        item.image.placeholder_ticket =
                            Some(crate::image::start(request, move |result| {
                                post(crate::image::Loaded {
                                    id,
                                    generation,
                                    placeholder: true,
                                    result,
                                })
                            }));
                    }
                    if let Some((picture, bounds)) = item.image.shown() {
                        let pixels = picture.pixels();
                        let _ = surface.image(
                            *id,
                            pixels.rgba.as_ptr(),
                            (pixels.width, pixels.height),
                            bounds,
                        );
                    }
                    MountOp {
                        rect: (*frame).into(),
                        ..MountOp::new(Kind::Frame, *id)
                    }
                }
                MountItem::Overflow { id, extent } => MountOp {
                    flags: u8::from(extent.is_some()),
                    rect: extent.map(Rect::from).unwrap_or_default(),
                    ..MountOp::new(Kind::Overflow, *id)
                },
                MountItem::ViewStyle { id, style } => {
                    let gradients = style.effects.as_ref().filter(|effects| {
                        effects
                            .background_images
                            .iter()
                            .any(|gradient| is_linear(gradient.kind))
                    });
                    let item = self.interaction(*id);
                    if item.gradients.as_ref().map(|e| &e.background_images)
                        != gradients.map(|e| &e.background_images)
                    {
                        item.gradients = gradients.cloned();
                        self.update_gradients(*id);
                    }
                    let index = self.styles.len() as u32;
                    let transform = Transform::from_style(style).map_or(0, |transform| {
                        self.transforms.push(transform);
                        self.transforms.len() as u32
                    });
                    let decoration = Decoration {
                        background: style.background_color.0,
                        radii: style
                            .corner_radius
                            .to_array()
                            .map(|radius| radius.unwrap_or(style.border_radius).0),
                        widths: style.borders.widths.to_array().map(|width| width.0),
                        colors: match style.borders.style {
                            BorderStyle::Solid => style.borders.colors.map(|color| color.0),
                            _ => [0; 4],
                        },
                    };
                    self.styles.push(VisualStyle {
                        decoration,
                        transform,
                    });
                    MountOp {
                        style: index,
                        opacity: style.opacity,
                        flags: u8::from(style.overflow_hidden) | (u8::from(style.hidden) << 1),
                        ..MountOp::new(Kind::Style, *id)
                    }
                }
                MountItem::Image {
                    id,
                    source,
                    resize_mode,
                    options,
                } => {
                    let scale = self.scale;
                    let item = self.interaction(*id);
                    let size = item.size;
                    item.image.mount(
                        *id,
                        source.clone(),
                        options.placeholder.clone(),
                        *resize_mode,
                        options.position,
                        size,
                        scale,
                    );
                    if let Some((request, generation)) =
                        item.image.request(&session.image_context(true))
                    {
                        let post = session.poster();
                        let id = *id;
                        item.image.ticket = Some(crate::image::start(request, move |result| {
                            post(crate::image::Loaded {
                                id,
                                generation,
                                placeholder: false,
                                result,
                            })
                        }));
                    }
                    if let Some((request, generation)) =
                        item.image.placeholder_request(&session.image_context(true))
                    {
                        let post = session.poster();
                        let id = *id;
                        item.image.placeholder_ticket =
                            Some(crate::image::start(request, move |result| {
                                post(crate::image::Loaded {
                                    id,
                                    generation,
                                    placeholder: true,
                                    result,
                                })
                            }));
                    }
                    MountOp::new(Kind::Image, *id)
                }
                MountItem::ScrollConfig {
                    id,
                    horizontal,
                    scrollbar_visible,
                    mirrored,
                    ..
                } => {
                    let view = self
                        .interaction(*id)
                        .scroll
                        .clone()
                        .unwrap_or_else(|| std::rc::Rc::new(ScrollView::default()));
                    self.interaction(*id).scroll = Some(view.clone());
                    let item = &self.interactions[*id as usize];
                    let host = Host {
                        id: *id,
                        size: item.size,
                        view: &view,
                        events: item.events,
                        session,
                    };
                    scroll::config(&host, *horizontal, *scrollbar_visible, *mirrored);
                    self.move_children(*id);
                    MountOp::new(Kind::Scroll, *id)
                }
                MountItem::ScrollContent { id, size } => {
                    if let Some(view) = self.interaction(*id).scroll.clone() {
                        let item = &self.interactions[*id as usize];
                        let host = Host {
                            id: *id,
                            size: item.size,
                            view: &view,
                            events: item.events,
                            session,
                        };
                        scroll::content(&host, *size);
                        self.move_children(*id);
                    }
                    MountOp::new(Kind::Scroll, *id)
                }
                MountItem::ScrollBy { id, dx, dy } => {
                    if let Some(view) = self.interaction(*id).scroll.clone() {
                        let item = &self.interactions[*id as usize];
                        let host = Host {
                            id: *id,
                            size: item.size,
                            view: &view,
                            events: item.events,
                            session,
                        };
                        scroll::by(&host, dx.0, dy.0);
                        self.move_children(*id);
                    }
                    MountOp::new(Kind::Scroll, *id)
                }
                MountItem::Text {
                    id,
                    layout,
                    content,
                    ..
                } => MountOp {
                    paint: layout
                        .downcast::<Paint>()
                        .map_or(std::ptr::null(), Paint::as_ptr),
                    rect: (*content).into(),
                    ..MountOp::new(Kind::Content, *id)
                },
                MountItem::Events { id, events } => {
                    self.interaction(*id).events = *events;
                    self.interaction(*id).image.events = *events;
                    continue;
                }
                MountItem::TrackStates { id, states } => {
                    let item = self.interaction(*id);
                    item.tracks_pressed = states & PRESSED != 0;
                    item.tracks_focus = *states != 0;
                    continue;
                }
                MountItem::Input { id, config } => {
                    self.interaction(*id).input = true;
                    let mut flags = 0;
                    if config.editable {
                        flags |= 1;
                    }
                    if config.secure {
                        flags |= 2;
                    }
                    if config.multiline {
                        flags |= 4;
                    }
                    MountOp {
                        flags,
                        style: config.max_length.unwrap_or(0),
                        ..MountOp::new(Kind::Input, *id)
                    }
                }
                MountItem::InputValue { id, text, count } => {
                    unsafe {
                        bridge::nsh_qt_input_value(surface, *id, text.as_str().into(), *count)
                    };
                    continue;
                }
                MountItem::InputContent { id, content } => {
                    unsafe { bridge::nsh_qt_input_content(surface, *id, (*content).into()) };
                    continue;
                }
                MountItem::Canvas { id, drawing } => {
                    let item = self.interaction(*id);
                    item.canvas = true;
                    let script = crate::canvas::script(drawing);
                    canvases.push((*id, script));
                    continue;
                }
                MountItem::Appearance { appearance } => {
                    session.set_appearance(control, *appearance);
                    continue;
                }
                MountItem::Command { id, command } => {
                    self.command(surface, control, session, *id, command);
                    continue;
                }
                MountItem::ViewProps { id, props } => {
                    let cx = self.interaction(*id);
                    cx.disabled = props.accessibility.state.disabled;
                    cx.focusable = props.focusable;
                    cx.key_capture = props.key_capture.clone();
                    cx.hit_slop = props.hit_slop;
                    let flags = match props.pointer_events {
                        PointerEvents::None => 1,
                        PointerEvents::BoxNone => 2,
                        PointerEvents::BoxOnly => 3,
                        PointerEvents::Auto => 0,
                    };
                    MountOp {
                        flags,
                        rect: Rect {
                            x: props.hit_slop.left.0,
                            y: props.hit_slop.top.0,
                            width: props.hit_slop.right.0,
                            height: props.hit_slop.bottom.0,
                        },
                        ..MountOp::new(Kind::Pointer, *id)
                    }
                }
                _ => continue,
            };
            self.ops.push(op);
        }
        for (id, dx, dy) in self.moved.drain(..) {
            self.ops.push(MountOp {
                rect: Rect {
                    x: dx,
                    y: dy,
                    width: 0.0,
                    height: 0.0,
                },
                ..MountOp::new(Kind::Scroll, id)
            });
        }
        let cancelled = !self.ops.is_empty()
            && surface.apply(
                &self.ops,
                &self.styles,
                &self.transforms,
                &self.layers,
                &self.stops,
            );
        self.ops.clear();
        self.styles.clear();
        self.transforms.clear();
        self.layers.clear();
        self.stops.clear();
        for (id, script) in canvases {
            // Node creation and this batch's Frame are both applied now, so
            // the interaction holds the canvas's final size.
            let size = self.interaction(id).size;
            unsafe {
                bridge::nsh_qt_set_canvas(
                    surface,
                    id,
                    script.as_str().into(),
                    size.width.0,
                    size.height.0,
                )
            };
        }
        if cancelled
            || self
                .press
                .as_ref()
                .is_some_and(|press| self.interactions[press.node as usize].disabled)
        {
            self.cancel_press(control);
        }
    }

    fn update_gradients(&mut self, id: NodeId) {
        let item = &self.interactions[id as usize];
        let first = self.layers.len();
        if let Some(effects) = &item.gradients
            && item.size.width > Points::ZERO
            && item.size.height > Points::ZERO
        {
            let area = Bounds::new(Point::default(), item.size);
            for css in &effects.background_images {
                let Some(gradient) = CanvasGradient::from_css(css, area) else {
                    continue;
                };
                if gradient.stops.is_empty() {
                    continue;
                }
                let (kind, x1, y1, x2, y2, r0, r1) = match gradient.shape {
                    GradientShape::Linear { start, end } => {
                        (0, start.x.0, start.y.0, end.x.0, end.y.0, 0.0, 0.0)
                    }
                    GradientShape::Radial {
                        start,
                        start_radius,
                        end,
                        end_radius,
                    } => (
                        1,
                        start.x.0,
                        start.y.0,
                        end.x.0,
                        end.y.0,
                        start_radius.0,
                        end_radius.0,
                    ),
                    GradientShape::Conic {
                        start_angle,
                        center,
                    } => (
                        2,
                        center.x.0,
                        center.y.0,
                        start_angle.to_degrees(),
                        0.0,
                        0.0,
                        0.0,
                    ),
                };
                self.layers.push(GradientLayer {
                    x1,
                    y1,
                    x2,
                    y2,
                    r0,
                    r1,
                    kind,
                    first_stop: self.stops.len() as u32,
                    stop_count: gradient.stops.len() as u32,
                });
                self.stops
                    .extend(
                        gradient
                            .stops
                            .into_iter()
                            .map(|(position, color)| GradientStop {
                                position: position.0,
                                color: color.0,
                            }),
                    );
            }
        }
        self.ops.push(MountOp {
            style: first as u32,
            before: (self.layers.len() - first) as u32,
            ..MountOp::new(Kind::Gradients, id)
        });
    }

    fn cancel_press(&mut self, control: &EngineControl) {
        if let Some(press) = self.press.take() {
            self.mark_pressed(control, press.node, false);
        }
    }

    fn mark_pressed(&self, control: &EngineControl, id: NodeId, pressed: bool) {
        if self.interactions[id as usize].tracks_pressed {
            control.set_states(id, if pressed { PRESSED } else { 0 });
        }
    }

    fn pointer(&mut self, control: &EngineControl, event: &PointerEvent, hits: &[Hit]) -> NodeId {
        let page = point(px(event.x), px(event.y));
        match event.phase {
            0 => {
                self.cancel_press(control);
                let candidates = hits.iter().filter_map(|hit| {
                    let interaction = self.interactions.get(hit.id as usize)?;
                    let mut events = interaction.events;
                    events.set(EventKind::LongPress, false);
                    Some((hit.id, hit.id, events, None, interaction.disabled))
                });
                if let Some(mut press) = input::pick_press(candidates, 0) {
                    let id = press.node;
                    let modifiers = Modifiers {
                        shift: event.modifiers & 1 != 0,
                        ctrl: event.modifiers & 2 != 0,
                        alt: event.modifiers & 4 != 0,
                        cmd: event.modifiers & 8 != 0,
                        ..Modifiers::default()
                    };
                    press = press.clicked(modifiers, event.clicks);
                    if let Some(kind) = press.press_in()
                        && let Some(hit) = hits.iter().find(|hit| hit.id == id)
                    {
                        dispatch(control, &press, kind, page, hit);
                    }
                    self.mark_pressed(control, id, true);
                    self.press = Some(press);
                    return id;
                }
            }
            1 | 2 => {
                if let Some(mut press) = self.press.take() {
                    self.mark_pressed(control, press.node, false);
                    if let Some(hit) = hits.first().filter(|hit| hit.id == press.node) {
                        let interaction = &self.interactions[press.node as usize];
                        let fire = event.phase == 1
                            && !interaction.disabled
                            && input::released_inside(
                                point(px(hit.x), px(hit.y)),
                                Size::new(px(hit.width), px(hit.height)),
                                interaction.hit_slop,
                            );
                        for kind in press.press_out(fire) {
                            dispatch(control, &press, kind, page, hit);
                        }
                    }
                }
            }
            _ => {}
        }
        0
    }
}

/// Menu wires borrow their labels; moving both together keeps the borrows
/// valid, and the GUI thread only reads them during the menu call.
/// The session pointer posted to Qt's tray and menu bar callbacks.
struct SessionContext(usize);

// SAFETY: The pointer is only dereferenced on the Qt GUI thread.
unsafe impl Send for SessionContext {}

struct MenuData {
    wires: Vec<bridge::MenuItemWire>,
    labels: Vec<String>,
}

// SAFETY: `labels` owns every byte `wires` points at, and both move together.
unsafe impl Send for MenuData {}

/// Carries out a standard menu role, for a `PerformMenuRole` command or a
/// native menu bar item the user chose.
pub(crate) fn perform_role(
    surface: Surface,
    control: &EngineControl,
    role: nsh_core::desktop::MenuRole,
) {
    use nsh_core::desktop::MenuRole;
    match role {
        MenuRole::HideOthers | MenuRole::ShowAll => {
            log::debug!("menu role {role:?} is macOS-only");
        }
        MenuRole::About => control.dispatch_event(
            nsh_core::ROOT_ID,
            EventKind::Menu,
            EventPayload::Map(vec![("id", PayloadValue::Number(0.0))]),
        ),
        MenuRole::Quit | MenuRole::Close => {
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_window_action(surface, 0)
            })));
        }
        MenuRole::Hide | MenuRole::Minimize => {
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_window_action(surface, 1)
            })));
        }
        MenuRole::Zoom => {
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_window_action(surface, 3)
            })));
        }
        MenuRole::ToggleFullScreen => {
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_window_action(surface, 4)
            })));
        }
        MenuRole::Undo
        | MenuRole::Redo
        | MenuRole::Cut
        | MenuRole::Copy
        | MenuRole::Paste
        | MenuRole::SelectAll => {
            let key = match role {
                MenuRole::Redo => "Z",
                MenuRole::Cut => "x",
                MenuRole::Copy => "c",
                MenuRole::Paste => "v",
                MenuRole::SelectAll => "a",
                _ => "z",
            };
            let modifiers = if cfg!(target_os = "macos") { 8 } else { 2 };
            surface.post(Work::Gui(Box::new(move || unsafe {
                bridge::nsh_qt_key_with_modifiers(surface, key.into(), modifiers, 1);
                bridge::nsh_qt_key_with_modifiers(surface, key.into(), modifiers, 2);
            })));
        }
    }
}

fn role_index(role: Option<nsh_core::desktop::MenuRole>) -> u8 {
    use nsh_core::desktop::MenuRole;
    role.and_then(|role| {
        MenuRole::ALL
            .iter()
            .position(|candidate| *candidate == role)
    })
    .map_or(0, |index| (index + 1) as u8)
}

pub(crate) fn role_from_index(index: u8) -> Option<nsh_core::desktop::MenuRole> {
    (index > 0)
        .then(|| {
            nsh_core::desktop::MenuRole::ALL
                .get(index as usize - 1)
                .copied()
        })
        .flatten()
}

fn flatten_menu(
    items: &[nsh_core::desktop::MenuItem],
    parent: i32,
    wires: &mut Vec<bridge::MenuItemWire>,
    labels: &mut Vec<String>,
) {
    use nsh_core::desktop::MenuItem;
    for item in items {
        match item {
            MenuItem::Separator => wires.push(bridge::MenuItemWire {
                kind: 0,
                flags: 0,
                role: 0,
                reserved: 0,
                parent,
                id: 0,
                label: "".into(),
            }),
            MenuItem::Action(action) => {
                labels.push(action.label.clone());
                let mut flags = 0;
                if action.enabled {
                    flags |= 1;
                }
                if action.checked.unwrap_or(false) {
                    flags |= 2;
                }
                wires.push(bridge::MenuItemWire {
                    kind: 1,
                    flags,
                    role: role_index(action.role),
                    reserved: 0,
                    parent,
                    id: action.id,
                    label: labels.last().unwrap().as_str().into(),
                });
            }
            MenuItem::Submenu {
                label,
                enabled,
                items,
                ..
            } => {
                let index = wires.len() as i32;
                labels.push(label.clone());
                wires.push(bridge::MenuItemWire {
                    kind: 2,
                    flags: u8::from(*enabled),
                    role: 0,
                    reserved: 0,
                    parent,
                    id: 0,
                    label: labels.last().unwrap().as_str().into(),
                });
                flatten_menu(items, index, wires, labels);
            }
        }
    }
}

fn is_linear(kind: GradientKind) -> bool {
    !matches!(
        kind,
        GradientKind::Radial { .. } | GradientKind::Conic { .. }
    )
}

fn dispatch(
    control: &EngineControl,
    press: &Press<NodeId>,
    kind: EventKind,
    page: Point<Points>,
    hit: &Hit,
) {
    control.dispatch_event(
        press.node,
        kind,
        EventPayload::Press(PressEvent {
            position: point(px(hit.x), px(hit.y)),
            page_position: page,
            modifiers: press.modifiers,
            clicks: press.clicks,
        }),
    );
}

pub(crate) extern "C" fn pointer(context: *mut c_void, event: &PointerEvent) -> NodeId {
    // SAFETY: The callback stays on the Qt GUI thread. Qt lends the hit path
    // and the session only for the duration of this callback.
    let cx = unsafe { &*context.cast::<Session>() };
    let hits = if event.hit_count == 0 {
        &[]
    } else {
        // SAFETY: Qt supplies `hit_count` contiguous hits when it is nonzero.
        unsafe { std::slice::from_raw_parts(event.hits, event.hit_count) }
    };
    cx.control().map_or(0, |control| {
        cx.mounter.borrow_mut().pointer(&control, event, hits)
    })
}

impl Mounter {
    /// A wheel notch on a scroll view: the core moves its offset, and the
    /// content follows. Returns the offset to report, when it moved.
    pub(crate) fn wheel(
        &mut self,
        surface: Surface,
        session: &crate::app::Session,
        id: NodeId,
        dx: f32,
        dy: f32,
    ) -> bool {
        let Some(view) = self
            .interactions
            .get(id as usize)
            .and_then(|item| item.scroll.clone())
        else {
            return false;
        };
        let item = &self.interactions[id as usize];
        let host = Host {
            id,
            size: item.size,
            view: &view,
            events: item.events,
            session,
        };
        crate::scroll::notch(&host, nsh_core::geometry::point(px(dx), px(dy)));
        let offset = view.offset.get();
        let item = &mut self.interactions[id as usize];
        let children = (-offset.x.0, -offset.y.0);
        if item.children == children {
            return false;
        }
        item.children = children;
        let op = MountOp {
            rect: Rect {
                x: children.0,
                y: children.1,
                width: 0.0,
                height: 0.0,
            },
            ..MountOp::new(Kind::Scroll, id)
        };
        surface.apply(&[op], &[], &[], &[], &[])
    }

    /// A load of a view's image finished: show the picture where the fit
    /// puts it, and report the load.
    pub(crate) fn image(
        &mut self,
        surface: Surface,
        control: &EngineControl,
        loaded: crate::image::Loaded,
    ) {
        let Some(item) = self.interactions.get_mut(loaded.id as usize) else {
            return;
        };
        let id = item.image.id;
        let events = item.image.events;
        let _ = events;
        match loaded.result {
            Ok((picture, lease)) => {
                if loaded.placeholder {
                    let _ = item
                        .image
                        .accept_placeholder(loaded.generation, picture, lease);
                } else if !item.image.accept(loaded.generation, picture, lease) {
                    return;
                }
                let natural = item.image.natural();
                if let Some((picture, bounds)) = item.image.shown() {
                    let pixels = picture.pixels();
                    let _ = surface.image(
                        id,
                        pixels.rgba.as_ptr(),
                        (pixels.width, pixels.height),
                        bounds,
                    );
                }
                for (kind, payload) in item.image.report(Ok(natural)) {
                    control.dispatch_event(id, kind, payload);
                }
            }
            Err(message) => {
                log::warn!("image failed: {message}");
                for (kind, payload) in item.image.report(Err(&message)) {
                    control.dispatch_event(id, kind, payload);
                }
            }
        }
    }
}

//! Lowers each ordered mount batch to one call into Qt Quick.

use std::ffi::c_void;

use nsh_core::{
    BorderStyle, EdgeInsets, EventKind, EventMask, EventPayload, MountBatch, MountItem, NodeId,
    PointerEvents, PressEvent, ViewKind,
    geometry::{Point, Points, Size, point, px},
    input::{self, Press},
    keymap::Modifiers,
    tailwind::state::PRESSED,
};
use nsh_engine::EngineControl;

use crate::{
    app::Session,
    bridge::{
        Decoration, Hit, MountKind as Kind, MountOp, PointerEvent, Rect, Surface, Transform,
        VisualStyle,
    },
    text::Paint,
};

#[derive(Default)]
struct Interaction {
    events: EventMask,
    hit_slop: EdgeInsets,
    disabled: bool,
    tracks_pressed: bool,
}

#[derive(Default)]
pub(crate) struct Mounter {
    ops: Vec<MountOp>,
    styles: Vec<VisualStyle>,
    transforms: Vec<Transform>,
    interactions: Vec<Interaction>,
    press: Option<Press<NodeId>>,
}

impl Mounter {
    fn interaction(&mut self, id: NodeId) -> &mut Interaction {
        let index = id as usize;
        if index >= self.interactions.len() {
            self.interactions
                .resize_with(index + 1, Interaction::default);
        }
        &mut self.interactions[index]
    }

    pub(crate) fn apply(&mut self, surface: Surface, control: &EngineControl, batch: &MountBatch) {
        for item in &batch.items {
            let op = match item {
                MountItem::Create { id, kind } => {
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
                } => MountOp {
                    parent: *parent,
                    before: before.unwrap_or(0),
                    ..MountOp::new(Kind::Insert, *child)
                },
                MountItem::Remove { id } => MountOp::new(Kind::Remove, *id),
                MountItem::Delete { id } => {
                    *self.interaction(*id) = Interaction::default();
                    MountOp::new(Kind::Delete, *id)
                }
                MountItem::Frame { id, frame } => MountOp {
                    rect: (*frame).into(),
                    ..MountOp::new(Kind::Frame, *id)
                },
                MountItem::Overflow { id, extent } => MountOp {
                    flags: u8::from(extent.is_some()),
                    rect: extent.map(Rect::from).unwrap_or_default(),
                    ..MountOp::new(Kind::Overflow, *id)
                },
                MountItem::ViewStyle { id, style } => {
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
                    continue;
                }
                MountItem::TrackStates { id, states } => {
                    self.interaction(*id).tracks_pressed = states & PRESSED != 0;
                    continue;
                }
                MountItem::ViewProps { id, props } => {
                    let cx = self.interaction(*id);
                    cx.disabled = props.accessibility.state.disabled;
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
        let cancelled =
            !self.ops.is_empty() && surface.apply(&self.ops, &self.styles, &self.transforms);
        self.ops.clear();
        self.styles.clear();
        self.transforms.clear();
        if cancelled
            || self
                .press
                .as_ref()
                .is_some_and(|press| self.interactions[press.node as usize].disabled)
        {
            self.cancel_press(control);
        }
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

//! System notifications through Qt's tray icon.

use std::ffi::c_void;

use nsh_core::{
    EventKind, EventPayload, PayloadValue, ROOT_ID,
    notifications::{NotificationCommand, NotificationEvent, NotificationPermission},
};
use nsh_engine::EngineControl;

use crate::{
    app::Session,
    bridge::{self, Bytes, Surface},
};

#[derive(Default)]
pub(crate) struct State {
    /// Presses that arrived before the app asked to hear them.
    pub(crate) presses: Vec<String>,
    pub(crate) listening: bool,
}

/// Applies `command` on the GUI thread.
pub(crate) fn command(
    surface: Surface,
    control: &EngineControl,
    session: &Session,
    command: &NotificationCommand,
) {
    let context = session as *const Session as *mut c_void;
    match command {
        NotificationCommand::SetBadge(count) => unsafe { bridge::nsh_qt_set_badge(*count) },
        NotificationCommand::Listen => {
            let mut state = session.notifications.borrow_mut();
            state.listening = true;
            let presses = std::mem::take(&mut state.presses);
            drop(state);
            unsafe { bridge::nsh_qt_listen_notifications(surface, context, pressed) };
            for id in presses {
                press(control, id);
            }
        }
        NotificationCommand::Permission { id, ask } => unsafe {
            bridge::nsh_qt_notification_permission(context, *id, *ask, permission_answered)
        },
        NotificationCommand::Show { id, notification } => unsafe {
            bridge::nsh_qt_show_notification(
                surface,
                context,
                *id,
                notification.id.as_str().into(),
                notification.title.as_str().into(),
                notification.body.as_str().into(),
                notification.silent,
                shown_answered,
            )
        },
        NotificationCommand::Close(id) => unsafe {
            bridge::nsh_qt_close_notification(surface, id.as_str().into())
        },
        NotificationCommand::CloseAll => unsafe { bridge::nsh_qt_close_all_notifications(surface) },
        _ => {}
    }
}

fn press(control: &EngineControl, id: String) {
    control.dispatch_event(
        ROOT_ID,
        EventKind::Notification,
        EventPayload::Map(vec![(NotificationEvent::PRESSED, PayloadValue::Str(id))]),
    );
}

pub(crate) extern "C" fn permission_answered(context: *mut c_void, id: u32, name: Bytes) {
    // SAFETY: Qt calls with a live session and a borrowed permission name.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    // SAFETY: Qt lends UTF-8 bytes for this call only.
    let name = unsafe { name.as_str() };
    let permission = NotificationPermission::from_name(name).unwrap_or_default();
    control.dispatch_event(
        ROOT_ID,
        EventKind::Notification,
        EventPayload::Map(vec![
            (NotificationEvent::ID, PayloadValue::Number(f64::from(id))),
            (
                NotificationEvent::PERMISSION,
                PayloadValue::Str(permission.as_str().to_owned()),
            ),
        ]),
    );
}

pub(crate) extern "C" fn shown_answered(context: *mut c_void, id: u32, shown: bool) {
    // SAFETY: Qt calls with a live session.
    let cx = unsafe { &*context.cast::<Session>() };
    let Some(control) = cx.control() else {
        return;
    };
    control.dispatch_event(
        ROOT_ID,
        EventKind::Notification,
        EventPayload::Map(vec![
            (NotificationEvent::ID, PayloadValue::Number(f64::from(id))),
            (NotificationEvent::SHOWN, PayloadValue::Bool(shown)),
        ]),
    );
}

pub(crate) extern "C" fn pressed(context: *mut c_void, bytes: Bytes) {
    // SAFETY: Qt calls on the GUI thread with a live session.
    let cx = unsafe { &*context.cast::<Session>() };
    // SAFETY: Qt lends UTF-8 bytes for this call only.
    let id = unsafe { bytes.as_str() }.to_owned();
    if !cx.notifications.borrow().listening {
        cx.notifications.borrow_mut().presses.push(id);
        return;
    }
    let Some(control) = cx.control() else {
        return;
    };
    press(&control, id);
}

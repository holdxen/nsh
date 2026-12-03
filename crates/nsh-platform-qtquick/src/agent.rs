//! A Qt Quick test agent: the dev server's steps act on the real Qt
//! window through this surface. Every call happens on the Qt GUI thread.

use std::{sync::mpsc, time::Duration};

use nsh_core::{
    NodeId,
    geometry::{Bounds, Point, Points, Size, point, px, size},
};
use nsh_testing::{
    DragOptions,
    agent::{Key, Native, drag_path, refuse_custom_drag},
};

use crate::{
    app::{Session, Work},
    bridge::{self, Bytes, Surface},
};

const REPLY: Duration = Duration::from_secs(10);
const FRAME: Duration = Duration::from_millis(16);
const CLICK: Duration = Duration::from_millis(60);

/// The agent's handle on one surface. Its calls are answered on the GUI
/// thread, like a test's own events, not from the tester's worker thread.
#[derive(Clone, Copy)]
pub(crate) struct QtNative {
    surface: Surface,
}

// SAFETY: The agent only posts work through Qt's thread-safe invocation;
// all native calls happen on the GUI thread inside `on_main`.
unsafe impl Send for QtNative {}
unsafe impl Sync for QtNative {}

impl QtNative {
    pub(crate) fn new(surface: Surface) -> Self {
        Self { surface }
    }

    fn on_main<R: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Session) -> R + Send + 'static,
    ) -> Result<R, String> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.surface.post(Work::Agent(Box::new(move |session| {
            let _ = sender.send(action(session));
        })));
        receiver
            .recv_timeout(REPLY)
            .map_err(|_| "the Qt Quick surface did not answer in 10 s".to_owned())
    }

    fn pointer(&self, kind: u8, at: Point<Points>) -> Result<(), String> {
        self.on_main(move |session| {
            if let Some(surface) = session.surface() {
                unsafe { bridge::nsh_qt_pointer(surface, kind, at.x.0, at.y.0) };
            }
        })
    }

    fn key_text(&self, text: &str, kind: u8) -> Result<(), String> {
        let bytes = text.as_bytes().to_vec();
        self.on_main(move |session| {
            if let Some(surface) = session.surface() {
                unsafe { bridge::nsh_qt_key(surface, Bytes::from(bytes.as_slice()), kind) };
            }
        })
    }
}

impl Native for QtNative {
    fn bounds(&self, id: NodeId) -> Option<Bounds<Points>> {
        self.on_main(move |session| {
            let surface = session.surface()?;
            let mut rect = bridge::Rect::default();
            // SAFETY: The GUI thread calls into the live Qt surface.
            unsafe { bridge::nsh_qt_bounds(surface, id, &mut rect) }.then(|| {
                Bounds::new(
                    point(px(rect.x), px(rect.y)),
                    size(px(rect.width), px(rect.height)),
                )
            })
        })
        .ok()
        .flatten()
    }

    fn viewport(&self) -> Size<Points> {
        self.on_main(|session| {
            session.surface().map_or_else(Size::default, |surface| {
                let metrics = surface.metrics();
                size(px(metrics.width), px(metrics.height))
            })
        })
        .unwrap_or_default()
    }

    fn press(&self, at: Point<Points>) {
        let _ = self.pointer(1, at);
        std::thread::sleep(CLICK);
        let _ = self.pointer(3, at);
    }

    fn long_press(&self, at: Point<Points>, hold: Duration) {
        let _ = self.pointer(1, at);
        std::thread::sleep(hold);
        let _ = self.pointer(3, at);
    }

    fn scroll(&self, at: Point<Points>, delta: Point<Points>) {
        // The agent's delta grows towards the end; the bridge's grows
        // towards the start, so the signs are inverted here.
        let _ = self.on_main(move |session| {
            if let Some(surface) = session.surface() {
                unsafe { bridge::nsh_qt_scroll(surface, at.x.0, at.y.0, -delta.x.0, -delta.y.0) };
            }
        });
    }

    fn drag(
        &self,
        from: Point<Points>,
        to: Point<Points>,
        options: DragOptions,
    ) -> Result<(), String> {
        refuse_custom_drag("drag", options)?;
        let _ = self.pointer(1, from);
        std::thread::sleep(nsh_testing::agent::LANDING);
        for at in drag_path(from, to) {
            let _ = self.pointer(2, at);
            std::thread::sleep(FRAME);
        }
        let _ = self.pointer(3, to);
        Ok(())
    }

    fn mouse(&self) -> bool {
        true
    }

    fn hover(&self, at: Point<Points>) -> Result<(), String> {
        self.pointer(2, at)
    }

    fn type_text(&self, text: &str) {
        for character in text.chars() {
            let key = character.to_string();
            let _ = self.key_text(&key, 1);
            let _ = self.key_text(&key, 2);
        }
    }

    fn key(&self, key: Key) {
        let name = match key {
            Key::Return => "Enter",
            Key::Backspace => "Backspace",
            Key::SelectAll => "a",
        };
        let _ = self.key_text(name, 1);
        let _ = self.key_text(name, 2);
    }

    fn input_text(&self, id: NodeId) -> Option<String> {
        let _ = id;
        None
    }

    fn back(&self) -> Result<(), String> {
        Err("Qt Quick has no back gesture".into())
    }

    fn answer_dialog(&self, button: Option<&str>) -> Result<(), String> {
        let _ = button;
        Err("Qt Quick has no native dialogs to answer".into())
    }

    fn animating(&self) -> bool {
        false
    }

    fn screenshot(&self) -> Result<Vec<u8>, String> {
        let bytes = self.on_main(|session| {
            let Some(surface) = session.surface() else {
                return Vec::new();
            };
            // SAFETY: The GUI thread calls into the live Qt surface. The
            // returned PNG buffer is owned by the caller.
            unsafe { bridge::nsh_qt_screenshot(surface).into_owned() }
        })?;
        Ok(bytes)
    }

    fn resize(&self, width: Points, height: Points) -> Result<(), String> {
        let _ = (width, height);
        Err("Qt Quick's window size is set by the host".into())
    }

    fn set_dark(&self, dark: bool) -> Result<(), String> {
        let _ = dark;
        Err("Qt Quick follows the system's appearance".into())
    }

    fn quit(&self) {
        std::process::exit(0);
    }
}

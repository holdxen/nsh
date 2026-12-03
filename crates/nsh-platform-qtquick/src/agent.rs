//! A Qt Quick test agent: the dev server's steps act on the real Qt
//! window through this surface. Every call happens on the Qt GUI thread.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use nsh_core::{
    NodeId,
    desktop::WindowState,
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
#[derive(Clone)]
pub(crate) struct QtNative {
    surface: Surface,
    /// The surface that owns the last view the agent asked about.
    target: Arc<AtomicU64>,
    /// The window root a step targets (`0` is the host surface).
    window: Arc<AtomicU64>,
}

// SAFETY: The agent only posts work through Qt's thread-safe invocation;
// all native calls happen on the GUI thread inside `on_main`.
unsafe impl Send for QtNative {}
unsafe impl Sync for QtNative {}

impl QtNative {
    pub(crate) fn new(surface: Surface) -> Self {
        Self {
            surface,
            target: Arc::default(),
            window: Arc::default(),
        }
    }

    fn surface(&self) -> Surface {
        Surface::from_usize(self.target.load(Ordering::Relaxed) as usize).unwrap_or(self.surface)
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
        let surface = self.surface();
        self.on_main(move |_| unsafe { bridge::nsh_qt_pointer(surface, kind, at.x.0, at.y.0) })
    }

    fn key_text(&self, text: &str, kind: u8) -> Result<(), String> {
        let bytes = text.as_bytes().to_vec();
        let surface = self.surface();
        self.on_main(move |_| unsafe {
            bridge::nsh_qt_key(surface, Bytes::from(bytes.as_slice()), kind)
        })
    }
}

impl Native for QtNative {
    fn bounds(&self, id: NodeId) -> Option<Bounds<Points>> {
        let primary = self.surface();
        let found = self
            .on_main(move |session| {
                let _ = session;
                let mut rect = bridge::Rect::default();
                let mut owner = std::ptr::null();
                // SAFETY: The GUI thread calls into the live Qt surface. The
                // owner is the surface that actually shows this view.
                let found = unsafe { bridge::nsh_qt_bounds(primary, id, &mut rect, &mut owner) };
                found.then_some((rect, owner as usize))
            })
            .ok()
            .flatten();
        found.map(|(rect, owner)| {
            if owner != 0 {
                self.target.store(owner as u64, Ordering::Relaxed);
            }
            Bounds::new(
                point(px(rect.x), px(rect.y)),
                size(px(rect.width), px(rect.height)),
            )
        })
    }

    fn viewport(&self) -> Size<Points> {
        let surface = self.surface();
        self.on_main(move |session| {
            let _ = session;
            // SAFETY: The GUI thread calls into the live Qt surface.
            let metrics = unsafe { bridge::nsh_qt_metrics(surface) };
            size(px(metrics.width), px(metrics.height))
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
        let surface = self.surface();
        let _ = self.on_main(move |_| unsafe {
            bridge::nsh_qt_scroll(surface, at.x.0, at.y.0, -delta.x.0, -delta.y.0)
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
        self.key_text("Escape", 1)?;
        self.key_text("Escape", 2)
    }

    fn answer_dialog(&self, button: Option<&str>) -> Result<(), String> {
        let _ = button;
        Err("Qt Quick has no native dialogs to answer".into())
    }

    fn animating(&self) -> bool {
        false
    }

    fn target_window(&self, window: NodeId) -> Result<(), String> {
        let surface = if window == nsh_core::ROOT_ID {
            self.surface
        } else {
            let found = self.on_main(move |session| session.window_surface(window))?;
            found.ok_or_else(|| format!("window {window} is not open"))?
        };
        self.target
            .store(surface.as_usize() as u64, Ordering::Relaxed);
        self.window.store(window as u64, Ordering::Relaxed);
        Ok(())
    }

    fn window_state(&self, root: NodeId) -> Result<Option<WindowState>, String> {
        self.on_main(move |session| session.window_state(root))
    }

    fn press_window_close(&self, window: NodeId) -> Result<(), String> {
        self.on_main(move |session| session.close_window(window))??;
        Ok(())
    }

    fn screenshot(&self) -> Result<Vec<u8>, String> {
        let surface = self.surface();
        let bytes = self.on_main(move |session| {
            let _ = session;
            // SAFETY: The GUI thread calls into the live Qt surface. The
            // returned PNG buffer is owned by the caller.
            unsafe { bridge::nsh_qt_screenshot(surface).into_owned() }
        })?;
        Ok(bytes)
    }

    fn resize(&self, width: Points, height: Points) -> Result<(), String> {
        let root = self.window.load(Ordering::Relaxed) as NodeId;
        self.on_main(move |session| session.resize_window(root, width, height))?
    }

    fn set_dark(&self, dark: bool) -> Result<(), String> {
        self.on_main(move |session| session.set_dark(dark))?
    }

    fn quit(&self) {
        std::process::exit(0);
    }
}

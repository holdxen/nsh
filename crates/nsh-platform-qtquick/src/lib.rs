use std::{cell::RefCell, ffi::c_void};

use nsh_core::{MountBatch, MountItem, ViewKind};
use nsh_engine::MountSink;

pub mod bridge;
use bridge::post_to_main_thread;

type Node = *mut c_void;

thread_local! {
    static NODES: RefCell<Vec<Node>> = RefCell::new(vec![]);
}

pub struct Sink {}

impl MountSink for Sink {
    fn submit(&self, batch: nsh_core::MountBatch) {
        post_to_main_thread(move || {
            for i in batch.items {
                match i {
                    MountItem::Create { id, kind } => {
                        create_node(id, kind);
                    }
                    _ => {}
                }
            }
        });
    }
}

fn create_node(id: u32, kind: ViewKind) {
    unsafe {
        match kind {
            ViewKind::Text => {
                bridge::create_text_node(id);
            }
            _ => {}
        }
    }
}

pub struct AppOptions {
    pub title: String,
    pub size: (u32, u32),
}

pub fn run_app(options: AppOptions) {
    let mut app = cxx_qt_lib::QGuiApplication::new();

    let mut engine = cxx_qt_lib::QQmlApplicationEngine::new();

    let qml = format!(
        r#"ApplicationWindow {{
    title: "{}"
    width: {}
    height: {}
    visible: true
}}"#,
        options.title, options.size.0, options.size.1
    );

    let qml = cxx_qt_lib::QByteArray::from(qml.as_str());

    let url = cxx_qt_lib::QUrl::default();

    engine.as_mut().unwrap().load_data(&qml, &url);

    app.as_mut().unwrap().exec();
}

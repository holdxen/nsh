//! An embeddable NSH surface for Qt Quick. Enable `qt` to build against Qt 6.

#![cfg(feature = "qt")]

mod app;
mod bridge;
mod image;
mod keys;
mod log;
mod mount;
mod scroll;
mod text;

pub use app::{AppOptions, AppSource, AppView, run_app, set_ui_sets};
pub use log::init_logging;

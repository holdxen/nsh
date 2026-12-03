//! An embeddable NSH surface for Qt Quick. Enable `qt` to build against Qt 6.

#![cfg(feature = "qt")]

#[cfg(feature = "dev")]
mod agent;
mod app;
mod bridge;
mod canvas;
#[cfg(feature = "dev")]
mod dev;
mod image;
mod keys;
mod log;
mod mount;
mod notifications;
mod scroll;
mod text;
mod window;

#[cfg(feature = "dev")]
pub use app::run_dev;
pub use app::{AppOptions, AppSource, AppView, run_app, set_ui_sets};
pub use log::init_logging;

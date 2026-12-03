//! An embeddable NSH surface for Qt Quick. Enable `qt` to build against Qt 6.

#![cfg(feature = "qt")]

mod app;
mod bridge;
mod image;
mod keys;
mod mount;
mod scroll;
mod text;

pub use app::{AppOptions, AppView, run_app};

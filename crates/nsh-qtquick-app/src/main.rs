//! The release runner: an app's bundle, next to this executable, in a Qt
//! Quick window. `nsh package` writes the bundle and this runner.

use std::{env, io, path::PathBuf, process::ExitCode};

use nsh_engine::{App, Bundle, EngineConfig};
use nsh_platform_qtquick::{AppOptions, init_logging, run_app, set_ui_sets};

fn main() -> ExitCode {
    init_logging();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<()> {
    // Runs the app's JS: every part of `nsh/base` it may import.
    set_ui_sets(vec![nsh_base::registry()]);

    let mut options = AppOptions::default();
    let mut trace = false;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--trace" => trace = true,
            "--window-size" => {
                if let Some((w, h)) = args.next().as_deref().and_then(|s| s.split_once('x')) {
                    options.size = (w.parse().unwrap_or(900), h.parse().unwrap_or(700));
                }
            }
            "--name" => options.title = args.next().unwrap_or_default(),
            other => log::warn!("unknown argument {other}"),
        }
    }
    // The app's bundle sits beside the runner: `nsh package` writes both.
    let dir = env::current_exe()?
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let path = if dir.join("bundle.nshc").exists() {
        dir.join("bundle.nshc")
    } else {
        dir.join("bundle.js")
    };
    // SAFETY: the bundle is the app's own, written by `nsh package`.
    let bundle = unsafe { Bundle::read_trusted(&path)? };
    options.asset_base = Some(nsh_core::image::loader::AssetBase::Directory(
        dir.join("assets"),
    ));
    let mut config = EngineConfig::new(App::Js(bundle));
    config.trace = trace;
    run_app(options, config)
}

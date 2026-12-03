//! The development host: runs a TSX app in a Qt Quick window, from a dev
//! server or a bundle built by `nsh build`.

use std::{
    env, io,
    path::{Path, PathBuf},
    process::ExitCode,
};

use nsh_engine::{App, Bundle, EngineConfig};
use nsh_platform_qtquick::{AppOptions, AppSource, init_logging, run_app, set_ui_sets};

/// `nsh-platform-qtquick run <app> [--trace] [--window-size WxH]`, or
/// `--bundle <path>` to run a bundle built by `nsh build`.
pub fn main() -> ExitCode {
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
    // The external target's command line is `run <app> [flags]`
    // (`docs/dev/platforms.md`): a leading `dev` or `run` names the command,
    // the app that follows is built.
    // Runs any app's JS: every part of `nsh/base` it may import.
    set_ui_sets(vec![nsh_base::registry()]);

    // The external target's command line is `run <app> [flags]`
    // (`docs/dev/platforms.md`); `nsh-qtquick-host --app <dir>` and
    // `--bundle <path>` run one too.
    let mut args = env::args().skip(1);
    let mut app = None;
    let mut bundle = None;
    let mut source: Option<AppSource> = None;
    let mut options = AppOptions::default();
    let mut trace = false;
    if let Some(command) = args.next()
        && matches!(command.as_str(), "run" | "dev")
    {
        app = args.next();
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--app" => app = args.next(),
            "--bundle" => bundle = args.next(),
            "--trace" => trace = true,
            "--window-size" => {
                if let Some((w, h)) = args.next().as_deref().and_then(|s| s.split_once('x')) {
                    options.size = (w.parse().unwrap_or(900), h.parse().unwrap_or(700));
                }
            }
            "--name" => options.title = args.next().unwrap_or_default(),
            other if other.starts_with('-') => log::warn!("unknown argument {other}"),
            other => app = Some(other.to_owned()),
        }
    }
    // A bundle this host reads, or the app directory `nsh build` builds.
    if let Some(path) = bundle {
        let path = PathBuf::from(path);
        // SAFETY: the developer names the file this host runs.
        let read = unsafe { Bundle::read_trusted(&path)? };
        options.asset_base = Some(nsh_core::image::loader::AssetBase::Directory(
            path.parent().unwrap_or(Path::new(".")).join("assets"),
        ));
        source = Some(AppSource::Bundle(Box::new(read)));
    } else if let Some(app) = app {
        let entry = PathBuf::from(app);
        source = Some(AppSource::Bundle(Box::new(build(&entry)?)));
        options.asset_base = Some(nsh_core::image::loader::AssetBase::Directory(
            build_dir().join("assets"),
        ));
    }
    let source = source.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "give `--bundle <path>` or `--app <app directory>`",
        )
    })?;
    let mut config = match source {
        AppSource::Rust(root) => EngineConfig::new(App::Rust(*root)),
        AppSource::Bundle(bundle) => EngineConfig::new(App::Js(*bundle)),
    };
    config.trace = trace;
    run_app(options, config)
}

/// Where `nsh build` writes an app's bundle.
fn build_dir() -> PathBuf {
    PathBuf::from(".nsh/qtquick")
}

/// Builds `entry` with the `nsh` that started this program.
fn build(entry: &Path) -> io::Result<Bundle> {
    let nsh = env::var_os("NSH").unwrap_or_else(|| "nsh".into());
    let out = build_dir();
    let status = std::process::Command::new(&nsh)
        .arg("build")
        .arg(entry)
        .arg("--out")
        .arg(&out)
        .status()?;
    if !status.success() {
        return Err(io::Error::other("nsh build failed"));
    }
    let path = if out.join("bundle.nshc").exists() {
        out.join("bundle.nshc")
    } else {
        out.join("bundle.js")
    };
    // SAFETY: The bundle was built by `nsh build` from the developer's app.
    unsafe { Bundle::read_trusted(&path) }
}

//! The Qt Quick platform's program: `nsh run --target qtquick` builds the
//! app's bundle and runs it in a Qt Quick window. NSH found it on `PATH`.

use std::{
    env, io,
    path::{Path, PathBuf},
    process::Command,
};

use nsh_engine::{App, Bundle, EngineConfig};
use nsh_platform_qtquick::{AppOptions, run_app};

/// Logs to stderr, so the app's errors show on the terminal.
struct Stderr;

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Info
    }
    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}", record.level(), record.args());
        }
    }
    fn flush(&self) {}
}

fn main() -> std::process::ExitCode {
    static LOGGER: Stderr = Stderr;
    let _ = log::set_logger(&LOGGER).map(|()| log::set_max_level(log::LevelFilter::Info));
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        eprintln!("usage: nsh-platform-qtquick run <app> [--trace]");
        return std::process::ExitCode::FAILURE;
    };
    let result = match command {
        "run" | "dev" => run(&args[1..]),
        other => {
            eprintln!("nsh-platform-qtquick does not implement `{other}`");
            return std::process::ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Builds `app` with the `nsh` that started this program and runs its bundle.
fn run(args: &[String]) -> io::Result<()> {
    let mut entry = None;
    let mut trace = false;
    for arg in args {
        match arg.as_str() {
            "--trace" => trace = true,
            other if other.starts_with('-') => {}
            other => entry = Some(PathBuf::from(other)),
        }
    }
    let entry =
        entry.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no app to run"))?;
    let nsh = env::var_os("NSH").unwrap_or_else(|| "nsh".into());
    let out = PathBuf::from(env::var_os("NSH_QTQUICK_BUILD_DIR").unwrap_or_else(|| {
        // The CLI's own build directory (`.nsh/`), not the app's.
        PathBuf::from(".nsh/qtquick").into_os_string()
    }));
    let status = Command::new(&nsh)
        .args(["build", &entry.to_string_lossy(), "--out"])
        .arg(&out)
        .status()?;
    if !status.success() {
        return Err(io::Error::other("nsh build failed"));
    }
    // `nsh build` writes both; the bytecode is this runtime's own, built
    // by the nsh that runs this program (a trusted source).
    let bundle_path = out.join("bundle.nshc");
    let path = if bundle_path.exists() {
        bundle_path
    } else {
        out.join("bundle.js")
    };
    // SAFETY: The bundle was built by `nsh build` from the developer's app,
    // which this development host runs on purpose.
    let bundle = unsafe { Bundle::read_trusted(&path)? };
    let mut options = AppOptions::default();
    options.title = app_name(&entry);
    options.size = (900, 700);
    options.asset_base = Some(nsh_core::image::loader::AssetBase::Directory(
        out.join("assets"),
    ));
    let mut config = EngineConfig::new(App::Js(bundle));
    // The base components every app imports (`nsh/base`).
    config.ui_sets = vec![nsh_base::registry()];
    config.trace = trace;
    run_app_host(options, config)
}

/// The app's name: its directory's, or `App` for the workspace root.
fn app_name(entry: &Path) -> String {
    entry
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty() && name != ".")
        .unwrap_or_else(|| "App".to_owned())
}

/// Runs a JS app in a window: the bundle's own root component, not a Rust
/// root.
fn run_app_host(options: AppOptions, config: EngineConfig) -> io::Result<()> {
    run_app(options, config)
}

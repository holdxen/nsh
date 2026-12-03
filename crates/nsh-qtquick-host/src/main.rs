//! The development host: runs a TSX app in a Qt Quick window, from a dev
//! server or a bundle built by `nsh build`.

use std::{
    env, io,
    io::BufRead,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
};

use nsh_engine::{App, Bundle, EngineConfig};
use nsh_platform_qtquick::{AppOptions, AppSource, init_logging, run_app, run_dev, set_ui_sets};

/// `nsh-platform-qtquick run <app> [--trace] [--window-size WxH]`, `dev <app>`
/// to follow a dev server, `test <app> ...` for headless tests, or
/// `--bundle <path>` / `--dev-server <url>` to run one directly.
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
    // Runs any app's JS: every part of `nsh/base` it may import.
    set_ui_sets(vec![nsh_base::registry()]);

    // The external target's command line is `<command> <app> [flags]`
    // (`docs/dev/platforms.md`). NSH forwards `test` to us without starting
    // its own host, so run the tests headlessly through the same NSH.
    let mut args = env::args().skip(1);
    let command = args.next();
    if command.as_deref() == Some("test") {
        forward_test(args);
    }

    let mut app = None;
    let mut bundle = None;
    let mut dev_server = None;
    let mut source: Option<AppSource> = None;
    let mut options = AppOptions::default();
    let mut trace = false;
    if matches!(command.as_deref(), Some("run" | "dev")) {
        app = args.next();
    }
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--app" => app = args.next(),
            "--bundle" => bundle = args.next(),
            "--dev-server" => dev_server = args.next(),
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
    if let Some(url) = dev_server {
        return run_dev(options, url);
    }
    if command.as_deref() == Some("dev")
        && let Some(entry) = app.clone()
    {
        // `nsh dev --target qtquick` forwards `dev <app>` to us without a
        // server. Start the CLI's dev server and follow it in this window.
        return dev_with_server(options, Path::new(&entry));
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
            "give `--bundle <path>`, `--dev-server <url>` or `--app <app directory>`",
        )
    })?;
    let mut config = match source {
        AppSource::Rust(root) => EngineConfig::new(App::Rust(*root)),
        AppSource::Bundle(bundle) => EngineConfig::new(App::Js(*bundle)),
    };
    config.trace = trace;
    run_app(options, config)
}

/// Runs the app's tests with the CLI's own headless host. This external
/// target has no test agent of its own, so it hands them back to NSH, with
/// the same report and exit code as `nsh test` on a built-in platform.
fn forward_test(args: impl Iterator<Item = String>) -> ! {
    let nsh = nsh_path();
    let status = Command::new(nsh)
        .arg("test")
        .args(args)
        .status()
        .unwrap_or_else(|error| {
            log::error!("cannot start nsh test: {error}");
            std::process::exit(1);
        });
    std::process::exit(status.code().unwrap_or(1));
}

/// Starts the CLI's dev server for `entry` and follows it in a Qt window.
fn dev_with_server(options: AppOptions, entry: &Path) -> io::Result<()> {
    let server = Command::new(nsh_path())
        .arg("dev")
        .arg(entry)
        .args(["--server-only", "--port", "8790", "--host", "127.0.0.1"])
        .stderr(Stdio::piped())
        .spawn()?;
    let mut server = ServerChild(server);
    let output = server
        .0
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("the dev server gave no output"))?;
    // The CLI prints `dev server ws://host:port/ws` on stderr once it listens.
    for line in io::BufReader::new(output).lines() {
        let line = line?;
        let Some(url) = line
            .split("ws://")
            .nth(1)
            .map(|tail| format!("ws://{}", tail))
        else {
            continue;
        };
        let url = url
            .chars()
            .take_while(|c| !c.is_whitespace() && *c != '\u{1b}')
            .collect::<String>();
        if url.ends_with("/ws") {
            return run_dev(options, url);
        }
    }
    Err(io::Error::other("the dev server did not print its URL"))
}

/// The `nsh` that started this program, so the same version builds the app.
fn nsh_path() -> PathBuf {
    env::var_os("NSH")
        .map(PathBuf::from)
        .unwrap_or_else(|| "nsh".into())
}

/// Where `nsh build` writes an app's bundle.
fn build_dir() -> PathBuf {
    PathBuf::from(".nsh/qtquick")
}

/// Builds `entry` with the `nsh` that started this program and runs it once.
fn build(entry: &Path) -> io::Result<Bundle> {
    let out = build_dir();
    let status = Command::new(nsh_path())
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

/// Keeps the dev server alive for the window's run, and stops it on exit.
struct ServerChild(Child);

impl Drop for ServerChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

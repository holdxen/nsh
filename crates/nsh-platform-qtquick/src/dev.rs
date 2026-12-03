//! Bundles and hot updates from a development server. The client runs on
//! its own thread; events are posted to the surface's Qt GUI thread, where
//! the engine is loaded and updated.

use std::{io, sync::Arc};

use nsh_core::element::Registry;
use nsh_dev::{
    DevClient, DevEvent, HostInfo,
    protocol::{BundleFormat, HostPlatform},
};
use nsh_engine::{App, BYTECODE_VERSION, Bundle, EngineConfig, HotUpdate, Limits, Policy};
use nsh_testing::agent::Tester;

use crate::{
    app::{Session, Work},
    bridge::Surface,
};

/// Reads `asset:/…` files from the development server's `/assets/`.
struct ServerAssets {
    base: String,
}

impl ServerAssets {
    /// The server's assets for its WebSocket URL (`ws://host:port/ws`).
    fn for_server(url: &str) -> Option<Self> {
        let (scheme, rest) = if let Some(rest) = url.strip_prefix("ws://") {
            ("http", rest)
        } else {
            ("https", url.strip_prefix("wss://")?)
        };
        let host = rest.split('/').next().filter(|host| !host.is_empty())?;
        Some(Self {
            base: format!("{scheme}://{host}/assets/"),
        })
    }
}

impl nsh_engine::Assets for ServerAssets {
    fn read(&self, uri: &str) -> Result<Vec<u8>, String> {
        let path = uri
            .strip_prefix("asset:/")
            .ok_or_else(|| format!("not an asset URI: {uri}"))?
            .trim_start_matches('/');
        let url = format!("{}{path}", self.base);
        let mut response = ureq::get(&url)
            .call()
            .map_err(|error| format!("{url}: {error}"))?;
        response
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()
            .map_err(|error| format!("{url}: {error}"))
    }
}

fn host_platform() -> HostPlatform {
    if cfg!(target_os = "macos") {
        HostPlatform::MacOs
    } else if cfg!(target_os = "windows") {
        HostPlatform::Windows
    } else {
        HostPlatform::Linux
    }
}

/// One development connection, owned by the surface it loads apps into.
pub(super) struct DevSession {
    _client: Arc<DevClient>,
    _tester: Arc<Tester>,
    surface: Surface,
    assets: Arc<ServerAssets>,
    running: Option<(u64, u64)>,
}

impl DevSession {
    pub(super) fn start(url: String, surface: Surface) -> io::Result<Self> {
        let assets = ServerAssets::for_server(&url).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "the dev server needs a ws:// or wss:// URL",
            )
        })?;
        let assets = Arc::new(assets);
        let mut host = HostInfo::new(host_platform());
        host.device = format!("Qt Quick ({})", std::env::consts::OS);
        host.bytecode_version = BYTECODE_VERSION.to_owned();
        host.ui_sets = crate::app::ui_sets()
            .iter()
            .flat_map(Registry::sets)
            .filter_map(|set| set.specifier().map(str::to_owned))
            .collect();
        host.tests = true;
        // Dev sessions can also be driven by `nsh test --attach`: attaching
        // a model leaves the app running without taking over its input.
        host.attach = true;
        let attach = move |model| {
            // The model must be attached before the first bundle starts the
            // engine; the work queue runs this on the Qt GUI thread.
            surface.post(Work::Agent(Box::new(move |session| {
                session.test_model = Some(model);
            })));
            Box::new(crate::agent::QtNative::new(surface)) as Box<dyn nsh_testing::agent::Native>
        };
        let tester = Tester::with_attach(attach, attach);
        log::info!("Connecting to {url}");
        let tests = tester.clone();
        let poster = move |event| surface.post(Work::Dev(Box::new(event)));
        let client = Arc::new(DevClient::start(url, host, move |event| {
            let Some(event) = tests.event(event) else {
                return;
            };
            poster(event);
        })?);
        tester.set_client(&client);
        Ok(Self {
            _client: client,
            _tester: tester,
            surface,
            assets,
            running: None,
        })
    }

    /// Applies one event on the GUI thread.
    pub(super) fn event(&mut self, session: &mut Session, event: DevEvent) {
        match event {
            DevEvent::Bundle {
                session: run,
                version,
                format,
                bytes,
                source_map,
                capabilities,
                app_id,
                url_schemes,
                window,
                application,
                limits,
            } => {
                let result = (|| -> Result<_, String> {
                    let mut bundle = match format {
                        // SAFETY: the connected developer's server compiled this
                        // for the bytecode version negotiated by DevClient.
                        BundleFormat::Bytecode => unsafe { Bundle::bytecode(bytes) },
                        BundleFormat::Source => {
                            Bundle::source(String::from_utf8(bytes).map_err(|e| e.to_string())?)
                        }
                    }
                    .with_policy(Policy::development());
                    if let Some(map) = source_map {
                        bundle = bundle.with_source_map(map);
                    }
                    Ok((
                        bundle
                            .with_url_schemes(url_schemes)
                            .with_app_id(app_id.as_deref())
                            .with_main_window(window.as_deref())
                            .with_application(application.as_deref())
                            .with_capabilities_json(capabilities.as_deref())?,
                        Limits::development(limits.as_deref())?,
                    ))
                })();
                match result {
                    Ok((bundle, limits)) if self.running != Some((run, version)) => {
                        self.running = Some((run, version));
                        let mut config = EngineConfig::new(App::Js(bundle));
                        config.assets = Some(self.assets.clone());
                        config.limits = limits;
                        if let Err(error) = session.load(config, self.surface) {
                            log::error!("Cannot load the development app: {error}");
                            self.running = None;
                        } else {
                            log::info!("Loaded development build {version}");
                        }
                    }
                    Ok(_) => {}
                    Err(error) => log::error!("Invalid development bundle: {error}"),
                }
            }
            DevEvent::Patch {
                session: run,
                version,
                base,
                code,
                source_map,
            } => {
                if self.running == Some((run, base))
                    && let Some(control) = session.control()
                {
                    control.hot_update(HotUpdate {
                        name: format!("hot-{version}.js"),
                        code,
                        source_map: source_map.map(Into::into),
                    });
                    self.running = Some((run, version));
                    log::info!("Applied hot update {version}");
                }
            }
            DevEvent::Connected => log::info!("Dev server connected"),
            DevEvent::Disconnected => log::warn!("Dev server disconnected; reconnecting"),
            DevEvent::Building => log::info!("Building"),
            DevEvent::BuildFailed(message) | DevEvent::CannotRun { message, .. } => {
                log::error!("{message}");
            }
            DevEvent::Root => log::warn!("This host runs bundles, not the app's Rust root"),
            // The tester consumes these before they reach the GUI thread.
            DevEvent::Testing
            | DevEvent::Attachable
            | DevEvent::Step { .. }
            | DevEvent::TestSetup { .. }
            | DevEvent::Fetch { .. } => {}
            // Events added later for other hosts (`DevEvent` is non-exhaustive).
            _ => {}
        }
    }
}

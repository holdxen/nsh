//! The stderr logger of the Qt Quick hosts. The external target the command
//! line starts and the release runner have no other place to show an error
//! or the app's own output.

use std::io::Write as _;

struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target().starts_with("nsh")
            || metadata.target() == "js"
            || metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let _ = writeln!(
                std::io::stderr().lock(),
                "{:>5} {} {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

/// Installs a logger that writes nsh's lines, the app's `console.*` and
/// `--trace` timings to stderr. An embedding app that installed its own
/// logger keeps it. Call before loading an app.
pub fn init_logging() {
    static LOGGER: Logger = Logger;
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
}

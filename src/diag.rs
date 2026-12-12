//! Local diagnostics: panics go to `crash.log`, errors to `errors.log`, both beside the library.
//! Nothing is sent anywhere; the user attaches the files to a bug report if they choose.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// A log bigger than this at startup is kept as `<name>.old` and a new one started.
const MAX_LOG: u64 = 1 << 20;

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Writes logs into `dir` from now on: panics, and `log::error!` from the app and GPUI.
pub fn init(dir: &Path) {
    _ = std::fs::create_dir_all(dir);
    for name in ["crash.log", "errors.log"] {
        let path = dir.join(name);
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG) {
            _ = std::fs::rename(&path, path.with_extension("log.old"));
        }
    }
    _ = DIR.set(dir.to_owned());
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        let version = env!("CARGO_PKG_VERSION");
        append("crash.log", &format!("=== {} · Worship Badi {version} · macOS {}\n{info}\n{backtrace}\n", now(), macos_version()));
        default_hook(info);
    }));
    if log::set_logger(&FileLog).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
}

struct FileLog;

impl log::Log for FileLog {
    fn enabled(&self, m: &log::Metadata) -> bool {
        m.level() <= log::Level::Error
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            let line = format!("{} {}: {}\n", now(), record.target(), record.args());
            eprint!("{line}");
            append("errors.log", &line);
        }
    }

    fn flush(&self) {}
}

/// One write per entry, so entries from different threads don't interleave.
fn append(name: &str, text: &str) {
    let Some(dir) = DIR.get() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)) {
        _ = f.write_all(text.as_bytes());
    }
}

fn macos_version() -> String {
    std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map_or_else(|| "unknown".into(), |v| v.trim().to_string())
}

fn now() -> String {
    utc(SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()))
}

/// Seconds since 1970 as "YYYY-MM-DD HH:MM:SS UTC" (Howard Hinnant's civil_from_days).
fn utc(secs: u64) -> String {
    let (days, s) = ((secs / 86400) as i64, secs % 86400);
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::utc;

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_868_799), "2000-02-29 23:59:59 UTC");
        assert_eq!(utc(1_796_990_400), "2026-12-11 12:00:00 UTC");
    }
}

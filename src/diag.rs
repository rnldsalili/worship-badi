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
        // A release binary has no symbol names: each frame's address, this function's address and the build
        // let scripts/symbolicate.sh name them from the release's debug files (docs/release.md#crash-logs).
        let (build, arch, anchor) = (option_env!("GITHUB_SHA").unwrap_or("local"), std::env::consts::ARCH, init as *const () as usize);
        let (time, os) = (now(), crate::platform::os_version());
        append("crash.log", &format!("=== {time} · Worship Badi {version} · {os}\nbuild {build} · {arch} · anchor {anchor:#x}\n{info}\n{backtrace:#}\n"));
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
            let message = record.args().to_string();
            if harmless_debug_probe(record.target(), record.file(), &message) {
                return;
            }
            let line = format!("{} {}: {message}\n", now(), record.target());
            eprint!("{line}");
            append("errors.log", &line);
        }
    }

    fn flush(&self) {}
}

/// Harmless graphics-layer probes GPUI/wgpu emit only in debug builds, never in release:
/// - Windows: Direct3D's debug layer (0x887A002D, optional *Graphics Tools* missing), then GPUI draws without it.
/// - Linux: wgpu's debug validation hooks report missing Vulkan drivers before falling back to GLES, and
///   `EGL_BAD_MATCH` (0x3009) while probing EGL context versions.
///
/// Left out so a debug run adds nothing to `errors.log` merely by starting.
fn harmless_debug_probe(target: &str, file: Option<&str>, message: &str) -> bool {
    thread_local! {
        static SKIP_VK_OBJECTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    if !cfg!(debug_assertions) {
        return false;
    }
    if file.is_some_and(|f| f.ends_with("directx_devices.rs")) && message.contains("(0x887A002D)") {
        return true;
    }
    if target == "wgpu_hal::vulkan::instance" {
        if message.contains("vkCreateInstance: Found no drivers!") {
            SKIP_VK_OBJECTS.with(|s| s.set(true));
            return true;
        }
        if message.starts_with("\tobjects: (type: INSTANCE,") && SKIP_VK_OBJECTS.with(|s| s.replace(false)) {
            return true;
        }
    }
    SKIP_VK_OBJECTS.with(|s| s.set(false));
    target == "wgpu_hal::gles::egl" && message.contains("EGL 'eglCreateContext' code 0x3009")
}

/// One write per entry, so entries from different threads don't interleave.
fn append(name: &str, text: &str) {
    let Some(dir) = DIR.get() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(name)) {
        _ = f.write_all(text.as_bytes());
    }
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
    use super::{harmless_debug_probe, utc};

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_868_799), "2000-02-29 23:59:59 UTC");
        assert_eq!(utc(1_796_990_400), "2026-12-11 12:00:00 UTC");
    }

    /// Only GPUI's/wgpu's own debug-build graphics probes are left out, and only in a debug build.
    #[test]
    fn harmless_debug_probes_are_ignored() {
        let asked = Some(r"C:\registry\gpui_renderer_d3d11-0.3.0\src\directx_devices.rs");
        let missing = "The application requested an operation that depends on an SDK component that is missing or mismatched. (0x887A002D)";
        assert_eq!(harmless_debug_probe("gpui_renderer_d3d11", asked, missing), cfg!(debug_assertions));
        assert_eq!(harmless_debug_probe("gpui_renderer_d3d11", Some("gpui_renderer_d3d11-0.3.0/src/directx_devices.rs"), missing), cfg!(debug_assertions));
        assert!(!harmless_debug_probe("gpui_renderer_d3d11", Some("src/directx_renderer.rs"), missing));
        assert!(!harmless_debug_probe("gpui_renderer_d3d11", None, missing));
        assert!(!harmless_debug_probe("gpui_renderer_d3d11", asked, "The GPU device instance has been suspended. (0x887A0005)"));

        let no_vk = "GENERAL [Loader Message (0x0)]\n\tvkCreateInstance: Found no drivers!";
        let vk_obj = "\tobjects: (type: INSTANCE, hndl: 0x1, name: ?)";
        assert_eq!(harmless_debug_probe("wgpu_hal::vulkan::instance", None, no_vk), cfg!(debug_assertions));
        assert_eq!(harmless_debug_probe("wgpu_hal::vulkan::instance", None, vk_obj), cfg!(debug_assertions));
        // A later unrelated Vulkan objects line is kept.
        assert!(!harmless_debug_probe("wgpu_hal::vulkan::instance", None, vk_obj));
        assert!(!harmless_debug_probe("wgpu_hal::vulkan::instance", None, "VALIDATION [other]"));

        assert_eq!(
            harmless_debug_probe("wgpu_hal::gles::egl", None, "EGL 'eglCreateContext' code 0x3009: eglCreateContext"),
            cfg!(debug_assertions),
        );
        assert!(!harmless_debug_probe("wgpu_hal::gles::egl", None, "EGL 'eglTerminate' code 0x3008: eglTerminate"));
    }
}

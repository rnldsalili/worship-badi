//! Nothing is sent anywhere: the user attaches the log files to a bug report if they choose.
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

/// A plain, translated error message meant for the user; `log::error!` still keeps the full `{e:#}` chain.
#[derive(Debug)]
pub struct UserError(pub String);

impl std::fmt::Display for UserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UserError {}

pub fn user_error(message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(UserError(message.into()))
}

/// Turns an internal error chain into a plain, translated sentence for a notice or dialog.
pub fn plain_error(error: &anyhow::Error, action: Option<&str>) -> String {
    plain_reason(error, action).unwrap_or_else(|| match action {
        Some(action) => t!("%{action}. Try again, or check Problem reports in Settings → General.", action = action).into_owned(),
        None => t!("That didn't work. Try again, or check Problem reports in Settings → General.").into_owned(),
    })
}

/// None for an error with nothing in it for the user.
pub fn plain_reason(error: &anyhow::Error, action: Option<&str>) -> Option<String> {
    if let Some(user) = error.downcast_ref::<UserError>().or_else(|| error.chain().find_map(|c| c.downcast_ref::<UserError>())) {
        return Some(user.0.clone());
    }
    if let Some(refused) = error
        .downcast_ref::<crate::songfile::Refused>()
        .or_else(|| error.chain().find_map(|c| c.downcast_ref::<crate::songfile::Refused>()))
    {
        return Some(t!(refused.0).into_owned());
    }
    if error.downcast_ref::<crate::db::NewerLibrary>().is_some()
        || error.chain().any(|c| c.downcast_ref::<crate::db::NewerLibrary>().is_some())
    {
        return Some(t!(
            "It was saved by a newer version of Worship Badi. Install that version or a later one to open it. Your \
             library hasn't been changed."
        )
        .into_owned());
    }
    use std::io::ErrorKind;
    let io = error.chain().find_map(|cause| cause.downcast_ref::<std::io::Error>())?;
    let reason = match io.kind() {
        ErrorKind::NotFound => Some(match action {
            Some(action) => t!("%{action}. The file or folder could not be found.", action = action),
            None => t!("The file or folder could not be found."),
        }),
        ErrorKind::PermissionDenied => Some(match action {
            Some(action) => t!("%{action}. Permission was denied.", action = action),
            None => t!("Permission was denied."),
        }),
        ErrorKind::StorageFull => Some(match action {
            Some(action) => t!("%{action}. The disk is full.", action = action),
            None => t!("The disk is full."),
        }),
        ErrorKind::ReadOnlyFilesystem => Some(match action {
            Some(action) => t!("%{action}. The folder or drive is read-only.", action = action),
            None => t!("The folder or drive is read-only."),
        }),
        ErrorKind::TimedOut => Some(match action {
            Some(action) => t!("%{action}. It took too long to respond.", action = action),
            None => t!("It took too long to respond."),
        }),
        _ => None,
    };
    reason.map(|reason| reason.into_owned())
}

const MAX_LOG: u64 = 1 << 20;

static DIR: OnceLock<PathBuf> = OnceLock::new();

/// Where the logs are.
pub fn dir() -> Option<&'static Path> {
    DIR.get().map(PathBuf::as_path)
}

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
            if left_a_closed_window(&message) || harmless_debug_probe(record.target(), record.file(), &message) {
                return;
            }
            let line = format!("{} {}: {message}\n", now(), record.target());
            eprint!("{line}");
            append("errors.log", &line);
        }
    }

    fn flush(&self) {}
}

/// Windows says that the pointer left a window right after it closed under it, and GPUI looks for that window.
fn left_a_closed_window(message: &str) -> bool {
    message.starts_with("handling hover status change for window ") && message.ends_with(": window not found")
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
    use super::{UserError, harmless_debug_probe, left_a_closed_window, plain_error, user_error, utc};
    use anyhow::Context as _;

    #[test]
    fn plain_error_hides_internal_chains_and_maps_common_io_errors() {
        let wrapped = Err::<(), _>(std::io::Error::other("raw inner")).context(UserError("Plain message.".into())).unwrap_err();
        assert_eq!(plain_error(&wrapped, None), "Plain message.");
        assert_eq!(plain_error(&user_error("Outer.").context("dev wrapper"), Some("Ignored")), "Outer.");

        let missing: anyhow::Error = std::io::Error::from(std::io::ErrorKind::NotFound).into();
        assert_eq!(plain_error(&missing, None), "The file or folder could not be found.");
        assert_eq!(plain_error(&missing, Some("Couldn't save")), "Couldn't save. The file or folder could not be found.");

        let denied: anyhow::Error = std::io::Error::from(std::io::ErrorKind::PermissionDenied).into();
        assert_eq!(plain_error(&denied, Some("Automatic backup failed")), "Automatic backup failed. Permission was denied.");

        let internal = anyhow::anyhow!("service 12 not found");
        assert_eq!(plain_error(&internal, None), "That didn't work. Try again, or check Problem reports in Settings → General.");
        assert_eq!(
            plain_error(&internal, Some("Couldn't save the messages")),
            "Couldn't save the messages. Try again, or check Problem reports in Settings → General."
        );
    }

    #[test]
    fn utc_dates() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_868_799), "2000-02-29 23:59:59 UTC");
        assert_eq!(utc(1_796_990_400), "2026-12-11 12:00:00 UTC");
    }

    #[test]
    fn the_pointer_leaving_a_closed_window_is_no_error() {
        assert!(left_a_closed_window("handling hover status change for window WindowId(2v3): window not found"));
        assert!(!left_a_closed_window("handling hover status change for window WindowId(2v3): no display"));
        assert!(!left_a_closed_window("window not found"));
    }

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

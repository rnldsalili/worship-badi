//! The only place shared code reaches the operating system: it reads feature consts (`platform::VIDEO`) instead of
//! using `cfg`. Only plain data crosses (Unix seconds, locale tags as strings, paths, GPUI windows), never an OS type.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "macos")]
mod macos_fetch;
#[cfg(target_os = "macos")]
pub use macos_fetch::fetch;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use self::windows::*;
#[cfg(target_os = "windows")]
mod windows_fetch;
#[cfg(target_os = "windows")]
pub use windows_fetch::fetch;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "linux")]
mod linux_fetch;
#[cfg(target_os = "linux")]
pub use linux_fetch::fetch;

// Compiled in tests on every OS too, so the fallback a new OS starts from keeps building. Nothing calls
// it there, so a function missing from it fails only the build on another OS (a BSD).
#[cfg(any(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
#[cfg_attr(any(target_os = "macos", target_os = "windows", target_os = "linux"), allow(dead_code))]
mod other;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use other::*;

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
mod instance;

#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), allow(dead_code))]
mod fetch;
pub use fetch::FetchError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    /// "13 Dec 2026"
    Medium,
    /// "13 December 2026"
    Long,
    /// "Sunday, 13 December 2026"
    Full,
}

#[cfg(not(target_os = "linux"))]
pub fn video_plays() -> bool {
    VIDEO
}

#[cfg(not(target_os = "linux"))]
pub fn pdf_slides() -> bool {
    PDF_SLIDES
}

#[cfg(not(target_os = "linux"))]
pub fn video_missing() -> Option<String> {
    None
}

#[cfg(not(target_os = "linux"))]
pub fn pdf_missing() -> Option<String> {
    None
}

/// Whether this is a build for another processor that the system translates (an Intel build on Apple silicon).
#[cfg(not(target_os = "macos"))]
pub fn translated() -> bool {
    false
}

/// Linux's own waits for GPUI's `wgpu-atlas-reclaim` thread before the Wayland display drops; Windows' own ends the
/// process when the session is ending.
#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub fn finish_quit() {}

/// Windows' own skips what its libraries do as a process ends.
#[cfg(not(target_os = "windows"))]
pub fn end_process() {}

/// Whether Enter is down now, also when it was pressed in another app or a file dialog. False where the system can't tell.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn enter_down() -> bool {
    false
}

/// Unix seconds.
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    #[test]
    fn os_code_stays_behind_the_seam() {
        const NEEDLES: [&str; 5] = ["objc2", "windows::", "target_os", "cfg(windows", "cfg(unix"];
        const FILES: [&str; 5] =
            ["src/video.rs", "src/video_windows.rs", "src/video_linux.rs", "src/video_none.rs", "src/operator/print/pdf.rs"];
        const LINES: [(&str, &str); 7] = [
            ("src/main.rs", r#"#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]"#),
            ("src/main.rs", r#"#[cfg_attr(target_os = "windows", path = "video_windows.rs")]"#),
            ("src/main.rs", r#"#[cfg_attr(target_os = "linux", path = "video_linux.rs")]"#),
            ("src/main.rs", r#"#[cfg_attr(not(any(target_os = "macos", target_os = "windows", target_os = "linux")), path = "video_none.rs")]"#),
            ("src/main.rs", r#"#[cfg(all(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]"#),
            ("src/operator/print/mod.rs", r#"#[cfg_attr(not(target_os = "macos"), path = "pdf_portable.rs")]"#),
            ("src/operator/print/mod.rs", r#"#[cfg(all(test, target_os = "macos"))]"#),
        ];
        let mut found = vec![];
        let mut stack = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                let path = entry.path();
                let name = path.strip_prefix(env!("CARGO_MANIFEST_DIR")).unwrap().to_string_lossy().replace('\\', "/");
                if path.is_dir() {
                    if name != "src/platform" {
                        stack.push(path);
                    }
                    continue;
                }
                if !name.ends_with(".rs") || FILES.contains(&name.as_str()) {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let mut in_tests = false;
                for (ix, line) in text.lines().map(str::trim).enumerate() {
                    in_tests |= line == "#[cfg(test)]";
                    // A test that needs Unix (symlinks, permissions) may say so; tests sit at the bottom of a file.
                    let unix_test = in_tests && line == "#[cfg(unix)]";
                    if NEEDLES.iter().any(|n| line.contains(n)) && !unix_test && !LINES.contains(&(name.as_str(), line)) {
                        found.push(format!("{name}:{}: {line}", ix + 1));
                    }
                }
            }
        }
        assert!(
            found.is_empty(),
            "OS code outside src/platform/: move it behind a `platform::` function or feature const (shared code never \
             uses cfg(target_os), objc2 or windows::), or add a backend file to the allowlist:\n{}",
            found.join("\n")
        );
    }
}

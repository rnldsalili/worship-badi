//! The only place shared code reaches the operating system (docs/agents/platform.md). Each OS file
//! defines the same names; this picks one and re-exports it. The boundary carries plain data:
//! Unix seconds, locale tags as strings, paths, GPUI windows. Feature consts say what works here,
//! so shared code asks `platform::VIDEO` instead of using `cfg`.
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use self::windows::*;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;

// Compiled in tests on every OS too, so the fallback a new OS starts from keeps building.
#[cfg(any(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
#[cfg_attr(any(target_os = "macos", target_os = "windows", target_os = "linux"), allow(dead_code))]
mod other;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use other::*;

// Naming and framing for `claim_instance`: Windows' named pipe and Linux's Unix socket.
#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
mod instance;

/// How much of a date `date` writes, as the OS's styles name them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    /// "13 Dec 2026"
    Medium,
    /// "13 December 2026"
    Long,
    /// "Sunday, 13 December 2026"
    Full,
}

/// Whether videos and audio play here: `VIDEO`, where the backend is part of the system. Linux's own
/// checks at run time that GStreamer is installed.
#[cfg(not(target_os = "linux"))]
pub fn video_plays() -> bool {
    VIDEO
}

/// Whether the media bin's PDFs work: `PDF_SLIDES`, where the backend is part of the system. Linux's own
/// checks at run time that Poppler's tools are installed.
#[cfg(not(target_os = "linux"))]
pub fn pdf_slides() -> bool {
    PDF_SLIDES
}

/// Why the media bin refuses videos and audio, naming what to install; None where nothing can be named
/// (the media bin then says they can't play on this system yet). Linux's own names GStreamer.
#[cfg(not(target_os = "linux"))]
pub fn video_missing() -> Option<String> {
    None
}

/// Why the media bin refuses PDFs, naming what to install; None where nothing can be named. Linux's
/// own names Poppler's tools.
#[cfg(not(target_os = "linux"))]
pub fn pdf_missing() -> Option<String> {
    None
}

/// Waits for any OS cleanup needed after GPUI closes its windows and before the display connection drops.
/// Linux's own waits for GPUI's `wgpu-atlas-reclaim` thread so it doesn't call `eglTerminate` after the
/// Wayland display disconnects.
#[cfg(not(target_os = "linux"))]
pub fn finish_quit() {}

/// Now, in seconds since 1970 (UTC).
pub fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0., |d| d.as_secs_f64())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// OS code stays behind this module: a hit outside the allowlist means a call went around the seam.
    #[test]
    fn os_code_stays_behind_the_seam() {
        const NEEDLES: [&str; 5] = ["objc2", "windows::", "target_os", "cfg(windows", "cfg(unix"];
        // Files that are OS code by design: this module and the backends picked at their `mod`.
        const FILES: [&str; 5] =
            ["src/video.rs", "src/video_windows.rs", "src/video_linux.rs", "src/video_none.rs", "src/operator/print/pdf.rs"];
        // The `mod` lines that pick those backends, the tests of the Windows video arithmetic and the
        // portable PDF writer built in macOS tests, and the release build's Windows subsystem (no console window).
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
        assert!(found.is_empty(), "OS code outside src/platform/ (docs/agents/platform.md):\n{}", found.join("\n"));
    }
}

//! The only place shared code reaches the operating system: it reads feature consts (`platform::VIDEO`) instead of
//! using `cfg`. Only plain data crosses (Unix seconds, locale tags as strings, paths, GPUI windows), never an OS type.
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

// Compiled in tests on every OS too, so the fallback a new OS starts from keeps building. Nothing calls
// it there, so a function missing from it fails only the build on another OS (a BSD).
#[cfg(any(test, not(any(target_os = "macos", target_os = "windows", target_os = "linux"))))]
#[cfg_attr(any(target_os = "macos", target_os = "windows", target_os = "linux"), allow(dead_code))]
mod other;
#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
pub use other::*;

#[cfg_attr(not(any(target_os = "windows", target_os = "linux")), allow(dead_code))]
mod instance;

mod job;
mod libreoffice;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[cfg_attr(target_os = "macos", path = "powerpoint_mac.rs")]
mod powerpoint;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    /// "13 Dec 2026"
    Medium,
    /// "13 December 2026"
    Long,
    /// "Sunday, 13 December 2026"
    Full,
}

/// A program that writes a presentation as a PDF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeckConverter {
    PowerPoint,
    LibreOffice,
}

/// Those on this computer that take `ext`, best first. Starts none of them.
pub fn deck_converters(ext: &str) -> Vec<DeckConverter> {
    let powerpoint = powerpoint::find(ext).then_some(DeckConverter::PowerPoint);
    powerpoint.into_iter().chain(libreoffice::find().map(|_| DeckConverter::LibreOffice)).collect()
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod powerpoint {
    pub fn find(_ext: &str) -> bool {
        false
    }

    pub fn convert(_deck: &std::path::Path, _pdf: &std::path::Path, _cancel: &std::sync::atomic::AtomicBool) -> anyhow::Result<()> {
        anyhow::bail!("PowerPoint can't be run on this system")
    }
}

/// Why PowerPoint made nothing, when the file isn't to blame or it can't be told.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerPointTrouble {
    /// The system doesn't let the app use it.
    NotAllowed,
    /// Something in it waits for an answer, and it shows no window.
    DidntOpen,
    /// It closed, or never started.
    Gone,
}

impl std::error::Error for PowerPointTrouble {}

impl std::fmt::Display for PowerPointTrouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            PowerPointTrouble::NotAllowed => "the system doesn't let Worship Badi use PowerPoint",
            PowerPointTrouble::DidntOpen => "PowerPoint didn't open the file",
            PowerPointTrouble::Gone => "PowerPoint closed or didn't start",
        })
    }
}

/// Blocks until `pdf` is written, fails or is cancelled. The error's chain tells some failures apart: a `PowerPointTrouble`, or
/// an `io::Error`, `TimedOut` or `ResourceBusy` for a PowerPoint that is open and answers nobody. `work` is an empty private
/// folder. `deck` has a name no other open presentation has.
pub fn convert_deck(
    with: DeckConverter,
    deck: &std::path::Path,
    pdf: &std::path::Path,
    work: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> anyhow::Result<()> {
    match with {
        DeckConverter::PowerPoint => powerpoint::convert(deck, pdf, cancel),
        DeckConverter::LibreOffice => libreoffice::convert(deck, pdf, work, cancel),
    }
}

/// The system's settings where `PowerPointTrouble::NotAllowed` is given. macOS alone asks for one.
pub fn open_permissions() {
    #[cfg(target_os = "macos")]
    powerpoint::open_permissions();
}

/// Presentations are made into slides by PowerPoint too, where it is installed.
pub const POWERPOINT: bool = cfg!(any(target_os = "windows", target_os = "macos"));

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

/// A file, picked in the folder `start` where the system's picker can be told one: GPUI's can't.
#[cfg(not(target_os = "macos"))]
pub fn pick_file(_start: Option<&std::path::Path>, prompt: gpui_kit::SharedString, cx: &gpui_kit::App) -> Picked {
    cx.prompt_for_paths(one_file(prompt))
}

pub type Picked = futures::channel::oneshot::Receiver<anyhow::Result<Option<Vec<std::path::PathBuf>>>>;

fn one_file(prompt: gpui_kit::SharedString) -> gpui_kit::PathPromptOptions {
    gpui_kit::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some(prompt) }
}

/// `relaunch` starts the next copy once this one has gone.
#[cfg(not(target_os = "windows"))]
pub fn wait_for_the_one_before() {}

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

/// macOS' own asks for what the first window needs, off the main thread.
#[cfg(not(target_os = "macos"))]
pub fn warm_up() {}

/// macOS' own draws large letters whole.
#[cfg(not(target_os = "macos"))]
pub fn application() -> gpui_kit::Application {
    gpui_kit::application()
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

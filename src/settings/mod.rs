//! The Settings window (⌘,): general options and the theme editor.
use gpui_kit::*;

/// Which page the window opens on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    General,
    /// The themes page, with this theme selected for editing (None = keep the selection).
    Themes(Option<i64>),
}

/// Opens the Settings window on `section`, or brings it forward if it is already open.
/// Reads and writes through the `Library` global.
pub fn open(section: Section, cx: &mut App) {
    // Stub until the settings task lands.
    let _ = (section, cx);
}

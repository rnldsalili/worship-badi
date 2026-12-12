//! The library and preferences shared by the operator and settings windows.
use crate::db::Db;
use crate::theme::Theme;
use anyhow::Result;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;

/// Preferences both windows use. Whoever changes one saves it to the database first, then
/// updates this entity and calls `cx.notify()`; the operator observes it and redraws.
#[derive(Clone, Default)]
pub struct Prefs {
    /// Every theme, in `Db::themes` order.
    pub themes: Vec<Arc<Theme>>,
    /// Default theme for songs without their own (`song_theme` setting).
    pub song_theme: Option<i64>,
    /// Theme for Bible passages (`bible_theme` setting).
    pub bible_theme: Option<i64>,
    /// Most lines on a song slide; 0 = no limit (`max_lines` setting).
    pub max_lines: usize,
    /// CCLI licence number for the copyright line (`ccli_licence` setting).
    pub ccli_licence: String,
}

impl Prefs {
    pub fn load(db: &Db) -> Result<Prefs> {
        let setting = |key| db.setting(key).ok().flatten();
        Ok(Prefs {
            themes: db.themes()?.into_iter().map(Arc::new).collect(),
            song_theme: setting("song_theme").and_then(|v| v.parse().ok()),
            bible_theme: setting("bible_theme").and_then(|v| v.parse().ok()),
            max_lines: setting("max_lines").and_then(|v| v.parse().ok()).unwrap_or(4),
            ccli_licence: setting("ccli_licence").unwrap_or_default(),
        })
    }
}

/// App-wide handles, set once in `main` before any window opens.
pub struct Library {
    pub db: Rc<Db>,
    pub prefs: Entity<Prefs>,
}

impl Global for Library {}

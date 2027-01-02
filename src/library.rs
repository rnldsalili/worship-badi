use crate::db::Db;
use crate::theme::Theme;
use anyhow::Result;
use gpui_kit::*;
use std::rc::Rc;
use std::sync::Arc;

/// Whoever changes one saves it to the database first, then updates this entity and calls `cx.notify()`.
#[derive(Clone, Default)]
pub struct Prefs {
    pub themes: Vec<Arc<Theme>>,
    pub song_theme: Option<i64>,
    pub bible_theme: Option<i64>,
    /// 0 = no limit.
    pub max_lines: usize,
    pub ccli_licence: String,
    pub logo_theme: Option<i64>,
    pub overlay: crate::layers::Overlay,
    pub captions: crate::layers::CaptionStyle,
    /// The first is the audience output; never empty once loaded.
    pub outputs: Vec<crate::outputs::Output>,
    pub looks: Vec<crate::outputs::Look>,
    pub remote: bool,
    /// None = chosen automatically.
    pub remote_port: Option<u16>,
    /// Empty until the server first starts.
    pub remote_pin: String,
    pub remote_words: bool,
    /// People's phones get the words while the output is hidden too: a church without a projector.
    pub remote_words_hidden: bool,
    /// What those phones start with, one of `remote::wire::COLORS`, until a person picks their own.
    pub remote_words_colors: &'static str,
    /// Shown on them while there are no words; empty = none.
    pub church_name: String,
}

pub fn use_theme(db: &Db, prefs: &Entity<Prefs>, key: &str, id: i64, cx: &mut App) -> Result<()> {
    db.set_setting(key, &id.to_string())?;
    prefs.update(cx, |p, cx| {
        match key {
            "song_theme" => p.song_theme = Some(id),
            _ => p.bible_theme = Some(id),
        }
        cx.notify();
    });
    Ok(())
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
            logo_theme: setting("logo_theme").and_then(|v| v.parse().ok()),
            overlay: crate::layers::Overlay::parse(setting("overlay").as_deref(), &db.media_dir()),
            captions: crate::layers::CaptionStyle::parse(setting("captions").as_deref()),
            outputs: crate::outputs::parse_outputs(setting("outputs").as_deref(), setting("output_display").as_deref()),
            looks: crate::outputs::parse_looks(setting("looks").as_deref()),
            remote: setting("remote").as_deref() == Some("on"),
            remote_port: setting("remote_port").and_then(|v| v.trim().parse().ok()).filter(|&p: &u16| p > 0),
            remote_pin: setting("remote_pin").unwrap_or_default(),
            remote_words: setting("remote_words").as_deref() == Some("on"),
            remote_words_hidden: setting("remote_words_hidden").as_deref() == Some("on"),
            remote_words_colors: crate::remote::wire::colors(setting("remote_words_colors").as_deref()),
            church_name: setting("church_name").unwrap_or_default(),
        })
    }

    pub fn all_looks(&self) -> Vec<crate::outputs::Look> {
        crate::outputs::all_looks(&self.looks, &self.themes)
    }

    pub fn logo(&self) -> Option<Arc<Theme>> {
        self.themes.iter().find(|t| Some(t.id) == self.logo_theme).cloned()
    }
}

/// App-wide handles, set once in `main` before any window opens.
pub struct Library {
    pub db: Rc<Db>,
    pub prefs: Entity<Prefs>,
}

impl Global for Library {}

/// Removed id → kept id. The operator takes it when the prefs change.
#[derive(Default)]
pub struct MergedSongs(pub std::collections::HashMap<i64, i64>);

impl Global for MergedSongs {}

/// The operator takes them when the prefs change: what it holds of them is out of date.
#[derive(Default)]
pub struct ChangedSongs(pub Vec<i64>);

impl Global for ChangedSongs {}

/// The operator's window, for a question whose own window (Settings) closed before it could be asked.
pub struct OperatorWindow(pub AnyWindowHandle);

impl Global for OperatorWindow {}

/// Set when Settings added a file to the media bin: the operator, which observes it, reads the bin again.
pub struct MediaAdded;

impl Global for MediaAdded {}

#[cfg(test)]
mod tests {
    use super::Prefs;
    use crate::theme::Theme;
    use std::sync::Arc;

    #[test]
    fn logo_is_none_until_set_and_after_its_theme_is_deleted() {
        let themes = vec![Arc::new(Theme { id: 4, ..Theme::default() })];
        let prefs = |logo_theme| Prefs { themes: themes.clone(), logo_theme, ..Prefs::default() };
        assert!(prefs(None).logo().is_none());
        assert_eq!(prefs(Some(4)).logo().map(|t| t.id), Some(4));
        assert!(prefs(Some(9)).logo().is_none());
    }
}

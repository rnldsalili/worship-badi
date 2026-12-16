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
    /// Theme whose background is the logo screen (`logo_theme` setting); None = no logo set.
    pub logo_theme: Option<i64>,
    /// The corner overlay's image and placement (`overlay` setting), image resolved in `media/`.
    pub overlay: crate::layers::Overlay,
    /// How live captions look (`captions` setting).
    pub captions: crate::layers::CaptionStyle,
    /// Every output window, the first being the audience output (`outputs` setting); never empty
    /// once loaded.
    pub outputs: Vec<crate::outputs::Output>,
    /// The user's own looks, after the built-in ones (`looks` setting).
    pub looks: Vec<crate::outputs::Look>,
    /// The local-network server for phones and screens is on (`remote` setting, `on`; off by default).
    pub remote: bool,
    /// Its port as typed under Advanced (`remote_port` setting); None = chosen by itself.
    pub remote_port: Option<u16>,
    /// The six digits a phone signs in to the remote with (`remote_pin` setting); empty until the server is first on.
    pub remote_pin: String,
    /// People's phones may follow the words on the server's `/words` page (`remote_words` setting, `on`; off by default).
    pub remote_words: bool,
}

/// Makes theme `id` the one for songs (`key` `song_theme`) or for Bible passages (`bible_theme`): saved, then
/// `Prefs` follows, whose observer restyles the output. Settings → Themes, the theme menu and a phone share it.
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
        })
    }

    /// Every look an output can take: the built-in ones, then the user's.
    pub fn all_looks(&self) -> Vec<crate::outputs::Look> {
        crate::outputs::all_looks(&self.looks, &self.themes)
    }

    /// The logo theme, while one is set and still exists.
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

/// Songs merged away in Settings → Library → Find duplicates, by removed id → kept id. The operator
/// takes it when the prefs change, to move what it holds of a removed song to the kept one.
#[derive(Default)]
pub struct MergedSongs(pub std::collections::HashMap<i64, i64>);

impl Global for MergedSongs {}

/// Songs that an import gave new words, or Settings an older version back. The operator takes them when the prefs change:
/// what it holds of them is out of date.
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

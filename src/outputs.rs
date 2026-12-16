//! Outputs and looks: every window that shows the shared `Live`, and how each one draws it. Pure
//! and tested; the operator opens the windows (operator/output_window.rs) and Settings → Outputs
//! edits both lists (`outputs` and `looks` settings).
use crate::layers::Layers;
use crate::output::{Live, SECONDARY};
use crate::theme::{Background, Theme};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use gpui_kit::SharedString;
use std::sync::Arc;

// The built-in looks' names are saved in `outputs` as they are; only their display is translated
// (`look_label`).
/// The look every output starts with: the slides as they are.
pub const FULL: &str = tk!("Full");
/// Also what the page for a video stream draws the words as ([remote](crate::remote)).
pub const LOWER_THIRD: &str = tk!("Lower third on green");
const TEXT_ONLY: &str = tk!("Text only");
/// The preset theme "Lower third on green" draws in, found by name: renamed or deleted, the look
/// keeps the slide's own theme.
const LOWER_THIRD_THEME: &str = "Lower third";
const BUILT_IN: [&str; 3] = [FULL, LOWER_THIRD, TEXT_ONLY];
/// OBS's chroma key presets, so the key colour matches the filter's without typing a value.
/// Names are translation keys.
pub const KEY_COLOURS: [(u32, &str); 3] = [(0x00ff00, tk!("Green")), (0x0000ff, tk!("Blue")), (0xff00ff, tk!("Magenta"))];

/// Where an output shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// Borderless over a display, by UUID. None = the first display that is neither the
    /// operator's nor another output's.
    Display(Option<String>),
    /// An ordinary titled window with a 16:9 picture, for screen capture (OBS window capture).
    Window,
}

impl Default for Target {
    fn default() -> Self {
        Target::Display(None)
    }
}

/// One output (`outputs` setting). The first is the audience output from before there were several.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub name: String,
    pub target: Target,
    pub enabled: bool,
    /// The look's name; unknown = `FULL`.
    pub look: String,
}

impl Default for Output {
    fn default() -> Self {
        Self { name: "Main".into(), target: Target::default(), enabled: true, look: FULL.into() }
    }
}

impl Output {
    /// The display it wants while enabled: Some(None) = any free one. None = a window, or off.
    pub fn display(&self) -> Option<Option<&str>> {
        match &self.target {
            Target::Display(uuid) if self.enabled => Some(uuid.as_deref()),
            _ => None,
        }
    }
}

/// What a look draws behind the slide.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backdrop {
    /// The theme's colour, image or video.
    #[default]
    Theme,
    Black,
    /// The look's `chroma` colour, for a chroma-key filter.
    Chroma,
    /// Nothing: the window is clear, and a window capture sees alpha.
    Transparent,
}

impl Backdrop {
    /// With translation keys for their names (`t!(label)` shows one).
    pub const ALL: [(Backdrop, &str); 4] = [
        (Backdrop::Theme, tk!("As the theme says")),
        (Backdrop::Black, tk!("Black")),
        (Backdrop::Chroma, tk!("Chroma key")),
        (Backdrop::Transparent, tk!("Transparent")),
    ];

    /// The name's translation key.
    pub fn label(self) -> &'static str {
        Self::ALL.iter().find(|(b, _)| *b == self).map_or("", |(_, l)| l)
    }

    /// A key colour or alpha, which Black must not cover with black.
    fn keyed(self) -> bool {
        matches!(self, Backdrop::Chroma | Backdrop::Transparent)
    }
}

/// How an output draws the shared `Live` (`looks` setting, plus the built-in ones).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub name: String,
    /// Theme id drawn instead of the slide's own; None, or a deleted theme, = the slide's.
    pub theme: Option<i64>,
    /// Theme id for Bible passages; None, or a deleted theme, = as `theme`.
    pub bible_theme: Option<i64>,
    /// The most rows a slide's text takes, its lines joined to as many; 0 = as the slide. Never a passage's.
    pub max_lines: u8,
    pub background: Backdrop,
    /// 0xRRGGBB behind the slide for `Backdrop::Chroma`.
    pub chroma: u32,
    pub text: bool,
    /// A media-bin picture, PDF page or video (`Live.media`).
    pub media: bool,
    pub message: bool,
    pub overlay: bool,
    pub captions: bool,
}

impl Default for Look {
    /// "Full": everything, as the slide's theme says.
    fn default() -> Self {
        Self {
            name: FULL.into(),
            theme: None,
            bible_theme: None,
            max_lines: 0,
            background: Backdrop::Theme,
            chroma: KEY_COLOURS[0].0,
            text: true,
            media: true,
            message: true,
            overlay: true,
            captions: true,
        }
    }
}

impl Look {
    /// `live` as this look draws it, so the output keeps one drawing path. Black on a key colour or
    /// alpha empties the picture instead of covering the camera with black.
    pub fn apply(&self, live: &Live, themes: &[Arc<Theme>]) -> Live {
        let by_id = |id: Option<i64>| themes.iter().find(|t| Some(t.id) == id);
        let passage = by_id(self.bible_theme).filter(|_| live.prose);
        let theme = passage.or_else(|| by_id(self.theme)).unwrap_or(&live.theme);
        let fill = match self.background {
            Backdrop::Theme => None,
            // Transparent: the output draws no background at all (`OutputView::new`'s `clear`).
            Backdrop::Black | Backdrop::Transparent => Some(0x000000),
            Backdrop::Chroma => Some(self.chroma),
        };
        let theme = match fill {
            None => theme.clone(),
            Some(c) => Arc::new(Theme { background: Background::Color(c), dim: 0.0, ..(**theme).clone() }),
        };
        let gone = self.background.keyed() && live.black;
        let l = &live.layers;
        let rows = if live.prose { 0 } else { self.max_lines };
        Live {
            text: if self.text && !gone { joined(&live.text, rows) } else { "".into() },
            group: if rows == 0 { live.group.clone() } else { live.group.iter().map(|text| joined(text, rows)).collect() },
            rows,
            theme,
            black: live.black && !gone,
            test_pattern: live.test_pattern && !gone,
            media: live.media.clone().filter(|_| self.media && !gone),
            layers: Layers {
                message: l.message.clone().filter(|_| self.message && !gone),
                overlay: l.overlay.clone().filter(|_| self.overlay && !gone),
                captions: l.captions.clone().filter(|_| self.captions && !gone),
                // A fixed background has nothing to clear.
                hide_background: l.hide_background && fill.is_none(),
            },
            ..live.clone()
        }
    }
}

/// `text` with its lines joined ("one / two") into at most `max`, 0 = any number, shared out as `song::split` shares
/// them: 5 into 2 is 3 + 2. A line and its second-language lines count as one and join language by language.
fn joined(text: &SharedString, max: u8) -> SharedString {
    let max = usize::from(max);
    if max == 0 || text.lines().count() <= max {
        return text.clone();
    }
    // Each line with its second-language lines.
    let mut lines: Vec<[Vec<&str>; 2]> = vec![];
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        match (line.strip_prefix(SECONDARY), lines.last_mut()) {
            (Some(second), Some(above)) => above[1].push(second),
            (Some(second), None) => lines.push([vec![], vec![second]]),
            (None, _) => lines.push([vec![line], vec![]]),
        }
    }
    if lines.len() <= max {
        return text.clone();
    }
    let (base, extra, mut rest) = (lines.len() / max, lines.len() % max, &lines[..]);
    let mut out: Vec<String> = vec![];
    for i in 0..max {
        let (row, tail) = rest.split_at(base + usize::from(i < extra));
        rest = tail;
        for (language, mark) in ["".into(), SECONDARY.to_string()].into_iter().enumerate() {
            let parts: Vec<&str> = row.iter().flat_map(|l| &l[language]).map(|l| l.trim()).collect();
            if !parts.is_empty() {
                out.push(mark + &parts.join(" / "));
            }
        }
    }
    out.join("\n").into()
}

/// The built-in looks then the user's own, so a name finds the same look everywhere.
pub fn all_looks(own: &[Look], themes: &[Arc<Theme>]) -> Vec<Look> {
    let lower_third = themes.iter().find(|t| t.name == LOWER_THIRD_THEME).map(|t| t.id);
    let builtin = [
        Look::default(),
        Look {
            name: LOWER_THIRD.into(),
            theme: lower_third,
            background: Backdrop::Chroma,
            media: false,
            message: false,
            overlay: false,
            ..Look::default()
        },
        Look {
            name: TEXT_ONLY.into(),
            background: Backdrop::Black,
            media: false,
            message: false,
            overlay: false,
            captions: false,
            ..Look::default()
        },
    ];
    builtin.into_iter().chain(own.iter().cloned()).collect()
}

/// Whether `name` is one of the looks the app comes with, which can't be edited.
pub fn built_in(name: &str) -> bool {
    BUILT_IN.contains(&name)
}

/// A look's name as shown: a built-in look's in the app's language, the user's own as typed.
pub fn look_label(name: &str) -> Cow<'_, str> {
    if built_in(name) { t!(name) } else { name.into() }
}

/// The look called `name` in `all_looks`, else "Full".
pub fn find<'a>(looks: &'a [Look], name: &str) -> &'a Look {
    looks.iter().find(|l| l.name == name).unwrap_or(&looks[0])
}

/// The output whose window plays a media video's sound: the first enabled one on a display, else
/// the first enabled window. The others mirror it silently.
pub fn sound_output(outputs: &[Output]) -> Option<usize> {
    outputs.iter().position(|o| o.display().is_some()).or_else(|| outputs.iter().position(|o| o.enabled))
}

/// The `outputs` setting. Missing, unreadable or empty: one output on the display the older
/// `output_display` setting names, so a library from before outputs shows no change.
pub fn parse_outputs(json: Option<&str>, output_display: Option<&str>) -> Vec<Output> {
    let outputs: Vec<Output> =
        json.and_then(|j| serde_json::from_str(j).inspect_err(|e| log::error!("outputs setting: {e}")).ok()).unwrap_or_default();
    if outputs.is_empty() {
        let uuid = output_display.filter(|u| !u.is_empty()).map(String::from);
        return vec![Output { target: Target::Display(uuid), ..Output::default() }];
    }
    let named = |(i, o): (usize, Output)| match o.name.trim().is_empty() {
        true => Output { name: format!("Output {}", i + 1), ..o },
        false => o,
    };
    outputs.into_iter().enumerate().map(named).collect()
}

/// The `looks` setting: the user's own looks; unreadable = none. Outputs name their look, so a look
/// without a name, or named like a built-in or an earlier look, is dropped.
pub fn parse_looks(json: Option<&str>) -> Vec<Look> {
    let looks: Vec<Look> =
        json.and_then(|j| serde_json::from_str(j).inspect_err(|e| log::error!("looks setting: {e}")).ok()).unwrap_or_default();
    let mut seen: Vec<String> = BUILT_IN.map(String::from).to_vec();
    looks
        .into_iter()
        .filter(|l| {
            let fresh = !l.name.trim().is_empty() && !seen.contains(&l.name);
            seen.push(l.name.clone());
            fresh
        })
        .collect()
}

/// A setting's JSON for the outputs or looks.
pub fn to_setting<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).expect("plain data serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layers::{Message, MessageStyle, Overlay};
    use crate::media::{Shown, Source};

    /// A slide with everything up: text, a video, message, overlay and Clear background.
    fn busy() -> Live {
        let video = Shown { name: "v".into(), source: Source::Video("/m/a.mp4".into()), fill: false, repeat: false, take: 2 };
        let message = Message { text: "Car".into(), style: MessageStyle::default(), since: std::time::Instant::now() };
        Live {
            text: "Amazing grace".into(),
            theme: Arc::new(Theme { id: 1, background: Background::Video("/m/loop.mp4".into()), dim: 0.3, ..Theme::default() }),
            media: Some(Arc::new(video)),
            layers: Layers {
                message: Some(Arc::new(message)),
                overlay: Some(Arc::new(Overlay::default())),
                hide_background: true,
                captions: None,
            },
            ..Live::default()
        }
    }

    fn themes() -> Vec<Arc<Theme>> {
        vec![Arc::new(Theme { id: 7, name: "Lower third".into(), max_text_size: 6.0, ..Theme::default() })]
    }

    #[test]
    fn full_draws_the_slide_as_it_is() {
        let looks = all_looks(&[], &themes());
        let live = busy();
        assert!(find(&looks, FULL).apply(&live, &themes()) == live);
        assert!(find(&looks, FULL).apply(&Live { black: true, ..live.clone() }, &themes()).black);
        // An unknown name is Full.
        assert_eq!(find(&looks, "Gone").name, FULL);
    }

    #[test]
    fn lower_third_on_green_keys_out_everything_but_the_words() {
        let looks = all_looks(&[], &themes());
        let look = find(&looks, LOWER_THIRD);
        let shown = look.apply(&busy(), &themes());
        assert_eq!(shown.text, "Amazing grace");
        assert_eq!((shown.theme.id, shown.theme.max_text_size), (7, 6.0));
        assert_eq!((&shown.theme.background, shown.theme.dim), (&Background::Color(0x00ff00), 0.0));
        assert!(shown.media.is_none() && shown.layers.message.is_none() && shown.layers.overlay.is_none());
        assert!(!shown.layers.hide_background);
        // Black empties the picture to green rather than covering the camera.
        let black = look.apply(&Live { black: true, ..busy() }, &themes());
        assert!(!black.black && black.text.is_empty());
        assert_eq!(black.theme.background, Background::Color(0x00ff00));
        // No "Lower third" theme: the slide's own, still on green.
        let plain = find(&all_looks(&[], &[]), LOWER_THIRD).apply(&busy(), &[]);
        assert_eq!((plain.theme.id, &plain.theme.background), (1, &Background::Color(0x00ff00)));
    }

    #[test]
    fn text_only_is_the_words_on_black() {
        let looks = all_looks(&[], &themes());
        let shown = find(&looks, TEXT_ONLY).apply(&busy(), &themes());
        assert_eq!((shown.text.as_ref(), shown.theme.id), ("Amazing grace", 1));
        assert_eq!(shown.theme.background, Background::Color(0x000000));
        assert!(shown.media.is_none() && shown.layers.message.is_none() && shown.layers.overlay.is_none());
        // Black still fades to black: nothing is keyed here.
        assert!(find(&looks, TEXT_ONLY).apply(&Live { black: true, ..busy() }, &themes()).black);
    }

    #[test]
    fn transparent_and_custom_looks() {
        let clear = Look { name: "Stream".into(), background: Backdrop::Transparent, theme: Some(99), ..Look::default() };
        let shown = clear.apply(&busy(), &themes());
        // A deleted theme falls back to the slide's.
        assert_eq!(shown.theme.id, 1);
        assert!(shown.media.is_some() && !shown.layers.hide_background);
        assert!(clear.apply(&Live { black: true, ..busy() }, &themes()).media.is_none());
        let no_text = Look { text: false, ..Look::default() }.apply(&busy(), &themes());
        assert!(no_text.text.is_empty() && no_text.media.is_some());
    }

    #[test]
    fn passages_take_the_looks_bible_theme() {
        let themes: Vec<_> = [7, 8].map(|id| Arc::new(Theme { id, ..Theme::default() })).to_vec();
        let look = Look { theme: Some(7), bible_theme: Some(8), ..Look::default() };
        let song = busy();
        let passage = Live { prose: true, ..busy() };
        let drawn = |look: &Look, live: &Live| look.apply(live, &themes).theme.id;
        assert_eq!((drawn(&look, &song), drawn(&look, &passage)), (7, 8));
        // Cleared by Clear all, the passage's background stays.
        assert_eq!(drawn(&look, &crate::layers::clear_all(&passage)), 8);
        // None or deleted: the look's theme, then the slide's own.
        assert_eq!(drawn(&Look { bible_theme: None, ..look.clone() }, &passage), 7);
        assert_eq!(drawn(&Look { bible_theme: Some(99), ..look.clone() }, &passage), 7);
        assert_eq!(drawn(&Look { bible_theme: Some(99), theme: None, ..look }, &passage), 1);
        // A look saved before it existed.
        let old = &parse_looks(Some(r#"[{"name":"Old","theme":7}]"#))[0];
        assert_eq!((old.bible_theme, old.max_lines), (None, 0));
    }

    #[test]
    fn a_look_joins_lines_to_its_most() {
        let drawn = |max_lines: u8, live: &Live| Look { max_lines, ..Look::default() }.apply(live, &[]);
        let slide = |text: &str| Live { text: text.into(), ..Live::default() };
        let text = |max_lines: u8, text: &str| drawn(max_lines, &slide(text)).text.to_string();
        assert_eq!(text(2, "a\nb\nc\nd"), "a / b\nc / d");
        assert_eq!(text(2, "a\nb\nc\nd\ne"), "a / b / c\nd / e");
        assert_eq!(text(1, "a\nb\nc"), "a / b / c");
        assert_eq!(text(3, "a\nb"), "a\nb");
        assert_eq!(text(2, ""), "");
        // A line and its translation are one, also where a line has none; each language joins with its own.
        assert_eq!(text(2, "a\n\u{1f}A\nb\n\u{1f}B"), "a\n\u{1f}A\nb\n\u{1f}B");
        assert_eq!(text(2, "a\n\u{1f}A\nb\n\u{1f}B\nc\nd\n\u{1f}D"), "a / b\n\u{1f}A / B\nc / d\n\u{1f}D");
        // The group joins alike, so one size still fits every slide.
        let song = Live { group: ["a\nb\nc\nd".into(), "e".into()].into(), ..slide("e") };
        let shown = drawn(2, &song);
        assert_eq!((&shown.group[..], shown.rows), (&["a / b\nc / d".into(), "e".into()][..], 2));
        // No limit, or a passage: the slide as it is.
        assert!(drawn(0, &song) == song);
        let passage = Live { prose: true, ..song };
        assert!(drawn(2, &passage) == passage);
    }

    #[test]
    fn outputs_setting_migrates_and_falls_back() {
        // Before outputs: the saved display becomes the first output's.
        let migrated = parse_outputs(None, Some("PROJ-UUID"));
        assert_eq!(migrated, vec![Output { target: Target::Display(Some("PROJ-UUID".into())), ..Output::default() }]);
        assert_eq!(parse_outputs(None, None)[0].target, Target::Display(None));
        assert_eq!(parse_outputs(None, Some(""))[0].target, Target::Display(None));
        // Unreadable or empty: the same fallback, never no output at all.
        assert_eq!(parse_outputs(Some("{oops"), Some("PROJ-UUID")), migrated);
        assert_eq!(parse_outputs(Some("[]"), Some("PROJ-UUID")), migrated);
        // Saved: read as written, missing fields defaulted, blank names filled.
        let saved = r#"[{"name":"Main","target":{"display":"A"},"enabled":true,"look":"Full"},
                        {"name":" ","target":"window","look":"Lower third on green"},{"enabled":false}]"#;
        let outputs = parse_outputs(Some(saved), Some("PROJ-UUID"));
        assert_eq!(outputs[0].target, Target::Display(Some("A".into())));
        assert_eq!((outputs[1].name.as_str(), &outputs[1].target, outputs[1].enabled), ("Output 2", &Target::Window, true));
        assert_eq!((outputs[2].name.as_str(), outputs[2].enabled, outputs[2].look.as_str()), ("Main", false, FULL));
        assert_eq!(parse_outputs(Some(&to_setting(&outputs)), None), outputs);
    }

    #[test]
    fn looks_setting_drops_nameless_and_clashing_looks() {
        let json = r#"[{"name":"Blue key","background":"chroma","chroma":255,"overlay":false},
                       {"name":"Full"},{"name":""},{"name":"Blue key"},{"name":"Lobby","background":"sparkles"}]"#;
        // One bad value makes the setting unreadable: none rather than a guess.
        assert!(parse_looks(Some(json)).is_empty());
        let json = json.replace("sparkles", "black");
        let looks = parse_looks(Some(&json));
        assert_eq!(looks.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Blue key", "Lobby"]);
        assert_eq!((looks[0].background, looks[0].chroma, looks[0].overlay, looks[0].text), (Backdrop::Chroma, 255, false, true));
        assert!(parse_looks(None).is_empty() && parse_looks(Some("nope")).is_empty());
        assert_eq!(parse_looks(Some(&to_setting(&looks))), looks);
        assert!(built_in(FULL) && !built_in("Lobby"));
    }

    #[test]
    fn exactly_one_output_plays_the_sound() {
        let output = |target: Target, enabled| Output { target, enabled, ..Output::default() };
        let stream = output(Target::Window, true);
        let main = output(Target::Display(Some("A".into())), true);
        let lobby = output(Target::Display(None), true);
        // The first enabled output on a display, even after a window.
        assert_eq!(sound_output(&[stream.clone(), main.clone(), lobby.clone()]), Some(1));
        assert_eq!(sound_output(&[output(Target::Display(Some("A".into())), false), stream.clone(), lobby]), Some(2));
        // Only windows: the first enabled one. Nothing enabled: no sound.
        assert_eq!(sound_output(&[output(Target::Window, false), stream]), Some(1));
        assert_eq!(sound_output(&[output(Target::Window, false)]), None);
    }
}

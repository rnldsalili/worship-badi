//! What the server sends: small JSON messages the pages draw (send state, not pixels). Plain data, filled by
//! the operator (`Operator::stage_wire`); the main thread serializes one per change and the server shares it.
//! Times are ms on the operator's clock (`super::ms`), which each stream hears as it opens (`now`) and with each `ping`,
//! so a page with a wrong clock still ticks timers right.
use crate::output::{self, SECONDARY};
use crate::theme::{CaptionPosition, HAlign, Outline, Shadow, Theme, VAlign};
use serde::Serialize;

/// One `stage` event: what the wired stage display shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stage {
    /// `lyrics`, `large`, `next`, `timer`, `chords`, `song` or `song_chords`: the `stage_layout` setting's values.
    pub layout: &'static str,
    /// The languages shown of slides in two, `both`, `first` or `second`: the `stage_language` setting's values. The
    /// lines sent are always both, so a device can choose for itself.
    pub language: &'static str,
    /// The live item's title and section: "Amazing Grace · Verse 1".
    pub title: String,
    /// Practice mode: the audience sees none of this.
    pub practice: bool,
    /// What the audience sees instead of the words: `black`, `logo` or `cleared`.
    pub badge: Option<&'static str>,
    /// The audience message on screen.
    pub on_screen: Option<String>,
    pub now_slide: Slide,
    pub next_slide: Slide,
    pub next_section: String,
    /// The service item that comes next, with its planned length ("Offering · 5 min").
    pub next_item: String,
    /// A live countdown's end.
    pub countdown: Option<i64>,
    /// A media video's or audio's time left, a slide show's next slide.
    pub media: Vec<Clock>,
    /// The loaded service item's planned end: amber in its last minute, red past it.
    pub item_end: Option<i64>,
    pub service: Option<Watch>,
    pub sermon: Option<Watch>,
    /// The sermon's target in minutes: amber in its last 5, red past it.
    pub sermon_minutes: u32,
    /// The band's transpose, shown in the layouts with chords.
    pub transpose: i32,
    /// For *Whole song*: the `token` of the `song` this slide is in, and the slide. A page draws the two together only
    /// when they match. None while nothing of an item with words is on screen, or no screen is connected.
    pub at: Option<(u32, usize)>,
    /// The time of day as the operator's computer writes it ("9:41 AM"): a TV with a wrong clock shows the right time.
    /// Sent as its own `clock` event (a JSON string), so a new minute doesn't send the slides again.
    #[serde(skip)]
    pub clock: String,
    /// The band's note on the item on screen. Sent as its own `note` event (a JSON string), to stage screens only: a
    /// phone gets `stage` too, and never this.
    #[serde(skip)]
    pub note: String,
    /// The stage message and its number: a new number flashes again.
    pub message: Option<(String, usize)>,
    /// Sent as its own `captions` event (null when off), as each word comes.
    #[serde(skip)]
    pub captions: Option<Captions>,
    /// The interface language and the pages' build: a page made for others reloads.
    pub lang: String,
    pub v: u32,
}

/// A slide as the stage shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Slide {
    /// Each line, and whether it is a second-language line (drawn smaller and in italics under its line).
    pub lines: Vec<(String, bool)>,
    /// A running countdown's end: the page shows its time left in place of the lines.
    pub count: Option<i64>,
    /// A Bible passage: its lines wrap whenever that sets the text bigger.
    pub prose: bool,
    /// The Chords layout's lines, when the slide has chords: in every layout, since a device can choose its own.
    pub chords: Option<Vec<ChordLine>>,
    /// How a device spells them moved by its own steps: `chords::flats_by_step`.
    pub flats: u16,
}

/// `song`, for stage screens only: the slides of the item on screen, for *Whole song* with and without chords. Sent when
/// they change, so a new slide sends only `Stage::at`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Song {
    /// Names exactly these slides.
    pub token: u32,
    pub slides: Vec<SongSlide>,
}

impl Song {
    pub fn new(slides: Vec<SongSlide>) -> Song {
        // Of all that is sent: a page draws its slides again only when the token changes, so new chords must change it.
        let all = serde_json::to_vec(&slides).unwrap_or_default();
        Song { token: fold(super::http::fnv(&all, 0xcbf2_9ce4_8422_2325)), slides }
    }
}

/// A slide of `Song`: its section label and lines, each with whether it is a second-language one; with chords, then its
/// `Slide::chords` and `Slide::flats`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SongSlide {
    Words(String, Vec<(String, bool)>),
    Chart(String, Vec<(String, bool)>, Vec<ChordLine>, u16),
}

impl SongSlide {
    pub fn new(label: &str, text: &str, chart: Option<(Vec<ChordLine>, u16)>) -> SongSlide {
        let (label, lines) = (label.to_string(), text_lines(text));
        match chart {
            Some((chords, flats)) => SongSlide::Chart(label, lines, chords, flats),
            None => SongSlide::Words(label, lines),
        }
    }
}

/// Names a title with exactly these slides.
fn token(title: &str, slides: &[(impl AsRef<str>, impl AsRef<str>)]) -> u32 {
    let mut hash = super::http::fnv(title.as_bytes(), 0xcbf2_9ce4_8422_2325);
    for (label, text) in slides {
        hash = super::http::fnv(text.as_ref().as_bytes(), super::http::fnv(label.as_ref().as_bytes(), hash ^ 0x1f));
    }
    fold(hash)
}

/// A line of the Chords layout: words of (chord, text) parts that never wrap apart, each chord over the syllable it
/// starts on; or a row of chords alone. Split by `operator::chord_chart`, so no chord parsing lives in the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ChordLine {
    Words(Vec<Vec<(String, String)>>),
    /// A line of lyrics without chords.
    Plain(String),
    Chords(Vec<String>),
}

/// A count-up timer: started at `from` (running), or stopped at `ms`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Watch {
    Running { from: i64 },
    Paused { ms: i64 },
}

/// A media time left: `text` is its sentence in the interface language with `%{time}` in it; `end` while it plays,
/// else `left` in ms.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Clock {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<i64>,
}

/// Live captions, while Settings shows them on the stage display too.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Captions {
    pub text: String,
    /// Lines shown; older ones scroll off the top.
    pub lines: u8,
    /// Text size, % of the screen height.
    pub size: f32,
    pub top: bool,
    /// The strip behind the text, 0 to 1.
    pub opacity: f32,
}

/// Slide text as lines, each with whether it is a second-language one. None while a countdown runs: its text is its
/// time left, which the page ticks itself.
pub fn lines(live: &output::Live) -> Vec<(String, bool)> {
    if live.countdown.is_some() {
        return vec![];
    }
    text_lines(&live.text)
}

fn text_lines(text: &str) -> Vec<(String, bool)> {
    let line = |line: &str| match line.strip_prefix(SECONDARY) {
        Some(second) => (second.to_string(), true),
        None => (line.to_string(), false),
    };
    text.lines().map(line).collect()
}

/// `words`, for people's phones, and `stream`, for a video stream: what the audience sees as words, made from `Live`
/// alone. Anybody on the network may read it, so it never holds what `Live` knows beyond that: other slides (`group`),
/// file names, the theme's background.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Words {
    /// `words`, `picture` (a picture, PDF page or video covers them) or `nothing`.
    pub state: &'static str,
    /// Each line, and whether it is a second-language line.
    pub lines: Vec<(String, bool)>,
    /// A running countdown's end, on the clock of the `now` event: the page shows its time left in place of the lines.
    pub count: Option<i64>,
    pub prose: bool,
    /// The passage's reference.
    pub caption: String,
    /// The copyright line.
    pub footer: String,
    /// The audience message on screen.
    pub message: Option<String>,
    /// How the stream page draws them; None for phones, whose reader chooses.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    /// The interface language and the pages' build: a page made for others reloads.
    pub lang: String,
    pub v: u32,
}

/// A theme's text style and layout, picked field by field: the theme itself also names its background's file. Sizes
/// and margins are the theme's, in % of the screen.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Style {
    pub font: String,
    pub bold: bool,
    pub italic: bool,
    pub upper: bool,
    pub color: u32,
    pub size: f32,
    pub spacing: f32,
    pub align: HAlign,
    pub position: VAlign,
    pub margin_x: f32,
    pub margin_y: f32,
    pub shadow: Option<Shadow>,
    pub outline: Option<Outline>,
    pub caption_color: u32,
    pub caption_size: f32,
    pub caption_position: CaptionPosition,
    pub caption_align: HAlign,
    pub second_size: f32,
    pub second_color: u32,
    pub second_italic: bool,
    /// The item has a footer: its room stays free on the slides that don't show it.
    pub footer_room: bool,
}

impl Words {
    /// For people's phones: the copyright line under every slide, the audience message too.
    pub fn for_phones(live: &output::Live) -> Words {
        let words = Words::of(live);
        let footer = if words.state == "words" { live.item_footer.to_string() } else { String::new() };
        let message = live.layers.message.as_ref().filter(|_| !hidden(live)).map(|m| m.text.to_string());
        Words { footer, message, ..words }
    }

    /// For a video stream: `live` as its look draws it (`Look::apply`), with nothing but the words, the copyright
    /// line where the output shows it.
    pub fn for_stream(live: &output::Live) -> Words {
        let words = Words::of(live);
        let footer = if words.state == "words" { live.footer.to_string() } else { String::new() };
        Words { footer, style: Some(Style::of(&live.theme, output::footer_room(live))), ..words }
    }

    fn of(live: &output::Live) -> Words {
        let state = match () {
            _ if hidden(live) => "nothing",
            _ if live.media.is_some() => "picture",
            _ if live.text.trim().is_empty() => "nothing",
            _ => "words",
        };
        let empty = Words { state, lang: rust_i18n::locale().to_string(), v: super::http::VERSION, ..Words::default() };
        if state != "words" {
            return empty;
        }
        Words {
            lines: lines(live),
            count: live.countdown.map(super::ms),
            prose: live.prose,
            caption: live.caption.to_string(),
            ..empty
        }
    }
}

/// Black or the test pattern covers everything, message and captions too.
pub fn hidden(live: &output::Live) -> bool {
    live.black || live.test_pattern
}

impl Style {
    fn of(t: &Theme, footer_room: bool) -> Style {
        Style {
            font: t.font_family.trim().to_string(),
            bold: t.bold,
            italic: t.italic,
            upper: t.uppercase,
            color: t.text_color,
            size: t.max_text_size,
            spacing: t.line_spacing.max(0.5),
            align: t.align,
            position: t.position,
            margin_x: t.margin_x,
            margin_y: t.margin_y,
            shadow: t.shadow,
            outline: t.outline,
            caption_color: t.caption_color,
            caption_size: t.caption_size,
            caption_position: t.caption_position,
            caption_align: t.caption_align.unwrap_or(t.align),
            second_size: t.secondary_size.max(10.),
            second_color: t.secondary_color.unwrap_or(t.text_color),
            second_italic: t.secondary_italic,
            footer_room,
        }
    }
}

/// `live`, for signed-in phones only: where the loaded item stands, for the Live tab's slide list. The words on
/// screen and the BLACK/LOGO/CLEARED badge come with `stage`, which phones get too.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Live {
    /// The `token` of the `slides` this is about: a phone draws the two together only when they match.
    pub token: u32,
    pub live: Option<usize>,
    pub cue: Option<usize>,
    /// The output lock is on: the phone greys out what it would refuse.
    pub locked: bool,
}

/// `tools`, for signed-in phones only: what the Tools tab needs that `stage` doesn't carry (the timers and the stage
/// message come with `stage`).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Tools {
    pub overlay: bool,
    /// An overlay image is chosen in Settings, so Overlay has something to show.
    pub overlay_ready: bool,
    /// Live captions on the output; None where this computer has none, so the phone offers no button.
    pub captions: Option<bool>,
    /// The stage message presets, in the interface language, as the operator's *Stage message…* dialog has them.
    pub presets: Vec<String>,
    /// The most characters a typed text may have (`command::MAX_TEXT`).
    pub max_text: usize,
}

/// `themes`, for signed-in phones only: what the Tools tab's theme pickers offer. A phone only chooses among these.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Themes {
    /// Every theme as (id, name), in the computer's order.
    pub themes: Vec<(i64, String)>,
    /// The theme for songs and the one for Bible passages, as they apply.
    pub song: i64,
    pub bible: i64,
    /// The loaded service item, when it can have a theme of its own (a song item, a custom slide or countdown).
    pub item: Option<ItemTheme>,
}

/// The loaded service item's own theme.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ItemTheme {
    /// Its id in the service (`Row::id`).
    pub id: i64,
    pub title: String,
    /// Its own theme; None follows what `own` names.
    pub theme: Option<i64>,
    /// What no theme of its own is called: "The song's theme", "Default (Light)".
    pub own: String,
}

/// `slides`, for signed-in phones only: the loaded item's slides, sent when they change rather than at each slide.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Slides {
    /// Names exactly these slides: a slide jump carries it, so slide 5 of what is no longer loaded is refused.
    pub token: u32,
    pub title: String,
    pub subtitle: String,
    /// Each slide's section label ("Verse 1", "16") and its first words.
    pub slides: Vec<(String, String)>,
}

impl Slides {
    pub fn new(title: String, subtitle: String, slides: Vec<(String, String)>) -> Slides {
        Slides { token: token(&title, &slides), title, subtitle, slides }
    }
}

/// `service`, for signed-in phones only: the open service's list.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Service {
    /// Names exactly this list: a change from a phone carries it, so one made on what it no longer shows is
    /// refused (ids of removed items come back, so an id alone could name another item).
    pub version: u32,
    /// The service's name; empty while none is open.
    pub name: String,
    /// The item in the slide list, while it came from this service.
    pub loaded: Option<i64>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub id: i64,
    /// As the operator's list numbers it; None for a header, which is a divider.
    pub number: Option<usize>,
    pub title: String,
    pub detail: String,
    /// `song`, `passage`, `custom`, `countdown`, `media`, `header` or `unknown`.
    pub kind: &'static str,
    /// False when its song or translation is gone.
    pub available: bool,
}

impl Service {
    pub fn new(id: Option<i64>, name: String, loaded: Option<i64>, rows: Vec<Row>) -> Service {
        let mut hash = super::http::fnv(&id.unwrap_or(-1).to_le_bytes(), 0xcbf2_9ce4_8422_2325);
        for row in &rows {
            hash = super::http::fnv(&row.id.to_le_bytes(), hash);
            hash = super::http::fnv(row.title.as_bytes(), super::http::fnv(row.detail.as_bytes(), hash ^ 0x1f));
            hash = super::http::fnv(row.kind.as_bytes(), hash);
        }
        Service { version: fold(hash), name, loaded, rows }
    }
}

/// 64 bits to 32, which JavaScript reads exactly.
fn fold(hash: u64) -> u32 {
    (hash ^ (hash >> 32)) as u32
}

/// Keeps `next`'s media ends where `sent` had them while they moved less than a second: a playing file's end, worked
/// out from its position each time, wobbles by a frame, and only a real change (a jump, a new file) is worth sending.
pub fn steady(sent: &Stage, next: &mut Stage) {
    for (clock, old) in next.media.iter_mut().zip(&sent.media) {
        if let (Some(end), Some(was)) = (clock.end, old.end)
            && clock.text == old.text
            && (end - was).abs() < 1000
        {
            clock.end = Some(was);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Captions, ChordLine, Clock, ItemTheme, Slide, Song, SongSlide, Stage, Themes, Tools, Watch, steady};
    use serde_json::json;

    #[test]
    fn a_stage_message_is_flat_json_the_page_reads() {
        let stage = Stage {
            layout: "chords",
            title: "Amazing Grace · Verse 1".into(),
            practice: true,
            badge: Some("cleared"),
            now_slide: Slide {
                lines: vec![("Amazing grace".into(), false), ("Sublime gracia".into(), true)],
                chords: Some(vec![
                    ChordLine::Words(vec![vec![("G".into(), "A".into()), ("".into(), "mazing".into())]]),
                    ChordLine::Plain("how sweet".into()),
                    ChordLine::Chords(vec!["G".into(), "D".into()]),
                ]),
                ..Slide::default()
            },
            next_slide: Slide { count: Some(5_000), prose: true, ..Slide::default() },
            media: vec![Clock { text: "Video %{time} left".into(), end: Some(9_000), left: None }],
            service: Some(Watch::Running { from: 1_000 }),
            sermon: Some(Watch::Paused { ms: 61_000 }),
            sermon_minutes: 30,
            message: Some(("Wrap up".into(), 2)),
            captions: Some(Captions { text: "and so".into(), lines: 2, size: 4.5, top: false, opacity: 0.7 }),
            lang: "en".into(),
            v: 7,
            ..Stage::default()
        };
        let value = serde_json::to_value(&stage).unwrap();
        assert_eq!(value["now_slide"]["lines"], json!([["Amazing grace", false], ["Sublime gracia", true]]));
        assert_eq!(
            value["now_slide"]["chords"],
            json!([{"words": [[["G", "A"], ["", "mazing"]]]}, {"plain": "how sweet"}, {"chords": ["G", "D"]}])
        );
        assert_eq!(value["next_slide"], json!({"lines": [], "count": 5000, "prose": true, "chords": null, "flats": 0}));
        assert_eq!(value["media"], json!([{"text": "Video %{time} left", "end": 9000}]));
        assert_eq!((&value["service"], &value["sermon"]), (&json!({"from": 1000}), &json!({"ms": 61000})));
        assert_eq!(value["message"], json!(["Wrap up", 2]));
        assert_eq!((&value["badge"], &value["practice"]), (&json!("cleared"), &json!(true)));
        // Their own events: a word or a minute doesn't send the slides again.
        assert!(value.get("captions").is_none() && value.get("clock").is_none(), "{value}");
        let captions = serde_json::to_value(&stage.captions).unwrap();
        assert_eq!((&captions["text"], &captions["lines"], &captions["top"]), (&json!("and so"), &json!(2), &json!(false)));
        // One line: an event's data may not hold a line break.
        assert!(!serde_json::to_string(&stage).unwrap().contains('\n'));
    }

    /// Chords beside the words of the slides that have them; any of it new is another song.
    #[test]
    fn a_whole_song_names_its_chords() {
        let chord = |name: &str| vec![ChordLine::Words(vec![vec![(name.into(), "Holy".into())]])];
        let song = |chart| Song::new(vec![SongSlide::new("Verse 1", "Holy\n\u{1f}Santo", chart), SongSlide::new("", "Amen", None)]);
        let chorded = song(Some((chord("G"), 2)));
        assert_eq!(
            serde_json::to_value(&chorded).unwrap()["slides"],
            json!([["Verse 1", [["Holy", false], ["Santo", true]], [{"words": [[["G", "Holy"]]]}], 2], ["", [["Amen", false]]]])
        );
        assert_eq!(chorded.token, song(Some((chord("G"), 2))).token);
        for other in [None, Some((chord("A"), 2)), Some((chord("G"), 3))] {
            assert_ne!(chorded.token, song(other.clone()).token, "{other:?}");
        }
    }

    /// The theme pickers' state: (id, name) pairs, the two that apply, the loaded item's choice or null.
    #[test]
    fn the_themes_event_is_the_pickers_state() {
        let item = ItemTheme { id: 9, title: "Joy".into(), theme: None, own: "The song's theme".into() };
        let themes = Themes { themes: vec![(1, "Default".into()), (3, "Light".into())], song: 1, bible: 3, item: Some(item) };
        assert_eq!(
            serde_json::to_value(&themes).unwrap(),
            json!({
                "themes": [[1, "Default"], [3, "Light"]],
                "song": 1,
                "bible": 3,
                "item": {"id": 9, "title": "Joy", "theme": null, "own": "The song's theme"}
            })
        );
        assert_eq!(serde_json::to_value(Themes { item: None, ..themes }).unwrap()["item"], json!(null));
    }

    #[test]
    fn the_tools_event_is_the_tabs_state() {
        let tools = Tools {
            overlay: true,
            overlay_ready: true,
            captions: None,
            presets: vec!["Wrap up".into()],
            max_text: 100,
        };
        assert_eq!(
            serde_json::to_value(&tools).unwrap(),
            json!({
                "overlay": true,
                "overlay_ready": true,
                "captions": null,
                "presets": ["Wrap up"],
                "max_text": 100
            })
        );
        assert_eq!(serde_json::to_value(Tools { captions: Some(false), ..tools }).unwrap()["captions"], json!(false));
    }

    /// A slide with everything on it that a reader must not learn beside what they may read.
    fn busy() -> crate::output::Live {
        use crate::layers::{Layers, Message, MessageStyle};
        use crate::theme::{Background, Theme};
        let message = Message { text: "Car <1>".into(), style: MessageStyle::default(), since: std::time::Instant::now() };
        crate::output::Live {
            text: "Amazing <b>grace</b>\n\u{1f}Sublime gracia".into(),
            caption: "John 3:16".into(),
            item_footer: "© 1779 Newton".into(),
            group: ["Amazing grace".into(), "THE NEXT SLIDE".into()].into(),
            theme: std::sync::Arc::new(Theme {
                name: "SECRET THEME".into(),
                background: Background::Image("/Users/pastor/SECRET.jpg".into()),
                uppercase: true,
                ..Theme::default()
            }),
            layers: Layers { message: Some(std::sync::Arc::new(message)), ..Layers::default() },
            ..Default::default()
        }
    }

    #[test]
    fn readers_get_what_is_on_screen_and_nothing_else() {
        use super::Words;
        let json = |words: &Words| serde_json::to_value(words).unwrap();
        let live = busy();
        let phones = json(&Words::for_phones(&live));
        assert_eq!(phones["state"], "words");
        assert_eq!(phones["lines"], json!([["Amazing <b>grace</b>", false], ["Sublime gracia", true]]));
        // The copyright line on a slide that isn't the item's first, where the output has none.
        assert_eq!((&phones["caption"], &phones["footer"]), (&json!("John 3:16"), &json!("© 1779 Newton")));
        assert_eq!((&phones["message"], phones.get("style")), (&json!("Car <1>"), None));
        let stream = json(&Words::for_stream(&live));
        assert_eq!((&stream["footer"], &stream["message"]), (&json!(""), &json!(null)));
        assert_eq!((&stream["style"]["upper"], &stream["style"]["footer_room"]), (&json!(true), &json!(true)));
        let first = crate::output::Live { footer: live.item_footer.clone(), ..live.clone() };
        assert_eq!(json(&Words::for_stream(&first))["footer"], "© 1779 Newton");
        // The exact fields: a new one is a decision, since anybody on the network reads them.
        let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" ");
        assert_eq!(keys(&phones), "state lines count prose caption footer message lang v");
        assert_eq!(keys(&stream), "state lines count prose caption footer message style lang v");
        for sent in [phones, stream] {
            let sent = sent.to_string();
            assert!(!sent.contains("SECRET") && !sent.contains("NEXT SLIDE"), "{sent}");
        }
    }

    #[test]
    fn covered_words_are_not_sent() {
        use super::Words;
        use crate::media::{Shown, Source};
        use crate::output::Live;
        let live = busy();
        let picture = Shown { name: "SECRET".into(), source: Source::Image("/m/SECRET.jpg".into()), fill: false, repeat: false, take: 0 };
        let picture = Live { text: "".into(), media: Some(std::sync::Arc::new(picture)), ..live.clone() };
        let cases = [
            ("black", Live { black: true, ..live.clone() }, "nothing", false),
            ("test pattern", Live { test_pattern: true, ..live.clone() }, "nothing", false),
            ("cleared", Live { text: "".into(), ..live.clone() }, "nothing", true),
            ("picture", picture, "picture", true),
        ];
        for (name, live, state, message) in cases {
            for words in [Words::for_phones(&live), Words::for_stream(&live)] {
                assert_eq!((words.state, words.lines.len()), (state, 0), "{name}");
                assert_eq!((words.caption.as_str(), words.footer.as_str(), words.count), ("", "", None), "{name}");
                assert!(!serde_json::to_string(&words).unwrap().contains("SECRET"), "{name}");
            }
            assert_eq!(Words::for_phones(&live).message.is_some(), message, "{name}");
        }
    }

    /// A countdown goes as its end alone: its digits, rewritten every second, send nothing.
    #[test]
    fn a_countdown_goes_as_its_end() {
        use super::Words;
        use crate::output::Live;
        let end = std::time::Instant::now() + std::time::Duration::from_secs(90);
        let at = |text: &'static str| Words::for_phones(&Live { text: text.into(), countdown: Some(end), ..Live::default() });
        assert_eq!(at("1:30"), at("1:29"));
        assert_eq!((at("1:30").count, at("1:30").lines.len()), (Some(crate::remote::ms(end)), 0));
        // A cleared one is gone.
        assert_eq!((at("").state, at("").count), ("nothing", None));
    }

    #[test]
    fn a_token_names_the_slides_and_a_version_the_list() {
        let slides = |texts: &[&str]| {
            let rows = texts.iter().map(|t| ("Verse 1".to_string(), t.to_string())).collect();
            super::Slides::new("Amazing Grace".into(), "".into(), rows)
        };
        assert_eq!(slides(&["a", "b"]).token, slides(&["a", "b"]).token);
        assert_ne!(slides(&["a", "b"]).token, slides(&["a", "c"]).token);
        assert_ne!(slides(&["ab"]).token, slides(&["a", "b"]).token);
        let row = |id, title: &str| super::Row {
            id,
            number: Some(1),
            title: title.into(),
            detail: "".into(),
            kind: "song",
            available: true,
        };
        let list = |rows| super::Service::new(Some(1), "Sunday".into(), None, rows);
        // What is loaded doesn't change what a move or a removal names.
        assert_eq!(list(vec![row(3, "A")]).version, super::Service::new(Some(1), "Sunday".into(), Some(3), vec![row(3, "A")]).version);
        // A removed id that came back on another item is another list.
        assert_ne!(list(vec![row(3, "A")]).version, list(vec![row(3, "B")]).version);
        assert_ne!(list(vec![row(3, "A"), row(4, "B")]).version, list(vec![row(4, "B"), row(3, "A")]).version);
        assert_ne!(list(vec![]).version, super::Service::new(Some(2), "Sunday".into(), None, vec![]).version);
    }

    #[test]
    fn a_playing_files_end_holds_still_until_it_really_moves() {
        let clock = |end| Clock { text: "Audio %{time} left".into(), end: Some(end), left: None };
        let sent = Stage { media: vec![clock(10_000)], ..Stage::default() };
        let mut next = Stage { media: vec![clock(10_400)], ..Stage::default() };
        steady(&sent, &mut next);
        assert_eq!(next, sent);
        let mut jumped = Stage { media: vec![clock(31_000)], ..Stage::default() };
        steady(&sent, &mut jumped);
        assert_eq!(jumped.media[0].end, Some(31_000));
        // Another file's clock is never taken for this one's.
        let video = Clock { text: "Video %{time} left".into(), ..clock(10_200) };
        let mut other = Stage { media: vec![video], ..Stage::default() };
        steady(&sent, &mut other);
        assert_eq!(other.media[0].end, Some(10_200));
    }
}

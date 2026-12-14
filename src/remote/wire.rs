//! What the server sends: small JSON messages the pages draw (send state, not pixels). Plain data, filled by
//! the operator (`Operator::stage_wire`); the main thread serializes one per change and the server shares it.
//! Times are ms on the operator's clock (`super::ms`); each message carries that clock's `now`, so a page with
//! a wrong clock still ticks timers right.
use serde::Serialize;

/// One `stage` event: what the wired stage display shows.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Stage {
    /// The operator's clock when this was sent. Left 0 while comparing, so only a real change is sent.
    pub now: i64,
    /// `lyrics`, `large`, `next`, `timer` or `chords`: the `stage_layout` setting's values.
    pub layout: &'static str,
    /// The live item's title and section: "Amazing Grace · Verse 1".
    pub title: String,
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
    /// The band's transpose, shown in the Chords layout.
    pub transpose: i32,
    /// The time of day as the operator's computer writes it ("9:41 AM"): a TV with a wrong clock shows the right time.
    pub clock: String,
    /// The stage message and its number: a new number flashes again.
    pub message: Option<(String, usize)>,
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
    /// The Chords layout's lines, while the layout shows chords and the slide has some.
    pub chords: Option<Vec<ChordLine>>,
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
    use super::{Captions, ChordLine, Clock, Slide, Stage, Watch, steady};
    use serde_json::json;

    #[test]
    fn a_stage_message_is_flat_json_the_page_reads() {
        let stage = Stage {
            now: 1_700_000_000_000,
            layout: "chords",
            title: "Amazing Grace · Verse 1".into(),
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
        assert_eq!(value["next_slide"], json!({"lines": [], "count": 5000, "prose": true, "chords": null}));
        assert_eq!(value["media"], json!([{"text": "Video %{time} left", "end": 9000}]));
        assert_eq!((&value["service"], &value["sermon"]), (&json!({"from": 1000}), &json!({"ms": 61000})));
        assert_eq!(value["message"], json!(["Wrap up", 2]));
        assert_eq!(value["badge"], "cleared");
        // One line: an event's data may not hold a line break.
        assert!(!serde_json::to_string(&stage).unwrap().contains('\n'));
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

//! The stage's Chords layout: lyric lines with each chord over the syllable it starts on, for the
//! band. Only the stage draws it; the audience output never sees chords.
use super::*;
use crate::chords;
use crate::remote::wire::ChordLine;

/// Chords on the stage: light blue, 11:1 on black.
const CHORD: u32 = 0x7dd3fc;
/// Chord size as a share of the lyric size.
const CHORD_SCALE: f32 = 0.6;
const LINE_HEIGHT: f32 = 1.2;

/// A line's words, each a run of (chord, text) parts that must not wrap apart; a chord starts a
/// part where it falls and spaces end words. "glo[D]ry to" -> [[("", "glo"), ("D", "ry")], [("", "to")]].
fn words(line: &str) -> Vec<Vec<(&str, &str)>> {
    let mut words: Vec<Vec<(&str, &str)>> = vec![vec![]];
    for (chord, text) in chords::segments(line) {
        let mut chord = Some(chord).filter(|c| !c.is_empty());
        for (i, piece) in text.split(' ').enumerate() {
            if i > 0 {
                words.push(vec![]);
            }
            if !piece.is_empty() || chord.is_some() {
                words.last_mut().expect("a word").push((chord.take().unwrap_or(""), piece));
            }
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// The lyric size in px that fits every line of `text` in `area`, at most `max`: a line with chords
/// takes a chord row too, a chord-only line a chord row alone. Wider lines wrap at spaces.
fn fit(text: &str, area: Size<Pixels>, max: f32) -> f32 {
    let rows: f32 = text
        .lines()
        .map(|l| match (chords::is_chord_line(l), chords::has_chords(l)) {
            (true, _) => CHORD_SCALE,
            (false, true) => 1. + CHORD_SCALE,
            _ => 1.,
        })
        .sum();
    // shortcut: an average character is taken as half the size wide, so a wrapped line can still
    // overflow; measure with the text system if that shows on a real stage screen.
    let longest = text.lines().map(|l| chords::strip(l).chars().count()).max().unwrap_or(1).max(1) as f32;
    let by_height = f32::from(area.height) / (rows.max(1.) * LINE_HEIGHT);
    let by_width = f32::from(area.width) / (longest * 0.5);
    max.min(by_height).min(by_width)
}

/// `text` (lines with `[G]` chords) in `area`, centred: chords in their own colour at 60% of the
/// lyric size, each starting where its syllable starts; chord-only lines as a row of chords.
pub(super) fn chord_chart(text: &str, area: Size<Pixels>, max: f32, color: u32, bold: bool) -> Div {
    let margin = f32::from(area.width) * 0.03;
    let lyric = fit(text, size(area.width - px(2. * margin), area.height), max);
    let chord_size = lyric * CHORD_SCALE;
    let chord = |name: &str| {
        // A non-breaking space keeps the row's height over a syllable without a chord.
        let name = if name.is_empty() { "\u{a0}".to_string() } else { name.to_string() };
        div().text_size(px(chord_size)).text_color(rgb(CHORD)).pr(px(chord_size * 0.3)).child(name)
    };
    let line = |line: &str| {
        if chords::is_chord_line(line) {
            let names = chords::segments(line).into_iter().map(|(c, _)| c).filter(|c| !c.is_empty());
            return h_flex().justify_center().gap_x(px(lyric * 0.4)).children(names.map(chord));
        }
        let chorded = chords::has_chords(line);
        let word = |parts: Vec<(&str, &str)>| {
            h_flex().items_start().children(parts.into_iter().map(|(name, text)| {
                let text = if text.is_empty() { "\u{a0}".to_string() } else { text.to_string() };
                v_flex().when(chorded, |d| d.child(chord(name))).child(div().child(text))
            }))
        };
        h_flex().flex_wrap().justify_center().gap_x(px(lyric * 0.3)).children(words(line).into_iter().map(word))
    };
    v_flex()
        .flex_none()
        .w(area.width)
        .h(area.height)
        .px(px(margin))
        .overflow_hidden()
        .justify_center()
        .text_size(px(lyric))
        .line_height(relative(LINE_HEIGHT))
        .text_color(rgb(color))
        .when(bold, |d| d.font_weight(FontWeight::BOLD))
        .children(text.lines().map(line))
}

/// `text`'s lines as `chord_chart` lays them out, for a wireless stage screen ([remote](crate::remote)): words of
/// (chord, text) parts, lines without chords as they are, chord-only lines as a row of chords.
pub(super) fn chart_lines(text: &str) -> Vec<ChordLine> {
    let owned = |parts: Vec<(&str, &str)>| parts.into_iter().map(|(c, t)| (c.to_string(), t.to_string())).collect();
    text.lines()
        .map(|line| match (chords::is_chord_line(line), chords::has_chords(line)) {
            (true, _) => ChordLine::Chords(
                chords::segments(line).into_iter().map(|(c, _)| c.to_string()).filter(|c| !c.is_empty()).collect(),
            ),
            (false, true) => ChordLine::Words(words(line).into_iter().map(owned).collect()),
            (false, false) => ChordLine::Plain(line.to_string()),
        })
        .collect()
}

impl Operator {
    /// Slide `ix`'s lines with their chords while `live` shows it, else `live`'s own text, moved
    /// by the band's transpose (spelled for the loaded song's key moved as much).
    pub(super) fn stage_chords(&self, ix: Option<usize>, live: &Live, semitones: i32) -> SharedString {
        let slide = ix.and_then(|ix| self.slides.get(ix)).filter(|s| s.text == live.text);
        let text = match slide {
            Some(s) if !s.chords.is_empty() => s.chords.clone(),
            // The band reads the original: translation lines (`SECONDARY`) stay off the chart, as they do with chords.
            _ => live.text.lines().filter(|l| !l.starts_with(crate::output::SECONDARY)).collect::<Vec<_>>().join("\n").into(),
        };
        if semitones == 0 || !chords::has_chords(&text) {
            return text;
        }
        let key = self.song.as_ref().map_or("", |s| s.key.as_str());
        let flats = chords::flats_after(key, &text, semitones);
        text.lines().map(|l| chords::transpose_line(l, semitones, flats)).collect::<Vec<_>>().join("\n").into()
    }
}

#[cfg(test)]
mod tests {
    use super::{ChordLine, chart_lines, fit, size, words};
    use gpui_kit::px;

    #[test]
    fn words_keep_chords_with_their_syllables() {
        assert_eq!(words("glo[D]ry to"), [vec![("", "glo"), ("D", "ry")], vec![("", "to")]]);
        assert_eq!(words("[G]Amazing [C] grace"), [vec![("G", "Amazing")], vec![("C", "")], vec![("", "grace")]]);
        assert_eq!(words("  two  spaces "), [vec![("", "two")], vec![("", "spaces")]]);
        assert_eq!(words("end[D]"), [vec![("", "end"), ("D", "")]]);
    }

    #[test]
    fn a_wireless_screen_gets_the_lines_split_as_the_stage_draws_them() {
        let pair = |c: &str, t: &str| (c.to_string(), t.to_string());
        assert_eq!(
            chart_lines("[G]Amazing glo[D]ry\nhow sweet\n[C] [G]"),
            [
                ChordLine::Words(vec![vec![pair("G", "Amazing")], vec![pair("", "glo"), pair("D", "ry")]]),
                ChordLine::Plain("how sweet".into()),
                ChordLine::Chords(vec!["C".into(), "G".into()]),
            ]
        );
    }

    #[test]
    fn chord_rows_take_room() {
        let area = size(px(2000.), px(120.));
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} != {b}");
        near(fit("a\nb", area, 100.), 50.);
        // A chord row adds 60%; a chord-only line is a chord row alone.
        near(fit("[G]a\nb", area, 100.), 120. / (2.6 * 1.2));
        near(fit("[G] [C]\nb", area, 100.), 120. / (1.6 * 1.2));
        near(fit("a", area, 30.), 30.);
        near(fit("a long line of words", size(px(100.), px(1000.)), 100.), 10.);
    }
}

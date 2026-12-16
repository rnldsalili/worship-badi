//! The stage's layouts with chords: lyric lines with each chord over the syllable it starts on, for the
//! band. Only the stage draws it; the audience output never sees chords.
use super::*;
use crate::chords::{self, Kind, Line};
use crate::remote::wire::ChordLine;

/// Chords on the stage: light blue, 11:1 on black.
const CHORD: u32 = 0x7dd3fc;
/// Chord size as a share of the lyric size.
const CHORD_SCALE: f32 = 0.6;
const LINE_HEIGHT: f32 = 1.2;
/// The room after a chord as a share of its size; between the chords of a chord-only line, and between words, as shares
/// of the lyric size.
const CHORD_PAD: f32 = 0.3;
const CHORD_GAP: f32 = 0.4;
const WORD_GAP: f32 = 0.3;
/// An average letter's width as a share of its size.
const LETTER: f32 = 0.5;

/// How the stage draws a line.
impl Line<'_> {
    /// How tall it is in rows of lyrics, when it wraps into `wrapped`.
    fn rows(&self, wrapped: f32) -> f32 {
        wrapped
            * match self.kind {
                Kind::Chords => CHORD_SCALE,
                Kind::Chorded => 1. + CHORD_SCALE,
                Kind::Plain => 1.,
            }
    }

    /// Its elements at `lyric` px, each word whole: chords in their own colour at 60% of that size, each starting where
    /// its syllable starts; a chord-only line as a row of chords.
    fn draw(&self, lyric: f32) -> Div {
        let chord_size = lyric * CHORD_SCALE;
        // A non-breaking space keeps a row's height over a syllable without a chord, or under a chord without one.
        let or_space = |t: &str| SharedString::from(if t.is_empty() { "\u{a0}" } else { t }.to_string());
        let chord = |name: &str| {
            div().text_size(px(chord_size)).text_color(rgb(CHORD)).pr(px(chord_size * CHORD_PAD)).child(or_space(name))
        };
        if self.kind == Kind::Chords {
            return h_flex().gap_x(px(lyric * CHORD_GAP)).children(self.chords().map(chord));
        }
        let chorded = self.kind == Kind::Chorded;
        let word = |parts: &Vec<(&str, &str)>| {
            h_flex().items_start().children(parts.iter().map(|(name, text)| {
                v_flex().when(chorded, |d| d.child(chord(name))).child(div().child(or_space(text)))
            }))
        };
        h_flex().flex_wrap().gap_x(px(lyric * WORD_GAP)).children(self.words.iter().map(word))
    }
}

/// The lyric size in px that fits every line in `area`, at most `max`: a line with chords takes a
/// chord row too, a chord-only line a chord row alone. Wider lines wrap at spaces.
fn fit(lines: &[Line], area: Size<Pixels>, max: f32) -> f32 {
    let rows: f32 = lines.iter().map(|l| l.rows(1.)).sum();
    // shortcut: an average character is taken as half the size wide, so a wrapped line can still
    // overflow; measure with the text system if that shows on a real stage screen.
    let longest = lines.iter().map(|l| l.len).max().unwrap_or(1).max(1) as f32;
    let by_height = f32::from(area.height) / (rows.max(1.) * LINE_HEIGHT);
    let by_width = f32::from(area.width) / (longest * LETTER);
    max.min(by_height).min(by_width)
}

/// `text` (lines with `[G]` chords) in `area`, centred: chords in their own colour at 60% of the
/// lyric size, each starting where its syllable starts; chord-only lines as a row of chords.
pub(super) fn chord_chart(text: &str, area: Size<Pixels>, max: f32, color: u32, bold: bool) -> Div {
    let lines: Vec<Line> = text.lines().map(Line::parse).collect();
    let margin = f32::from(area.width) * 0.03;
    let lyric = fit(&lines, size(area.width - px(2. * margin), area.height), max);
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
        .children(lines.iter().map(|line| line.draw(lyric).justify_center()))
}

/// `text`'s lines as `chord_chart` draws them, from the left at `lyric` px, for *Whole song, chords*.
pub(super) fn chart_rows(text: &str, lyric: f32) -> Vec<Div> {
    text.lines().map(|line| Line::parse(line).draw(lyric).flex_wrap()).collect()
}

/// How tall `chart_rows` is, in rows of lyrics `letters` average letters wide.
pub(super) fn rows(text: &str, letters: f32) -> f32 {
    // A chord can be wider than its syllable, and a word goes to the next row whole.
    let chord = |name: &str| if name.is_empty() { 0. } else { CHORD_SCALE * (name.chars().count() as f32 + CHORD_PAD / LETTER) };
    let word = |parts: &Vec<(&str, &str)>| parts.iter().map(|(c, text)| chord(c).max(text.chars().count() as f32)).sum();
    let wrapped = |line: &Line| {
        let (gap, widths): (f32, Vec<f32>) = match line.kind {
            Kind::Chords => (CHORD_GAP / LETTER, line.chords().map(chord).collect()),
            _ => (WORD_GAP / LETTER, line.words.iter().map(word).collect()),
        };
        let (mut rows, mut end) = (1., 0.);
        for width in widths {
            let next = if end > 0. { end + gap + width } else { width };
            (rows, end) = if end > 0. && next > letters { (rows + 1., width) } else { (rows, next) };
        }
        rows
    };
    text.lines().map(Line::parse).map(|line| line.rows(wrapped(&line))).sum()
}

/// `text`'s lines as `chord_chart` lays them out, for a wireless stage screen ([remote](crate::remote)): words of
/// (chord, text) parts, lines without chords as they are, chord-only lines as a row of chords.
fn chart_lines(text: &str) -> Vec<ChordLine> {
    let owned = |parts: &Vec<(&str, &str)>| parts.iter().map(|(c, t)| (c.to_string(), t.to_string())).collect();
    text.lines()
        .map(Line::parse)
        .map(|line| match line.kind {
            Kind::Chords => ChordLine::Chords(line.chords().map(str::to_string).collect()),
            Kind::Chorded => ChordLine::Words(line.words.iter().map(owned).collect()),
            Kind::Plain => ChordLine::Plain(line.text.to_string()),
        })
        .collect()
}

impl Operator {
    /// `slide`'s lines with their chords while `live` shows it, else `live`'s own text, as the band reads them
    /// (`for_the_band`).
    pub(super) fn stage_chords(&self, slide: Option<&SlideItem>, song: Option<&Song>, live: &Live) -> SharedString {
        let slide = slide.filter(|s| s.text == live.text);
        let text = match slide {
            Some(s) if !s.chords.is_empty() => s.chords.clone(),
            // The band reads the original: translation lines (`SECONDARY`) stay off the chart, as they do with chords.
            _ => live.text.lines().filter(|l| !l.starts_with(crate::output::SECONDARY)).collect::<Vec<_>>().join("\n").into(),
        };
        self.for_the_band(text, song)
    }

    /// `slide`'s lines with their chords as the band reads them; None for a slide without.
    pub(super) fn slide_chart(&self, slide: &SlideItem, song: Option<&Song>) -> Option<SharedString> {
        chords::has_chords(&slide.chords).then(|| self.for_the_band(slide.chords.clone(), song))
    }

    /// `chart` (from `stage_chords` or `slide_chart`) for a wireless stage screen: its lines, and how a device spells them
    /// moved by its own steps (`chords::flats_by_step`).
    pub(super) fn wire_chart(&self, chart: &str, song: Option<&Song>) -> (Vec<ChordLine>, u16) {
        let key = song.and_then(|s| chords::transpose_key(&s.key, self.stage_controls.transpose)).unwrap_or_default();
        (chart_lines(chart), chords::flats_by_step(&key, chart))
    }

    /// `text`'s chords moved by the band's transpose, spelled for its `song`'s key moved as much.
    fn for_the_band(&self, text: SharedString, song: Option<&Song>) -> SharedString {
        let semitones = self.stage_controls.transpose;
        if semitones == 0 || !chords::has_chords(&text) {
            return text;
        }
        let flats = chords::flats_after(song.map_or("", |s| s.key.as_str()), &text, semitones);
        text.lines().map(|l| chords::transpose_line(l, semitones, flats)).collect::<Vec<_>>().join("\n").into()
    }
}

#[cfg(test)]
mod tests {
    use super::{ChordLine, Line, chart_lines, size};

    fn fit(text: &str, area: gpui_kit::Size<gpui_kit::Pixels>, max: f32) -> f32 {
        super::fit(&text.lines().map(Line::parse).collect::<Vec<_>>(), area, max)
    }
    use gpui_kit::px;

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
    fn a_chart_wraps_whole_words_and_wide_chords() {
        let near = |text, letters, want: f32| {
            let rows = super::rows(text, letters);
            assert!((rows - want).abs() < 1e-3, "{text:?} in {letters}: {rows} != {want}");
        };
        near("[G]Holy [C]holy\nholy\n[G] [C]", 20., 1.6 + 1. + 0.6);
        // Holy holy | Almighty; a word longer than the row keeps one to itself.
        near("[G]Holy [C]holy Almighty", 10., 2. * 1.6);
        near("[G]Holy Almighty", 5., 2. * 1.6);
        // The same words, pushed apart by what stands over them.
        near("I [G]am, I [C]am", 10., 1.6);
        near("I [Gmaj7]am, I [Csus4]am", 10., 2. * 1.6);
        near("[G] [C] [D] [G]", 4., 2. * 0.6);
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

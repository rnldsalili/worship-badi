//! Only the stage draws chords; the audience output never sees them.
use super::*;
use crate::chords::{self, Kind, Line};
use crate::remote::wire::ChordLine;

/// Chords on the stage: light blue, 11:1 on black.
const CHORD: u32 = 0x7dd3fc;
const CHORD_SCALE: f32 = 0.6;
const LINE_HEIGHT: f32 = 1.2;
/// The room after a chord as a share of its size; between the chords of a chord-only line, and between words, as shares
/// of the lyric size.
const CHORD_PAD: f32 = 0.3;
const CHORD_GAP: f32 = 0.4;
const WORD_GAP: f32 = 0.3;
/// An average letter's width as a share of its size.
const LETTER: f32 = 0.5;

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

    /// Each word's width over the lyric size, or each chord's in a line of only chords: a chord can be wider than its
    /// syllable, and a word goes to the next row whole.
    fn widths(&self, ems: impl Fn(&str) -> f32) -> Vec<f32> {
        let chord = |name: &str| if name.is_empty() { 0. } else { CHORD_SCALE * (ems(name) + CHORD_PAD) };
        match self.kind {
            Kind::Chords => self.chords().map(chord).collect(),
            _ => self.words.iter().map(|parts| parts.iter().map(|(name, text)| chord(name).max(ems(text))).sum()).collect(),
        }
    }

    fn gap(&self) -> f32 {
        if self.kind == Kind::Chords { CHORD_GAP } else { WORD_GAP }
    }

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

fn fit(lines: &[Line], area: Size<Pixels>, max: f32) -> f32 {
    let rows: f32 = lines.iter().map(|l| l.rows(1.)).sum();
    // An average character is taken as half the size wide, so a wrapped line can still overflow.
    let longest = lines.iter().map(|l| l.len).max().unwrap_or(1).max(1) as f32;
    let by_height = f32::from(area.height) / (rows.max(1.) * LINE_HEIGHT);
    let by_width = f32::from(area.width) / (longest * LETTER);
    max.min(by_height).min(by_width)
}

/// The largest size, at most `max`, at which every word is whole and every row in sight, lines breaking between words.
/// `ems`: a text's width over its size.
fn fit_wrapped(lines: &[Line], area: Size<Pixels>, max: f32, ems: impl Fn(&str) -> f32) -> f32 {
    let (width, height) = (f32::from(area.width) * 0.98, f32::from(area.height));
    let measured: Vec<(&Line, f32, Vec<f32>)> = lines.iter().map(|line| (line, line.gap(), line.widths(&ems))).collect();
    let fits = |size: &f32| {
        let room = width / size;
        let rows = measured.iter().map(|(line, gap, widths)| line.rows(wrapped(widths, *gap, room))).sum::<f32>();
        rows * size * LINE_HEIGHT <= height && measured.iter().all(|(_, _, widths)| widths.iter().all(|&w| w <= room))
    };
    std::iter::successors(Some(max), |size| Some(size * 0.98)).take(200).find(fits).unwrap_or_else(|| fit(lines, area, max))
}

/// How many rows words of these widths take, `gap` between them, in rows `room` wide.
fn wrapped(widths: &[f32], gap: f32, room: f32) -> f32 {
    let (mut rows, mut end) = (1., 0.);
    for width in widths {
        let next = if end > 0. { end + gap + width } else { *width };
        (rows, end) = if end > 0. && next > room { (rows + 1., *width) } else { (rows, next) };
    }
    rows
}

/// `wraps`: long lines break rather than shrink.
pub(super) fn chord_chart(text: &str, area: Size<Pixels>, max: f32, theme: &Theme, wraps: bool, window: &Window) -> Div {
    let lines: Vec<Line> = text.lines().map(Line::parse).collect();
    let margin = f32::from(area.width) * 0.03;
    let inner = size(area.width - px(2. * margin), area.height);
    let (font, width) = (crate::output::slide_font(theme), crate::output::line_width(window));
    // Measured at half the size: the system font sets smaller letters wider.
    let lyric = if wraps { fit_wrapped(&lines, inner, max, |text| width(text, &font, max / 2.) / (max / 2.)) } else { fit(&lines, inner, max) };
    v_flex()
        .flex_none()
        .w(area.width)
        .h(area.height)
        .px(px(margin))
        .overflow_hidden()
        .justify_center()
        .text_size(px(lyric))
        .line_height(relative(LINE_HEIGHT))
        .text_color(rgb(theme.text_color))
        .when(theme.bold, |d| d.font_weight(FontWeight::BOLD))
        .children(lines.iter().map(|line| line.draw(lyric).justify_center()))
}

pub(super) fn chart_rows(text: &str, lyric: f32) -> Vec<Div> {
    text.lines().map(|line| Line::parse(line).draw(lyric).flex_wrap()).collect()
}

/// How tall `chart_rows` is, in rows of lyrics `letters` average letters wide.
pub(super) fn rows(text: &str, letters: f32) -> f32 {
    let ems = |text: &str| text.chars().count() as f32 * LETTER;
    text.lines().map(Line::parse).map(|line| line.rows(wrapped(&line.widths(ems), line.gap(), letters * LETTER))).sum()
}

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
    pub(super) fn stage_chords(&self, slide: Option<&SlideItem>, song: Option<&Song>, live: &Live) -> SharedString {
        let slide = slide.filter(|s| s.text == live.text);
        let text = match slide {
            Some(s) if !s.chords.is_empty() => s.chords.clone(),
            // The band reads the original: translation lines (`SECONDARY`) stay off the chart, as they do with chords.
            _ => live.text.lines().filter(|l| !l.starts_with(crate::output::SECONDARY)).collect::<Vec<_>>().join("\n").into(),
        };
        self.for_the_band(text, song)
    }

    pub(super) fn slide_chart(&self, slide: &SlideItem, song: Option<&Song>) -> Option<SharedString> {
        chords::has_chords(&slide.chords).then(|| self.for_the_band(slide.chords.clone(), song))
    }

    pub(super) fn wire_chart(&self, chart: &str, song: Option<&Song>) -> (Vec<ChordLine>, u16) {
        let key = song.and_then(|s| chords::transpose_key(&s.key, self.stage_controls.transpose)).unwrap_or_default();
        (chart_lines(chart), chords::flats_by_step(&key, chart))
    }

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
        near("[G]Holy [C]holy Almighty", 10., 2. * 1.6);
        near("[G]Holy Almighty", 5., 2. * 1.6);
        near("I [G]am, I [C]am", 10., 1.6);
        near("I [Gmaj7]am, I [Csus4]am", 10., 2. * 1.6);
        near("[G] [C] [D] [G]", 4., 2. * 0.6);
    }

    #[test]
    fn a_wrapped_chart_is_larger_and_wholly_in_view() {
        let ems = |text: &str| text.chars().count() as f32 * 0.5;
        let long = "[G]Early in the [C]morning our [D]song shall rise to [G]Thee";
        let parse = |text: &'static str| text.lines().map(Line::parse).collect::<Vec<_>>();
        for (width, height) in [(1920., 600.), (1000., 600.), (360., 500.), (1920., 110.)] {
            let area = size(px(width), px(height));
            for text in [long, "[G] [C] [D] [G]\n[G]Holy", "Holy"] {
                let lines = parse(text);
                let wrapped = super::fit_wrapped(&lines, area, 100., ems);
                assert!(wrapped >= fit(text, area, 100.) * 0.95 && wrapped <= 100., "{text} in {area:?}: {wrapped}");
                let rows = super::rows(text, width * 0.98 / (wrapped * 0.5));
                assert!(rows * wrapped * super::LINE_HEIGHT <= height * 1.001, "{text} in {area:?}: {rows} rows at {wrapped}");
            }
        }
        let area = size(px(1000.), px(600.));
        assert!(super::fit_wrapped(&parse(long), area, 100., ems) > 1.5 * fit(long, area, 100.));
    }

    #[test]
    fn chord_rows_take_room() {
        let area = size(px(2000.), px(120.));
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} != {b}");
        near(fit("a\nb", area, 100.), 50.);
        near(fit("[G]a\nb", area, 100.), 120. / (2.6 * 1.2));
        near(fit("[G] [C]\nb", area, 100.), 120. / (1.6 * 1.2));
        near(fit("a", area, 30.), 30.);
        near(fit("a long line of words", size(px(100.), px(1000.)), 100.), 10.);
    }
}

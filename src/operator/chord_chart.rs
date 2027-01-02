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

    /// Each word's width with lyrics of `size`, or each chord's in a line of only chords: a chord can be wider than its
    /// syllable, and a word goes to the next row whole. `width`: a text's at a size.
    fn widths(&self, size: f32, width: &impl Fn(&str, f32) -> f32) -> Vec<f32> {
        let small = size * CHORD_SCALE;
        let chord = |name: &str| if name.is_empty() { 0. } else { width(name, small) + small * CHORD_PAD };
        match self.kind {
            Kind::Chords => self.chords().map(chord).collect(),
            _ => self.words.iter().map(|parts| parts.iter().map(|(name, text)| chord(name).max(width(text, size))).sum()).collect(),
        }
    }

    /// Between its words, or its chords, with lyrics of `size`.
    fn gap(&self, size: f32) -> f32 {
        size * if self.kind == Kind::Chords { CHORD_GAP } else { WORD_GAP }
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

/// The largest size, at most `max`, at which every word is whole and every row in sight, lines breaking between words,
/// or with no line broken unless `breaks`. `width`: a text's at a size.
fn fit_measured(lines: &[Line], area: Size<Pixels>, max: f32, breaks: bool, width: impl Fn(&str, f32) -> f32) -> f32 {
    let (room, height) = (f32::from(area.width) * 0.98, f32::from(area.height));
    let fits = |size: f32, widths: &[Vec<f32>]| {
        let rows = |(line, widths): (&Line, &Vec<f32>)| {
            let rows = wrapped(widths, line.gap(size), room);
            (widths.iter().all(|&w| w <= room) && (breaks || rows < 2.)).then(|| line.rows(rows))
        };
        lines.iter().zip(widths).map(rows).sum::<Option<f32>>().is_some_and(|rows| rows * size * LINE_HEIGHT <= height)
    };
    let widths = |size: f32| lines.iter().map(|line| line.widths(size, &width)).collect::<Vec<_>>();
    let largest = widths(max);
    let scaled = |size: f32| largest.iter().map(|line| line.iter().map(|w| w * size / max).collect()).collect::<Vec<Vec<f32>>>();
    // Letters don't grow evenly with their size: scaled widths find where to start, each size's own decide.
    let sizes = || std::iter::successors(Some(max), |size| Some(size * 0.98)).take(200);
    sizes().skip_while(|&size| !fits(size, &scaled(size))).find(|&size| fits(size, &widths(size))).unwrap_or(max * 0.02)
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

/// How a chart's lines are kept in its area.
#[derive(Clone, Copy)]
pub(super) enum Fit {
    /// By `fit`'s guess.
    Guessed,
    /// As `Guessed`, or up to this size where no line breaks there: for the room the next slide gave up.
    Larger(f32),
    /// Long lines break rather than shrink, up to this size.
    Broken(f32),
}

/// The size of a chart's lyrics, at most `max` by a guess, and whether its chord-only lines may break too.
fn sized(lines: &[Line], area: Size<Pixels>, max: f32, how: Fit, full: f32, width: impl Fn(&str, f32) -> f32) -> (f32, bool) {
    let guess = fit(lines, area, max);
    match how {
        // Never smaller than the guess where that shows all of it, though it may break a line of wide letters.
        Fit::Larger(max) | Fit::Broken(max) => {
            let breaks = matches!(how, Fit::Broken(_));
            (fit_measured(lines, area, max, breaks, &width).max(fit_measured(lines, area, guess, true, &width)), true)
        }
        Fit::Guessed => {
            let row = |line: &Line| {
                let widths = line.widths(guess, &width);
                widths.iter().sum::<f32>() + line.gap(guess) * widths.len().saturating_sub(1) as f32
            };
            // Only one wider than the window, whose first and last chords nobody would see.
            match lines.iter().any(|line| line.kind == Kind::Chords && row(line) > full) {
                true => (fit_measured(lines, area, guess, true, width), true),
                false => (guess, false),
            }
        }
    }
}

pub(super) fn chord_chart(text: &str, area: Size<Pixels>, max: f32, theme: &Theme, how: Fit, window: &Window) -> Div {
    let lines: Vec<Line> = text.lines().map(Line::parse).collect();
    let margin = f32::from(area.width) * 0.03;
    let inner = size(area.width - px(2. * margin), area.height);
    let (font, width) = (crate::output::slide_font(theme), crate::output::line_width(window));
    // GPUI lays a text out in whole points.
    let (lyric, breaks) = sized(&lines, inner, max, how, area.width.into(), |text, size| width(text, &font, size).ceil());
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
        .children(lines.iter().map(|line| line.draw(lyric).justify_center().when(breaks, |d| d.flex_wrap())))
}

pub(super) fn chart_rows(text: &str, lyric: f32) -> Vec<Div> {
    text.lines().map(|line| Line::parse(line).draw(lyric).flex_wrap()).collect()
}

/// How tall `chart_rows` is, in rows of lyrics `letters` average letters wide.
pub(super) fn rows(text: &str, letters: f32) -> f32 {
    let width = |text: &str, size: f32| text.chars().count() as f32 * LETTER * size;
    text.lines().map(Line::parse).map(|line| line.rows(wrapped(&line.widths(1., &width), line.gap(1.), letters * LETTER))).sum()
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
    use super::{ChordLine, Fit, Kind, Line, chart_lines, size};
    use gpui_kit::{Pixels, Size};

    fn fit(text: &str, area: Size<Pixels>, max: f32) -> f32 {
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

    /// Capitals and CJK are wide, and small letters a little wider for their size, as the system font's.
    fn width(text: &str, size: f32) -> f32 {
        let letter = |c: char| if c > '\u{2e80}' { 1. } else if c.is_uppercase() { 0.72 } else { 0.5 };
        text.chars().map(letter).sum::<f32>() * (size + 0.5)
    }

    /// The rows a chart takes at `size`, worked out from the widths alone, and whether all of them are in `area`.
    fn rows_at(text: &str, area: Size<Pixels>, size: f32) -> (Vec<usize>, bool) {
        let (mut rows, mut height, mut whole) = (vec![], 0., true);
        for line in text.lines().map(Line::parse) {
            let chords = line.kind == Kind::Chords;
            let gap = size * if chords { 0.4 } else { 0.3 };
            let (mut taken, mut end) = (1, 0.);
            for word in line.widths(size, &width) {
                if end > 0. && end + gap + word > f32::from(area.width) {
                    (taken, end) = (taken + 1, word);
                } else {
                    end += word + if end > 0. { gap } else { 0. };
                }
                whole &= end <= f32::from(area.width);
            }
            height += taken as f32 * size * 1.2 * match line.kind { Kind::Chords => 0.6, Kind::Chorded => 1.6, Kind::Plain => 1. };
            rows.push(taken);
        }
        (rows, whole && height <= f32::from(area.height) * 1.001)
    }

    const CAPITALS: &str = "[G]WORTHY MY LORD AND [D]MY GOD NOW\n[G]WHO MAKES ME WHOLE [D]AND WOMEN\n[G]WORTHY MY LORD AND [D]MY GOD NOW";
    const NINE: &str = "[Gmaj7] [Cmaj7] [Em7] [Dsus4] [Gmaj7] [Cmaj7] [Em7] [D7] [G]\nHoly holy";

    #[test]
    fn a_measured_chart_is_wholly_in_view() {
        let long = "[G]Early in the [C]morning our [D]song shall rise to [G]Thee";
        for (w, h) in [(1800., 800.), (1200., 530.), (900., 400.), (360., 500.), (900., 54.)] {
            let area = size(px(w), px(h));
            for text in [long, CAPITALS, NINE, &NINE.replace("[G]\n", &"[Gmaj7] ".repeat(9)), "[G]圣哉圣哉圣哉 [C]全能的主神", "[G]Holy"] {
                let lines: Vec<_> = text.lines().map(Line::parse).collect();
                let sized = |how| super::sized(&lines, area, h * 0.15, how, w * 1.06, width).0;
                let (larger, broken) = (sized(Fit::Larger(h * 0.2)), sized(Fit::Broken(h * 0.2)));
                let guess = fit(text, area, h * 0.15);
                assert!(!rows_at(text, area, guess / 0.98).1 || larger >= guess, "{text:?} in {area:?}: {larger} < {guess}");
                for at in [larger, broken] {
                    assert!(rows_at(text, area, at).1 && at <= h * 0.2, "{text:?} in {area:?}: {at}");
                }
                assert!(broken >= larger, "{text:?} in {area:?}: {broken} < {larger}");
            }
        }
        let area = size(px(1000.), px(600.));
        let lines: Vec<_> = long.lines().map(Line::parse).collect();
        let sized = |how| super::sized(&lines, area, 100., how, 1060., width).0;
        assert!(sized(Fit::Broken(100.)) > 1.5 * sized(Fit::Larger(100.)));
        assert_eq!(rows_at(long, area, sized(Fit::Larger(100.))).0, [1]);
    }

    #[test]
    fn the_guessed_size_changes_only_for_chords_nobody_would_see() {
        let area = size(px(900.), px(324.));
        let sized = |text: &str| {
            let lines: Vec<_> = text.lines().map(Line::parse).collect();
            super::sized(&lines, area, 48.6, Fit::Guessed, 960., width)
        };
        for text in [CAPITALS, "[G] [C] [D]\nHoly", "[G]Holy [C]holy"] {
            assert_eq!(sized(text), (fit(text, area, 48.6), false), "{text:?}");
        }
        let many = NINE.replace("[G]\n", &"[Gmaj7] ".repeat(6));
        let many = many.replace("Holy holy", "\nHoly holy");
        let (at, breaks) = sized(&many);
        assert!(breaks && rows_at(&many, area, at).1 && rows_at(&many, area, at).0[0] > 1, "{at}");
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

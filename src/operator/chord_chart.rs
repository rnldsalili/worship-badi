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
/// The empty room over a capital, and under a letter without a tail, and under one with a tail, as shares of its size.
const ROW_ROOM: f32 = 0.24;
const TAIL_ROOM: f32 = 0.02;
/// The empty room beside a line's first and last letters, as a share of the lyric size.
const SIDE_ROOM: f32 = 0.03;

/// A length as GPUI lays it out: in whole pixels of the screen, each `dot` wide, or exact for 0.
fn snapped(length: f32, dot: f32) -> f32 {
    if dot == 0. { length } else { (length / dot - 0.5).ceil() * dot }
}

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
    /// syllable, and a word goes to the next row whole. `width`: a text's at a size; `dot`: as in `snapped`.
    fn widths(&self, size: f32, dot: f32, width: &impl Fn(&str, f32) -> f32) -> Vec<f32> {
        let small = size * CHORD_SCALE;
        let chord = |name: &str| if name.is_empty() { 0. } else { width(name, small) + snapped(small * CHORD_PAD, dot) };
        match self.kind {
            Kind::Chords => self.chords().map(chord).collect(),
            _ => self.words.iter().map(|parts| parts.iter().map(|(name, text)| chord(name).max(width(text, size))).sum()).collect(),
        }
    }

    /// Between its words, or its chords, with lyrics of `size`.
    fn gap(&self, size: f32, dot: f32) -> f32 {
        snapped(size * if self.kind == Kind::Chords { CHORD_GAP } else { WORD_GAP }, dot)
    }

    /// The empty room over its letters, as a share of the lyric size. An accent or a CJK letter may fill it.
    fn room_above(&self) -> f32 {
        match self.kind {
            Kind::Plain if !self.text.is_ascii() => TAIL_ROOM,
            Kind::Plain => ROW_ROOM,
            _ => ROW_ROOM * CHORD_SCALE,
        }
    }

    /// The empty room under its letters, as `room_above`.
    fn room_below(&self) -> f32 {
        let low = |c: char| !c.is_ascii() || "gjpqyJQ,;()[]{}/|_$@".contains(c);
        match self.kind {
            Kind::Chords => TAIL_ROOM,
            _ if self.words.iter().flatten().any(|(_, text)| text.contains(low)) => TAIL_ROOM,
            _ => ROW_ROOM,
        }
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
            let rows = wrapped(widths, line.gap(size, 0.), room);
            (widths.iter().all(|&w| w <= room) && (breaks || rows < 2.)).then(|| line.rows(rows))
        };
        lines.iter().zip(widths).map(rows).sum::<Option<f32>>().is_some_and(|rows| rows * size * LINE_HEIGHT <= height)
    };
    let widths = |size: f32| lines.iter().map(|line| line.widths(size, 0., &width)).collect::<Vec<_>>();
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

/// The size of a chart's lyrics, at most `guessed` by a guess, and whether its chord-only lines may break too. `usual`: the
/// area's height for `Guessed`, whose size no other is smaller than; `full`: how wide the window is; `dot`: as in `snapped`.
fn sized(
    lines: &[Line],
    area: Size<Pixels>,
    usual: Pixels,
    guessed: f32,
    how: Fit,
    (full, dot): (f32, f32),
    width: &impl Fn(&str, f32) -> f32,
) -> (f32, bool) {
    let guess = fit(lines, area, guessed);
    match how {
        Fit::Larger(max) | Fit::Broken(max) => {
            let breaks = matches!(how, Fit::Broken(_));
            let larger = fit_measured(lines, area, max, breaks, width).max(fit_measured(lines, area, guess, true, width));
            // What fits at the usual height fits here too: the area is as wide and no lower.
            let usual = sized(lines, size(area.width, usual), usual, guessed, Fit::Guessed, (full, dot), width);
            if usual.0 > larger { usual } else { (larger, true) }
        }
        Fit::Guessed => match cut(lines, area, guess, (full, dot), width) {
            true => (fit_measured(lines, area, guess, true, width), true),
            false => (guess, false),
        },
    }
}

/// Whether something of a chart drawn at `size` is out of sight: past a side of the window, `full` wide, as the area's
/// margins still show it, or above or below the area. Its chord-only lines don't break.
fn cut(lines: &[Line], area: Size<Pixels>, size: f32, (full, dot): (f32, f32), width: &impl Fn(&str, f32) -> f32) -> bool {
    let room = full - 2. * snapped((full - f32::from(area.width)) / 2., dot);
    let (mut rows, mut widest) = (0., 0f32);
    for line in lines {
        let (widths, gap) = (line.widths(size, dot, width), line.gap(size, dot));
        if line.kind == Kind::Chords {
            widest = widest.max(widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32);
            rows += line.rows(1.);
        } else {
            widest = widths.iter().copied().fold(widest, f32::max);
            rows += line.rows(wrapped(&widths, gap, room));
        }
    }
    // The chart is centred: what doesn't fit is half above and half below, where a row has some empty room of its own.
    let over = (rows * size * LINE_HEIGHT - f32::from(area.height)) / 2.;
    let room = lines.first().map_or(0., Line::room_above).min(lines.last().map_or(0., Line::room_below));
    over > size * room || widest - full > 2. * size * SIDE_ROOM
}

pub(super) fn chord_chart(text: &str, area: Size<Pixels>, usual: Pixels, max: f32, theme: &Theme, how: Fit, window: &Window) -> Div {
    let lines: Vec<Line> = text.lines().map(Line::parse).collect();
    let margin = f32::from(area.width) * 0.03;
    let inner = size(area.width - px(2. * margin), area.height);
    let (font, width) = (crate::output::slide_font(theme), crate::output::line_width(window));
    // GPUI lays a text out in whole points.
    let screen = (area.width.into(), 1. / window.scale_factor());
    let (lyric, breaks) = sized(&lines, inner, usual, max, how, screen, &|text: &str, size| width(text, &font, size).ceil());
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
    text.lines().map(Line::parse).map(|line| line.rows(wrapped(&line.widths(1., 0., &width), line.gap(1., 0.), letters * LETTER))).sum()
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
            for word in line.widths(size, 0., &width) {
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
                let sized = |how| super::sized(&lines, area, area.height, h * 0.15, how, (w * 1.06, 0.), &width);
                let (larger, broken) = (sized(Fit::Larger(h * 0.2)), sized(Fit::Broken(h * 0.2)));
                let cut = |at| super::cut(&lines, area, at, (w * 1.06, 0.), &width);
                let guess = fit(text, area, h * 0.15);
                assert!(cut(guess) || larger.0 >= guess, "{text:?} in {area:?}: {larger:?} < {guess}");
                for (at, breaks) in [larger, broken] {
                    let in_view = if breaks { rows_at(text, area, at).1 } else { !cut(at) };
                    assert!(in_view && at <= h * 0.2, "{text:?} in {area:?}: {at}");
                }
                assert!(broken.0 >= larger.0, "{text:?} in {area:?}: {broken:?} < {larger:?}");
            }
        }
        let area = size(px(1000.), px(600.));
        let lines: Vec<_> = long.lines().map(Line::parse).collect();
        let sized = |how| super::sized(&lines, area, area.height, 100., how, (1060., 0.), &width).0;
        assert!(sized(Fit::Broken(100.)) > 1.5 * sized(Fit::Larger(100.)));
        assert_eq!(rows_at(long, area, sized(Fit::Larger(100.))).0, [1]);
    }

    #[test]
    fn a_first_line_or_large_is_never_smaller_than_the_usual_chart() {
        // Four lines a little wider than `fit` guesses: as large as it shows them lower down, they are cut at the sides.
        let grace = "[G]AMAZING Grace HOW [C]Sweet THE [G]Sound\nThat [G]Saved A Wretch Like [D]Me\n[G]I Once Was Lost But [C]Now Am [G]Found\nWas [Em]Blind But [D]Now I [G]See";
        let nine = NINE.replace("[G]\n", &"[Gmaj7] ".repeat(9));
        let windows = (40..200).step_by(4).flat_map(|w| [0.45, 0.5625, 0.615, 0.628, 0.65, 0.69, 0.75, 1.33].map(|h| (w as f32 * 10., w as f32 * 10. * h)));
        for (w, h) in windows {
            for text in [grace, CAPITALS, NINE, &nine, "[G]圣哉圣哉圣哉 [C]全能的主神"] {
                let lines: Vec<_> = text.lines().map(Line::parse).collect();
                let area = |share: f32| size(px(w * 0.94), px(h * share));
                let sized = |share, how| super::sized(&lines, area(share), px(h * 0.6), h * 0.09, how, (w, 0.), &width);
                let usual = sized(0.6, Fit::Guessed).0;
                // Whole slide, then First line over one line and over two.
                for share in [0.6, 0.7, 0.74] {
                    let larger = h * (share * 0.15f32).max(0.09);
                    for how in [Fit::Larger(larger), Fit::Broken(larger)] {
                        let (at, breaks) = sized(share, how);
                        assert!(at >= usual, "{text:?} in {w}x{h}, {share}: {at} < {usual}");
                        let in_view = if breaks { rows_at(text, area(share), at).1 } else { !super::cut(&lines, area(share), at, (w, 0.), &width) };
                        assert!(in_view, "{text:?} in {w}x{h}, {share}: {at}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_guessed_size_changes_only_for_a_chart_out_of_sight() {
        let sized = |text: &str, area: Size<Pixels>| {
            let lines: Vec<_> = text.lines().map(Line::parse).collect();
            super::sized(&lines, area, area.height, f32::from(area.height) * 0.15, Fit::Guessed, (f32::from(area.width) / 0.94, 0.), &width)
        };
        let wide = size(px(900.), px(300.));
        let long = |letters| format!("[G]{}", "圣".repeat(letters));
        // The last is wider than the area, and not than the window.
        for text in [CAPITALS, "[G] [C] [D]\nHoly", "[G]Holy [C]holy", &long(20)] {
            assert_eq!(sized(text, wide), (fit(text, wide, 45.), false), "{text:?}");
        }
        let many = NINE.replace("[G]\n", &"[Gmaj7] ".repeat(6)).replace("Holy holy", "\nHoly holy");
        for (text, area) in [(&*many, wide), (CAPITALS, size(px(960.), px(460.))), (&long(22), wide)] {
            let (at, breaks) = sized(text, area);
            assert!(breaks && rows_at(text, area, at).1, "{text:?}: {at}");
        }
    }

    #[test]
    fn a_chart_is_cut_where_its_letters_are_and_not_their_empty_room() {
        let one_word = |width: f32| super::cut(&[Line::parse("Holy")], size(px(940.), px(300.)), 100., (1000., 0.), &|_, _| width);
        assert!(!one_word(1005.) && one_word(1007.));
        // Two rows of 100 px letters; `over`: what of them is above the area, and as much below.
        let cut = |text: &str, over: f32| {
            let lines: Vec<_> = text.lines().map(Line::parse).collect();
            let height = lines.iter().map(|line| line.rows(1.)).sum::<f32>() * 120. - 2. * over;
            super::cut(&lines, size(px(940.), px(height)), 100., (1000., 0.), &width)
        };
        for (text, room) in [("HOLY\nHOLY", 24.), ("[G]HOLY\nHOLY", 14.4), ("HOLY\nholy", 2.), ("ÉL\nHOLY", 2.), ("HOLY\n[G] [C]", 2.)] {
            assert!(!cut(text, room - 0.5) && cut(text, room + 0.5), "{text:?}");
        }
    }

    #[test]
    fn a_row_breaks_where_gpui_breaks_it_with_gaps_in_whole_pixels() {
        let lines = [Line::parse("Holy holy holy")];
        // Words of 101 px at 50; the gaps of 15.3 at 51 are 15 in whole pixels.
        let cut = |dot, room: f32| super::cut(&lines, size(px(room), px(62.)), 51., (room, dot), &|_, _| 101.);
        assert!(cut(0., 333.3) && !cut(1., 333.3) && cut(1., 332.9));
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

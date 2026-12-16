//! What goes on which page, and where: the run sheet and lyric sheets as paragraphs, and their
//! pagination into columns and pages. Pure; `pdf` measures and draws.
use crate::chords::{self, Kind, Line};
use crate::db::{Item, Song, SongHead};
use crate::song;
use icu_segmenter::GraphemeClusterSegmenter;

/// Paper sizes: setting value, label, width and height in points.
// "A4" is in no locale file: `t!` shows it as it is.
pub(crate) const PAPERS: [(&str, &str, f64, f64); 2] = [("a4", "A4", 595.28, 841.89), ("letter", tk!("US Letter"), 612., 792.)];
/// Margins on every side: setting value, label, points.
pub(crate) const MARGINS: [(&str, &str, f64); 3] =
    [("narrow", tk!("Narrow"), 36.), ("normal", tk!("Normal"), 54.), ("wide", tk!("Wide"), 72.)];
/// Body text sizes: setting value, label, points. The last two are for reading from a stand or with weak eyes; their
/// labels are in no locale file, like "A4".
pub(crate) const SIZES: [(&str, &str, f64); 5] = [
    ("small", tk!("Small"), 10.),
    ("normal", tk!("Normal"), 12.),
    ("large", tk!("Large"), 14.),
    ("18", "18 pt", 18.),
    ("24", "24 pt", 24.),
];

/// Page setup, saved in the `print_*` settings. Margin and size are indexes into their tables.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Setup {
    pub paper: usize,
    pub margin: usize,
    pub size: usize,
    /// Columns on lyric sheets (1 or 2); the run sheet always has one.
    pub columns: usize,
    /// Each song of a service's lyric sheets starts a page.
    pub new_page: bool,
    /// Lyric sheets have their chords above the words.
    pub chords: bool,
}

impl Setup {
    /// From the settings (`get`), defaulting the paper to what the locale measures in.
    pub fn load(get: impl Fn(&str) -> Option<String>, metric: bool) -> Setup {
        let ix = |key: &str, keys: &[&str], default: usize| {
            get(key).and_then(|v| keys.iter().position(|k| *k == v)).unwrap_or(default)
        };
        Setup {
            paper: ix("print_paper", &PAPERS.map(|p| p.0), if metric { 0 } else { 1 }),
            margin: ix("print_margins", &MARGINS.map(|m| m.0), 1),
            size: ix("print_text", &SIZES.map(|s| s.0), 1),
            columns: if get("print_columns").as_deref() == Some("2") { 2 } else { 1 },
            new_page: get("print_new_page").as_deref() == Some("on"),
            chords: get("print_chords").as_deref() == Some("on"),
        }
    }

    /// The settings to save.
    pub fn settings(&self) -> [(&'static str, String); 6] {
        let switch = |on| String::from(if on { "on" } else { "off" });
        [
            ("print_paper", PAPERS[self.paper].0.into()),
            ("print_margins", MARGINS[self.margin].0.into()),
            ("print_text", SIZES[self.size].0.into()),
            ("print_columns", self.columns.to_string()),
            ("print_new_page", switch(self.new_page)),
            ("print_chords", switch(self.chords)),
        ]
    }

    /// Page width and height in points.
    pub fn page(&self) -> (f64, f64) {
        (PAPERS[self.paper].2, PAPERS[self.paper].3)
    }

    /// Body text size in points.
    pub fn base(&self) -> f64 {
        SIZES[self.size].2
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Style {
    /// Service name, song title.
    Title,
    /// Service date, song author (grey).
    Subtitle,
    /// A numbered run sheet item.
    Heading,
    /// A service header: a divider, not numbered.
    Section,
    /// A lyric section's name ("Chorus"), small and grey.
    Label,
    Body,
    /// A chord above the words: bold and a little smaller, so it tells itself from them without colour.
    Chord,
    /// An operator note, in italics.
    Note,
    /// Copyright line and footer (grey).
    Small,
}

impl Style {
    pub const ALL: [Style; 9] = [
        Style::Title,
        Style::Subtitle,
        Style::Heading,
        Style::Section,
        Style::Label,
        Style::Body,
        Style::Chord,
        Style::Note,
        Style::Small,
    ];

    /// Point size at body size `base`.
    pub fn size(self, base: f64) -> f64 {
        match self {
            Style::Title => base * 1.6,
            Style::Section => base * 1.3,
            Style::Heading => base * 1.1,
            Style::Subtitle | Style::Body | Style::Note => base,
            Style::Chord => base * 0.9,
            Style::Label => base * 0.8,
            // The footer's two halves share one line, at 24 pt too.
            Style::Small => (base * 0.8).min(14.),
        }
    }

    pub fn bold(self) -> bool {
        matches!(self, Style::Title | Style::Section | Style::Heading | Style::Label | Style::Chord)
    }

    pub fn italic(self) -> bool {
        self == Style::Note
    }

    pub fn grey(self) -> bool {
        matches!(self, Style::Subtitle | Style::Label | Style::Small)
    }
}

/// A block of text; '\n' breaks lines within it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Para {
    pub text: String,
    pub style: Style,
    /// Space above, in body lines; dropped at the top of a column.
    pub gap: f64,
    /// Stays in one column with the next paragraph, when they fit in one.
    pub keep: bool,
    /// Starts a new page.
    pub page: bool,
    /// `text` has `[G]` chords to set above its words.
    pub chords: bool,
}

fn para(text: impl Into<String>, style: Style, gap: f64, keep: bool) -> Para {
    Para { text: text.into(), style, gap, keep, page: false, chords: false }
}

/// A paragraph placed on a page: `y` is its top, from the page's top edge, in points. `shaped` is what
/// `Typeset::measure` made of it, for drawing it without shaping it again.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed<T = ()> {
    pub text: String,
    pub style: Style,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub shaped: T,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page<T = ()> {
    pub items: Vec<Placed<T>>,
    /// Footer: "Printed <date>" on the left, "Page n of m" on the right.
    pub footer: (String, String),
}

/// Sets text in the fonts it will be drawn with: `pdf` does, tests fake it.
pub(crate) trait Typeset {
    type Shaped;
    /// The height of `text` wrapped at `width`, in points, and the text shaped (kept in its `Placed`).
    fn measure(&self, text: &str, style: Style, width: f64) -> (f64, Self::Shaped);
    /// Where `text`'s byte `at` starts when it is set on one line, from its left edge.
    fn offset(&self, text: &str, style: Style, at: usize) -> f64;
    /// How far under its top the first baseline of a text measured `w` by `h` is. Fonts differ (Latin, Hangul).
    fn baseline(&self, shaped: &Self::Shaped, w: f64, h: f64) -> f64;

    /// Width of one line of `text`.
    fn width(&self, text: &str, style: Style) -> f64 {
        self.offset(text, style, text.len())
    }
}

/// A run sheet row: its number in the service list (None = a header), title, detail and note.
pub(crate) struct RunItem {
    pub number: Option<usize>,
    pub title: String,
    pub detail: String,
    pub note: String,
}

/// What a run sheet says of an item besides its title: kind, and for a song its author, key,
/// tempo and order. `listed` is what the service list shows under it (translation, countdown
/// length, "Song deleted").
pub(crate) fn item_detail(item: &Item, song: Option<&Song>, listed: &str) -> String {
    match (item, song) {
        (Item::Song { .. }, Some(s)) => {
            let key = (!s.key.trim().is_empty()).then(|| t!("Key %{key}", key = s.key.trim()).into_owned());
            let tempo = (s.tempo > 0).then(|| t!("%{tempo} BPM", tempo = s.tempo).into_owned());
            let order = s.arrangement.trim();
            let order = (!order.is_empty()).then(|| t!("Order: %{order}", order = order).into_owned());
            let author = Some(s.author.trim().to_string()).filter(|a| !a.is_empty());
            [Some(t!("Song").into_owned()), author, key, tempo, order].into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
        (Item::Passage { .. }, _) => t!("Bible passage · %{version}", version = listed).into(),
        _ => listed.to_string(),
    }
}

/// The run sheet: service name and date, then each item numbered as the service list numbers it,
/// headers as unnumbered dividers, with its detail and the operator's note in italics.
pub(crate) fn run_sheet(name: &str, date: Option<&str>, items: &[RunItem]) -> Vec<Para> {
    let mut out = vec![para(name, Style::Title, 0., date.is_some())];
    out.extend(date.map(|d| para(d, Style::Subtitle, 0.2, false)));
    for (ix, it) in items.iter().enumerate() {
        let Some(n) = it.number else {
            out.push(para(&it.title, Style::Section, if ix == 0 { 1.2 } else { 1.6 }, true));
            continue;
        };
        let (detail, note) = (!it.detail.is_empty(), !it.note.trim().is_empty());
        out.push(para(format!("{n}. {}", it.title), Style::Heading, 0.9, detail || note));
        if detail {
            out.push(para(&it.detail, Style::Body, 0.1, note));
        }
        if note {
            out.push(para(it.note.trim(), Style::Note, 0.2, false));
        }
    }
    out
}

/// Lyric sheets: each song's title and author, its sections in arrangement order (lyrics order
/// if none), and `copyright` (the output's copyright line) under it. With `with_chords` a song that has chords
/// gets them, its chord-only lines and its key; without, or for a song without any, none of it.
pub(crate) fn lyric_sheets(songs: &[(Song, String)], new_page: bool, with_chords: bool) -> Vec<Para> {
    let mut out = vec![];
    for (ix, (song, copyright)) in songs.iter().enumerate() {
        let chorded = with_chords && chords::has_chords(&song.lyrics);
        let key = (chorded && !song.key.trim().is_empty()).then(|| t!("Key %{key}", key = song.key.trim()).into_owned());
        let author = Some(song.author.trim().to_string()).filter(|a| !a.is_empty());
        let author = [author, key].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        out.push(Para { page: new_page && ix > 0, ..para(song.title.trim(), Style::Title, 2.2, true) });
        if !author.is_empty() {
            out.push(para(author, Style::Subtitle, 0.1, true));
        }
        let slides = match chorded {
            true => song::played_slides(&song.lyrics, &song.arrangement),
            false => song::parse_slides(&song.lyrics, &song.arrangement, 0),
        };
        for section in slides.chunk_by(|a, b| a.label == b.label) {
            let label = section[0].label.trim();
            if !label.is_empty() {
                out.push(para(label, Style::Label, 1., true));
            }
            for (i, slide) in section.iter().enumerate() {
                let gap = match (i, label.is_empty()) {
                    (0, false) => 0.15,
                    (0, true) => 1.,
                    _ => 0.6,
                };
                let chords = chorded && chords::has_chords(&slide.chords);
                let text = if chords { &slide.chords } else { &slide.text };
                out.push(Para { chords, ..para(text, Style::Body, gap, false) });
            }
        }
        if !copyright.is_empty() {
            // The copyright line stays with the last verse.
            if let Some(last) = out.last_mut() {
                last.keep = true;
            }
            out.push(para(copyright, Style::Small, 1., false));
        }
    }
    out
}

/// The song index: every song in `songs`' order, its author and key under its title.
pub(crate) fn song_index(songs: &[SongHead]) -> Vec<Para> {
    let mut out = vec![para(t!("Song index"), Style::Title, 0., true)];
    for s in songs {
        let key = (!s.key.trim().is_empty()).then(|| t!("Key %{key}", key = s.key.trim()).into_owned());
        let author = Some(s.author.trim().to_string()).filter(|a| !a.is_empty());
        let detail = [author, key].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        out.push(para(s.title.trim(), Style::Body, 0.5, !detail.is_empty()));
        if !detail.is_empty() {
            out.push(para(detail, Style::Small, 0., false));
        }
    }
    out
}

/// The one-page guide: each key with what it does, then what to do when the screen is wrong. `more` names the rest.
pub(crate) fn guide(keys: &[(String, String)], help: &[(String, String)], more: &str) -> Vec<Para> {
    let mut out = vec![para("Worship Badi", Style::Title, 0., true), para(t!("One-page guide"), Style::Subtitle, 0.1, true)];
    for (title, rows) in [(t!("Keys"), keys), (t!("When the screen is wrong"), help)] {
        out.push(para(title, Style::Section, 1., true));
        for (what, then) in rows {
            out.push(para(what, Style::Heading, 0.5, true));
            out.push(para(then, Style::Body, 0., false));
        }
    }
    out.push(para(more, Style::Note, 1., false));
    out
}

/// `text` in pieces that each fit a column: its lines, and a line too tall for one halved at its spaces.
fn pieces<'a>(text: &'a str, fits: &dyn Fn(&str) -> bool) -> Vec<&'a str> {
    text.lines()
        .flat_map(|line| {
            let spaces = line.char_indices().filter(|(_, c)| c.is_whitespace()).map(|(at, _)| at);
            match spaces.min_by_key(|at| at.abs_diff(line.len() / 2)).map(|at| (line[..at].trim(), line[at..].trim())) {
                Some((a, b)) if !a.is_empty() && !b.is_empty() && !fits(line) => [pieces(a, fits), pieces(b, fits)].concat(),
                _ => vec![line],
            }
        })
        .collect()
}

/// Texts beside each other on a row, each with its left edge.
type Runs = Vec<(String, f64)>;

/// Chords and the text under them on one row.
struct Row {
    chords: Runs,
    words: Runs,
    /// Where the words end.
    end: f64,
    /// Where the next chord may start.
    clear: f64,
}

/// One word's parts, (chord, text) as `chords::Line` splits them, from `x` on: each chord where its syllable starts in
/// the word as it is drawn. A chord that would touch the one before it moves right of it with its syllable (at least
/// `pad` apart), and one with no text of its own takes its own width.
// shortcut: words run left to right, as on the stage's Chords layout; a right-to-left lyric with chords needs its rows
// mirrored.
fn set_word<S: Typeset>(ts: &S, parts: &[(&str, &str)], x: f64, mut clear: f64, pad: f64) -> Row {
    let (mut chords, mut words, mut run, mut from) = (vec![], vec![], String::new(), x);
    for &(chord, text) in parts {
        let syllable = run.len();
        run += text;
        if chord.is_empty() {
            continue;
        }
        let at = from + ts.offset(&run, Style::Body, syllable);
        let start = at.max(clear);
        if start > at {
            run.truncate(syllable);
            words.push((std::mem::replace(&mut run, text.to_string()), from));
            from = start;
        }
        chords.push((chord.to_string(), start));
        clear = start + ts.width(chord, Style::Chord) + pad;
    }
    let bare = parts.last().is_some_and(|(_, text)| text.is_empty());
    let end = if bare { clear - pad } else { from + ts.width(&run, Style::Body) };
    words.push((run, from));
    Row { chords, words, end, clear }
}

/// `words` on rows at most `width` wide. A word and its chords never part, unless the word alone is wider than a row.
fn set_rows<S: Typeset>(ts: &S, words: &[Vec<(&str, &str)>], width: f64, pad: f64) -> Vec<Row> {
    let fits = |row: &Row| row.end.max(row.clear - pad) <= width;
    let space = ts.offset("n n", Style::Body, 2) - ts.offset("n n", Style::Body, 1);
    let mut rows: Vec<Row> = vec![];
    for word in words {
        if let Some(row) = rows.last_mut() {
            let next = set_word(ts, word, row.end + space, row.clear, pad);
            if fits(&next) {
                row.chords.extend(next.chords);
                row.words.extend(next.words);
                (row.end, row.clear) = (next.end, next.clear);
                continue;
            }
        }
        let row = set_word(ts, word, 0., 0., pad);
        if fits(&row) {
            rows.push(row);
            continue;
        }
        // Too wide for any row: character by character, as many as fit on each.
        let letters: Vec<(&str, &str)> = word
            .iter()
            .flat_map(|&(chord, text)| {
                let ends: Vec<usize> = GraphemeClusterSegmenter::new().segment_str(text).collect();
                let first = ends.get(1).copied().unwrap_or(0);
                let rest = ends.into_iter().skip(1).collect::<Vec<_>>();
                let rest: Vec<_> = rest.windows(2).map(|w| ("", &text[w[0]..w[1]])).collect();
                std::iter::once((chord, &text[..first])).chain(rest)
            })
            .collect();
        let mut left = &letters[..];
        while !left.is_empty() {
            let (mut most, mut over) = (1, left.len() + 1);
            while most + 1 < over {
                let n = (most + over) / 2;
                if fits(&set_word(ts, &left[..n], 0., 0., pad)) { most = n } else { over = n }
            }
            rows.push(set_word(ts, &left[..most], 0., 0., pad));
            left = &left[most..];
        }
    }
    rows
}

/// What stays in one piece on a page: a paragraph, or a part of one taller than a column.
struct Block<T> {
    /// Space above, in points; dropped at the top of a column.
    gap: f64,
    keep: bool,
    page: bool,
    h: f64,
    /// What is drawn, placed from the block's top left corner.
    items: Vec<Placed<T>>,
}

fn block<T>(gap: f64, h: f64, items: Vec<Placed<T>>) -> Block<T> {
    Block { gap, keep: false, page: false, h, items }
}

/// `runs` beside each other on one baseline, under `y`: the row's height and what is drawn.
fn set_runs<S: Typeset>(ts: &S, runs: Runs, style: Style, y: f64) -> (f64, Vec<Placed<S::Shaped>>) {
    let runs = runs.into_iter().filter(|(text, _)| !text.is_empty());
    let mut items: Vec<_> = runs
        .map(|(text, x)| {
            // A point wider than the text, so it never wraps.
            let w = ts.width(&text, style).ceil() + 1.;
            let (h, shaped) = ts.measure(&text, style, w);
            // `y` is its baseline until the lowest one is known.
            Placed { y: ts.baseline(&shaped, w, h), text, style, x, w, h, shaped }
        })
        .collect();
    let lowest = items.iter().map(|p| p.y).fold(0., f64::max);
    for p in &mut items {
        p.y = y + lowest - p.y;
    }
    (items.iter().map(|p| p.y - y + p.h).fold(0., f64::max), items)
}

/// A verse with `[G]` chords in rows that each stay in one piece: chords with the words under them, a chord-only line
/// as a row of chords, a line without chords as it prints in any verse. A little space above a chord row ties it to the
/// words under it, not to the line above.
fn chord_rows<S: Typeset>(ts: &S, text: &str, width: f64, tall: f64, base: f64) -> Vec<Block<S::Shaped>> {
    let mut out = vec![];
    for line in text.lines().map(Line::parse) {
        let rows = match line.kind {
            Kind::Plain => {
                out.extend(whole_or_pieces(ts, line.text, Style::Body, width, tall));
                continue;
            }
            Kind::Chords => set_rows(ts, &line.chords().map(|c| vec![(c, "")]).collect::<Vec<_>>(), width, base),
            Kind::Chorded => set_rows(ts, &line.words, width, base * 0.4),
        };
        for row in rows {
            let (above, mut items) = set_runs(ts, row.chords, Style::Chord, 0.);
            let (h, words) = set_runs(ts, row.words, Style::Body, above);
            items.extend(words);
            out.push(block(if above > 0. { base * 0.3 } else { 0. }, above + h, items));
        }
    }
    out
}

/// `text` in one piece, or in `pieces` when it is taller than a column (`tall`).
fn whole_or_pieces<S: Typeset>(ts: &S, text: &str, style: Style, w: f64, tall: f64) -> Vec<Block<S::Shaped>> {
    let piece =
        |text: &str, (h, shaped)| block(0., h, vec![Placed { text: text.into(), style, x: 0., y: 0., w, h, shaped }]);
    let whole = ts.measure(text, style, w);
    if whole.0 <= tall {
        return vec![piece(text, whole)];
    }
    let fits = |line: &str| ts.measure(line, style, w).0 <= tall;
    pieces(text, &fits).into_iter().map(|line| piece(line, ts.measure(line, style, w))).collect()
}

/// Lays `paras` out on pages of `setup` in `columns` columns, set by `ts`; `printed` goes in every page's footer.
pub(crate) fn layout<S: Typeset>(
    paras: &[Para],
    setup: &Setup,
    columns: usize,
    printed: &str,
    ts: &S,
) -> Vec<Page<S::Shaped>> {
    let (page_w, page_h) = setup.page();
    let (margin, base) = (MARGINS[setup.margin].2, setup.base());
    let columns = columns.max(1);
    let col_gap = base * 2.;
    let col_w = (page_w - 2. * margin - col_gap * (columns - 1) as f64) / columns as f64;
    let (top, bottom) = (margin, page_h - margin - footer_height(base));

    // A paragraph taller than a whole column is split, so it can break.
    let mut blocks: Vec<Block<S::Shaped>> = vec![];
    for p in paras {
        let mut parts = match p.chords {
            true => chord_rows(ts, &p.text, col_w, bottom - top, base),
            false => whole_or_pieces(ts, &p.text, p.style, col_w, bottom - top),
        };
        // Rows that fit a column together stay together, unless that leaves the label above them alone.
        if parts.len() > 1 {
            let above: f64 = blocks.iter().rev().take_while(|b| b.keep).map(|b| b.gap + b.h).sum();
            let h = parts.iter().map(|part| part.gap + part.h).sum::<f64>() - parts[0].gap;
            if p.chords && above + p.gap * base + h <= bottom - top {
                let mut whole = block(0., -parts[0].gap, vec![]);
                for part in parts {
                    let y = whole.h + part.gap;
                    whole.items.extend(part.items.into_iter().map(|item| Placed { y: y + item.y, ..item }));
                    whole.h = y + part.h;
                }
                parts = vec![whole];
            }
        }
        if let Some(first) = parts.first_mut() {
            (first.gap, first.page) = (p.gap * base, p.page);
        }
        if let Some(last) = parts.last_mut() {
            last.keep = p.keep;
        }
        blocks.extend(parts);
    }

    let mut pages: Vec<Vec<Placed<S::Shaped>>> = vec![vec![]];
    let (mut col, mut y) = (0, top);
    for ix in 0..blocks.len() {
        let items = std::mem::take(&mut blocks[ix].items);
        let b = &blocks[ix];
        if b.page && !pages.last().is_some_and(|pg| pg.is_empty()) {
            pages.push(vec![]);
            (col, y) = (0, top);
        }
        let gap = |at: f64| if at == top { 0. } else { b.gap };
        // This block and those it keeps with, up to the next page break.
        let mut chain = b.h;
        let mut prev = b;
        for next in &blocks[ix + 1..] {
            if !prev.keep || next.page {
                break;
            }
            chain += next.gap + next.h;
            prev = next;
        }
        let fits = |need: f64| y + gap(y) + need <= bottom;
        if y > top && (!fits(b.h) || (!fits(chain) && chain <= bottom - top)) {
            if col + 1 < columns {
                col += 1;
            } else {
                pages.push(vec![]);
                col = 0;
            }
            y = top;
        }
        let at = y + gap(y);
        let x = margin + col as f64 * (col_w + col_gap);
        let page = pages.last_mut().expect("starts with a page");
        page.extend(items.into_iter().map(|p| Placed { x: x + p.x, y: at + p.y, ..p }));
        y = at + b.h;
    }
    let total = pages.len();
    pages
        .into_iter()
        .enumerate()
        .map(|(ix, items)| {
            let page = t!("Page %{n} of %{total}", n = ix + 1, total = total).into();
            let footer = (t!("Printed %{date}", date = printed).into(), page);
            Page { items, footer }
        })
        .collect()
}

/// Height kept free above the bottom margin for the footer.
pub(crate) fn footer_height(base: f64) -> f64 {
    Style::Small.size(base) * 1.5 + base
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const SETUP: Setup = Setup { paper: 0, margin: 1, size: 1, columns: 1, new_page: false, chords: false };

    /// Every line (and every wrapped 80 characters) is 20 pt tall; a character is 6 pt wide.
    struct Fake;

    impl Typeset for Fake {
        type Shaped = ();

        fn measure(&self, text: &str, _: Style, _: f64) -> (f64, ()) {
            (text.lines().map(|l| l.chars().count().div_ceil(80).max(1)).sum::<usize>() as f64 * 20., ())
        }

        fn offset(&self, text: &str, _: Style, at: usize) -> f64 {
            text[..at].chars().count() as f64 * 6.
        }

        fn baseline(&self, _: &(), _: f64, _: f64) -> f64 {
            15.
        }
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.items.iter().map(|p| p.text.as_str()).collect()
    }

    /// Run by both writers' tests with their fonts: chords over syllables in kerned, ligature, accented and Korean text,
    /// within the column, not touching, and every word of a row on one baseline.
    pub(in crate::operator::print) fn sets_chords_over_their_words<S: Typeset>(ts: &S) {
        let lines = ["[G]AVATo[C]WAy f[D]inest of[G]fice", "Cora[Bb]ção é[Ebmaj7] ni[F]ño", "[G]주 하나[C]님 Lord [D]지으[Em7]신 모든", "[G]see[C][G]"];
        for (line, width) in lines.iter().flat_map(|l| [(l, 70.), (l, 150.), (l, 400.)]) {
            let mut seen = vec![];
            for row in chord_rows(ts, line, width, 1000., 12.) {
                let (chords, words): (Vec<_>, Vec<_>) = row.items.iter().partition(|p| p.style == Style::Chord);
                for p in &row.items {
                    assert!(p.x + ts.width(&p.text, p.style) <= width + 0.01, "{line:?} at {width}: {:?} runs out", p.text);
                    assert!(p.y + p.h <= row.h + 0.01, "{line:?}: {:?} is under its row", p.text);
                }
                for pair in [&chords, &words].into_iter().flat_map(|row| row.windows(2)) {
                    let (a, b) = (pair[0], pair[1]);
                    assert!(a.x + ts.width(&a.text, a.style) < b.x, "{line:?} at {width}: {:?} touches {:?}", a.text, b.text);
                    let baseline = |p: &Placed<S::Shaped>| p.y + ts.baseline(&p.shaped, p.w, p.h);
                    assert!((baseline(a) - baseline(b)).abs() < 0.01, "{line:?}: {:?} and {:?}", a.text, b.text);
                }
                seen.extend(chords.iter().map(|c| c.text.clone()));
                if let (Some(c), Some(w)) = (chords.first(), words.first()) {
                    assert!(c.y + c.h <= w.y + w.h / 2., "{line:?}: the chords are above the words");
                }
            }
            let named = chords::segments(line).into_iter().map(|(c, _)| c).filter(|c| !c.is_empty());
            assert_eq!(seen, named.collect::<Vec<_>>(), "{line:?} at {width}");
        }
        // Mid-word, a chord's place is that of its letter in the whole word as it is drawn, kerning included.
        let row = chord_rows(ts, "AVATo[C]WAy", 400., 1000., 12.).remove(0);
        let found = |text: &str| row.items.iter().find(|p| p.text == text).map(|p| p.x);
        assert_eq!((found("AVAToWAy"), found("C")), (Some(0.), Some(ts.offset("AVAToWAy", Style::Body, 5))));
        let (before, all) = (ts.offset("AVAToWAy", Style::Body, 5), ts.width("AVAToWAy", Style::Body));
        assert!(before > all * 0.4 && before < all * 0.8, "{before} of {all}");
        // After an accent and after Hangul the index is still the letter's: bytes, not characters.
        let nino = (ts.offset("niño", Style::Body, "niñ".len()), ts.width("niño", Style::Body));
        assert!(nino.0 > nino.1 * 0.5 && nino.0 < nino.1, "{nino:?}");
        let hangul = (ts.offset("하나님", Style::Body, "하나".len()), ts.width("하나님", Style::Body));
        assert!((hangul.0 - hangul.1 * 2. / 3.).abs() < 1., "{hangul:?}");
    }

    #[test]
    fn paper_follows_the_locale_until_chosen() {
        let none = |_: &str| None;
        assert_eq!(Setup::load(none, true).page(), (595.28, 841.89));
        assert_eq!(Setup::load(none, false).page(), (612., 792.));
        let chosen = |k: &str| (k == "print_paper").then(|| "a4".to_string());
        assert_eq!(Setup::load(chosen, false).paper, 0);
        let all = |k: &str| match k {
            "print_margins" => Some("wide".to_string()),
            "print_text" => Some("large".into()),
            "print_columns" => Some("2".into()),
            "print_new_page" | "print_chords" => Some("on".into()),
            _ => Some("nonsense".into()),
        };
        let setup = Setup::load(all, true);
        assert_eq!(setup, Setup { paper: 0, margin: 2, size: 2, columns: 2, new_page: true, chords: true });
        // Sizes of later versions are named by their number; an older app reads them as Normal.
        let big = |k: &str| (k == "print_text").then(|| "24".to_string());
        assert_eq!(Setup::load(big, true).base(), 24.);
        let saved = setup.settings();
        assert_eq!(Setup::load(|k| saved.iter().find(|s| s.0 == k).map(|s| s.1.clone()), false), setup);
    }

    #[test]
    fn run_sheet_numbers_items_not_headers_and_keeps_notes() {
        let item = |number, title: &str, detail: &str, note: &str| RunItem {
            number,
            title: title.into(),
            detail: detail.into(),
            note: note.into(),
        };
        let items = [
            item(None, "Worship", "", ""),
            item(Some(1), "Amazing Grace", "Song · Key G", "Start soft"),
            item(None, "Word", "", ""),
            item(Some(2), "John 3:16", "Bible passage · KJV", ""),
        ];
        let paras = run_sheet("Sunday", Some("Sun 13 Dec"), &items);
        let got: Vec<(&str, Style)> = paras.iter().map(|p| (p.text.as_str(), p.style)).collect();
        assert_eq!(
            got,
            [
                ("Sunday", Style::Title),
                ("Sun 13 Dec", Style::Subtitle),
                ("Worship", Style::Section),
                ("1. Amazing Grace", Style::Heading),
                ("Song · Key G", Style::Body),
                ("Start soft", Style::Note),
                ("Word", Style::Section),
                ("2. John 3:16", Style::Heading),
                ("Bible passage · KJV", Style::Body),
            ]
        );
        assert!(paras[2].keep && paras[3].keep && paras[4].keep && !paras[5].keep);
    }

    #[test]
    fn item_details() {
        let song = Song {
            author: "John Newton".into(),
            key: "G".into(),
            tempo: 72,
            arrangement: "V1 C V2".into(),
            ..Song::default()
        };
        let song_item = Item::song(1, "Amazing Grace".into());
        assert_eq!(item_detail(&song_item, Some(&song), "x"), "Song · John Newton · Key G · 72 BPM · Order: V1 C V2");
        assert_eq!(item_detail(&song_item, Some(&Song::default()), "x"), "Song");
        assert_eq!(item_detail(&song_item, None, "Song deleted"), "Song deleted");
        let (label, second_bible_id) = ("John 3".into(), None);
        let passage = Item::Passage { bible_id: 1, book: 43, chapter: 3, verse_start: None, verse_end: None, label, second_bible_id, more: vec![] };
        assert_eq!(item_detail(&passage, None, "KJV"), "Bible passage · KJV");
        let countdown = Item::Countdown { label: "".into(), minutes: 5, until: None, theme_id: None };
        assert_eq!(item_detail(&countdown, None, "Countdown · 5 min"), "Countdown · 5 min");
    }

    #[test]
    fn lyric_sheets_follow_the_order_and_end_with_the_copyright_line() {
        let song = Song {
            title: "Amazing Grace".into(),
            author: "John Newton".into(),
            lyrics: "[Verse 1]\n[G]Amazing grace\n[Chorus]\nMy chains\n[Verse 2]\nTwas grace".into(),
            arrangement: "V1 C V2 C".into(),
            ..Song::default()
        };
        let copyright = "Amazing Grace · John Newton · © Public Domain · CCLI Song # 22025 · CCLI Licence # 12345";
        let paras = lyric_sheets(&[(song.clone(), copyright.into())], false, false);
        let got: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(
            got,
            [
                "Amazing Grace",
                "John Newton",
                "Verse 1",
                "Amazing grace",
                "Chorus",
                "My chains",
                "Verse 2",
                "Twas grace",
                "Chorus",
                "My chains",
                copyright
            ]
        );
        assert_eq!(paras.last().map(|p| p.style), Some(Style::Small));
        // No arrangement: lyrics order. No copyright or CCLI: no line.
        let plain = lyric_sheets(&[(Song { arrangement: String::new(), ..song.clone() }, String::new())], true, false);
        assert_eq!(plain.iter().filter(|p| p.text == "My chains").count(), 1);
        assert_eq!(plain.last().map(|p| p.text.as_str()), Some("Twas grace"));
        // Each song on a new page: the second title starts one.
        let two = lyric_sheets(&[(song.clone(), String::new()), (song, String::new())], true, false);
        assert_eq!(two.iter().filter(|p| p.page).count(), 1);
    }

    /// What a chorded verse prints as, row by row: (text, x) of its chords, then of its words.
    fn rows(text: &str, width: f64) -> Vec<(Runs, Runs)> {
        let of = |b: &Block<()>, chords: bool| {
            let items = b.items.iter().filter(|p| (p.style == Style::Chord) == chords);
            items.map(|p| (p.text.clone(), p.x)).collect()
        };
        chord_rows(&Fake, text, width, 1000., 10.).iter().map(|b| (of(b, true), of(b, false))).collect()
    }

    fn at(runs: &[(&str, f64)]) -> Runs {
        runs.iter().map(|(text, x)| (text.to_string(), *x)).collect()
    }

    #[test]
    fn lyric_sheets_with_chords() {
        let song = Song {
            title: "Amazing Grace".into(),
            author: "John Newton".into(),
            key: "G".into(),
            lyrics: "[Intro]\n[G] [C]\n[A]\nno chords\n[Verse 1]\n[G]Amazing grace\nhow sweet".into(),
            arrangement: "V1 I A V1".into(),
            ..Song::default()
        };
        let sheet = |song: &Song, chords| lyric_sheets(&[(song.clone(), "©".into())], false, chords);
        let got: Vec<_> = sheet(&song, true).into_iter().map(|p| (p.text, p.chords)).collect();
        let verse = [("Verse 1", false), ("[G]Amazing grace\nhow sweet", true)];
        // `[A]` alone is a section; a section of chord-only lines prints; the order and its repeats hold.
        let middle = [("Intro", false), ("[G] [C]", true), ("A", false), ("no chords", false)];
        let expected = [&[("Amazing Grace", false), ("John Newton · Key G", false)][..], &verse, &middle, &verse, &[("©", false)]];
        assert_eq!(got, expected.concat().into_iter().map(|(t, c)| (t.to_string(), c)).collect::<Vec<_>>());
        assert!(sheet(&song, false).iter().all(|p| !p.chords && !p.text.contains("Key")));
        // A song without chords prints the same either way, its key left out.
        let plain = Song { lyrics: "[C]\nMy chains\n\n[x] are [gone]\n[Verse]\nla".into(), arrangement: String::new(), ..song };
        assert_eq!(sheet(&plain, true), sheet(&plain, false));
    }

    #[test]
    fn chords_stand_over_their_syllables() {
        // A character is 6 pt wide: "ry" starts at 30 + 18.
        assert_eq!(
            rows("[G]Sing glo[D]ry to", 400.),
            [(at(&[("G", 0.), ("D", 48.)]), at(&[("Sing", 0.), ("glory", 30.), ("to", 66.)]))]
        );
        // Chords that would touch push the words apart (4 pt between them), mid-word too.
        assert_eq!(
            rows("[Gmaj7]a[C]ble [D]God", 400.),
            [(at(&[("Gmaj7", 0.), ("C", 34.), ("D", 58.)]), at(&[("a", 0.), ("ble", 34.), ("God", 58.)]))]
        );
        // A chord reaches over words without one of their own.
        assert_eq!(rows("[Ebmaj7]I am he", 400.)[0].1, at(&[("I", 0.), ("am", 12.), ("he", 30.)]));
        // At a line's end, and between words: it takes its own width.
        assert_eq!(rows("end[D][G]", 400.), [(at(&[("D", 18.), ("G", 28.)]), at(&[("end", 0.)]))]);
        assert_eq!(rows("a [G] b", 400.), [(at(&[("G", 12.)]), at(&[("a", 0.), ("b", 24.)]))]);
        // A chord-only line is a row of chords, and a line without chords has no empty row above it.
        assert_eq!(
            rows("[G] [C]\nno chords here", 400.),
            [(at(&[("G", 0.), ("C", 16.)]), vec![]), (vec![], at(&[("no chords here", 0.)]))]
        );
        assert_eq!(chord_rows(&Fake, "[G]a\nb", 400., 1000., 10.).iter().map(|b| b.h).collect::<Vec<_>>(), [40., 20.]);
    }

    #[test]
    fn chorded_lines_wrap_with_their_chords() {
        // 60 pt: "Amazing" is 42 wide, "grace" 30; the chord goes down with its word, mid-word or not.
        assert_eq!(
            rows("[G]Amazing gra[C]ce now", 60.),
            [(at(&[("G", 0.)]), at(&[("Amazing", 0.)])), (at(&[("C", 18.)]), at(&[("grace", 0.), ("now", 36.)]))]
        );
        // A chord past the last word that doesn't fit takes its word down with it.
        assert_eq!(rows("a longer[Gm]", 55.), [(vec![], at(&[("a", 0.)])), (at(&[("Gm", 36.)]), at(&[("longer", 0.)]))]);
        // A word wider than the row breaks between characters (never inside one: é as e and an accent), chords over theirs.
        let long = rows("[G]hallelujah[C]halle[D]lujahe\u{301}e\u{301}", 60.);
        assert_eq!(
            long,
            [
                (at(&[("G", 0.)]), at(&[("hallelujah", 0.)])),
                (at(&[("C", 0.), ("D", 30.)]), at(&[("hallelujah", 0.)])),
                (vec![], at(&[("e\u{301}e\u{301}", 0.)])),
            ]
        );
        // Chords wider than any row still end.
        assert_eq!(rows("[Ebmaj7/Bb][Ebmaj7/Bb]a", 10.).len(), 2);
    }

    #[test]
    fn a_chord_row_stays_with_its_words_across_columns() {
        // 50 chorded lines of 40 pt and the space above fill several columns; every row stays in one piece.
        let verse = vec!["[G]Amazing [C]grace"; 50].join("\n");
        let paras = [para("Verse", Style::Label, 1., true), Para { chords: true, ..para(verse, Style::Body, 0.15, false) }];
        let pages = layout(&paras, &SETUP, 2, "", &Fake);
        let bottom = 841.89 - 54. - footer_height(12.);
        let items = || pages.iter().flat_map(|p| &p.items);
        assert!(items().all(|p| p.y >= 54. && p.y + p.h <= bottom));
        assert_eq!(items().filter(|p| p.style == Style::Chord).count(), 100);
        for page in &pages {
            for chord in page.items.iter().filter(|p| p.style == Style::Chord) {
                assert!(page.items.iter().any(|w| w.style == Style::Body && (w.x, w.y) == (chord.x, chord.y + 20.)));
            }
        }
        // The first column starts with the label, the next ones with a chord at the very top.
        assert_eq!((pages[0].items[0].text.as_str(), pages[0].items[1].style), ("Verse", Style::Chord));
        assert!(pages[1].items[0].style == Style::Chord && pages[1].items[0].y == 54.);
        // A verse that fits a column alone, but not with its label, breaks rather than leave the label behind.
        let verse = vec!["[G]Amazing"; 16].join("\n");
        let paras = [para("Verse", Style::Label, 1., true), Para { chords: true, ..para(verse, Style::Body, 0.15, false) }];
        let pages = layout(&paras, &SETUP, 1, "", &Fake);
        assert!(pages.len() == 2 && pages[0].items.len() > 2);
    }

    #[test]
    fn paginates_and_numbers_pages() {
        // A4, 54 pt margins: (841.89 - 108 - footer) / 20 pt = 35 one-line paragraphs a page.
        let paras: Vec<Para> = (0..80).map(|i| para(format!("line {i}"), Style::Body, 0., false)).collect();
        let pages = layout(&paras, &SETUP, 1, "12 December 2026", &Fake);
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].items.len(), 35);
        assert_eq!(pages[0].footer, ("Printed 12 December 2026".into(), "Page 1 of 3".into()));
        assert_eq!(pages[2].footer.1, "Page 3 of 3");
        assert_eq!(pages[1].items[0].text, "line 35");
        // Nothing runs into the footer.
        let bottom = 841.89 - 54. - footer_height(12.);
        assert!(pages.iter().flat_map(|p| &p.items).all(|p| p.y + p.h <= bottom));
    }

    #[test]
    fn fills_the_left_column_then_the_right() {
        let paras: Vec<Para> = (0..50).map(|i| para(format!("line {i}"), Style::Body, 0., false)).collect();
        let pages = layout(&paras, &SETUP, 2, "", &Fake);
        assert_eq!(pages.len(), 1);
        let (left, right): (Vec<&Placed>, Vec<&Placed>) = pages[0].items.iter().partition(|p| p.x == 54.);
        assert_eq!((left.len(), right.len()), (35, 15));
        assert_eq!(right[0].text, "line 35");
        assert_eq!(right[0].y, 54.);
        assert!(right[0].x > 54. + left[0].w);
    }

    #[test]
    fn keeps_a_title_with_its_verse_and_breaks_long_paragraphs() {
        let mut paras: Vec<Para> = (0..34).map(|i| para(format!("line {i}"), Style::Body, 0., false)).collect();
        paras.push(para("Title", Style::Title, 0., true));
        paras.push(para("verse\nverse", Style::Body, 0., false));
        let pages = layout(&paras, &SETUP, 1, "", &Fake);
        // One line was left on page 1, but the title moved over with its two-line verse.
        assert_eq!(texts(&pages[0]).len(), 34);
        assert_eq!(texts(&pages[1]), ["Title", "verse\nverse"]);
        // A 50-line stanza can't fit any page: it breaks between its lines.
        let long = (0..50).map(|i| format!("l{i}")).collect::<Vec<_>>().join("\n");
        let pages = layout(&[para(long, Style::Body, 0., false)], &SETUP, 1, "", &Fake);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].items[0].text, "l35");
        // Nor can 50 lines of one long note: it breaks at spaces, and loses no word.
        let long = (0..800).map(|i| format!("{i:04}")).collect::<Vec<_>>().join(" ");
        let pages = layout(&[para(&long, Style::Note, 0., false)], &SETUP, 1, "", &Fake);
        assert!(pages.len() > 1);
        let bottom = 841.89 - 54. - footer_height(12.);
        assert!(pages.iter().flat_map(|p| &p.items).all(|p| p.y + p.h <= bottom));
        assert_eq!(pages.iter().flat_map(texts).collect::<Vec<_>>().join(" "), long);
    }

    #[test]
    fn the_song_index_lists_title_author_and_key() {
        let song = |title: &str, author: &str, key: &str| SongHead {
            id: 1,
            title: title.into(),
            author: author.into(),
            key: key.into(),
            tags: String::new(),
            in_lyrics: false,
        };
        let paras = song_index(&[song("Amazing Grace", "John Newton", "G"), song("Doxology", "", ""), song("Joy", "", "D")]);
        let got: Vec<&str> = paras.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(got, ["Song index", "Amazing Grace", "John Newton · Key G", "Doxology", "Joy", "Key D"]);
        // A title stays with its author; a bare title doesn't hold the next song.
        assert!(paras[1].keep && !paras[2].keep && !paras[3].keep);
    }

    #[test]
    fn a_page_break_and_gaps_at_the_top_of_a_column() {
        let paras = [
            para("one", Style::Body, 0., false),
            Para { page: true, ..para("two", Style::Title, 3., false) },
        ];
        let pages = layout(&paras, &SETUP, 1, "", &Fake);
        assert_eq!(pages.len(), 2);
        // The gap above "two" is dropped at the top of its page.
        assert_eq!(pages[1].items[0].y, 54.);
        // A break on the first paragraph doesn't leave an empty page.
        assert_eq!(layout(&paras[1..], &SETUP, 1, "", &Fake).len(), 1);
    }
}

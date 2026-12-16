//! What goes on which page, and where: the run sheet and lyric sheets as paragraphs, and their
//! pagination into columns and pages. Pure; `pdf` measures and draws.
use crate::db::{Item, Song, SongHead};
use crate::song;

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
        }
    }

    /// The settings to save.
    pub fn settings(&self) -> [(&'static str, String); 5] {
        [
            ("print_paper", PAPERS[self.paper].0.into()),
            ("print_margins", MARGINS[self.margin].0.into()),
            ("print_text", SIZES[self.size].0.into()),
            ("print_columns", self.columns.to_string()),
            ("print_new_page", if self.new_page { "on" } else { "off" }.into()),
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
    /// An operator note, in italics.
    Note,
    /// Copyright line and footer (grey).
    Small,
}

impl Style {
    pub const ALL: [Style; 8] =
        [Style::Title, Style::Subtitle, Style::Heading, Style::Section, Style::Label, Style::Body, Style::Note, Style::Small];

    /// Point size at body size `base`.
    pub fn size(self, base: f64) -> f64 {
        match self {
            Style::Title => base * 1.6,
            Style::Section => base * 1.3,
            Style::Heading => base * 1.1,
            Style::Subtitle | Style::Body | Style::Note => base,
            Style::Label => base * 0.8,
            // The footer's two halves share one line, at 24 pt too.
            Style::Small => (base * 0.8).min(14.),
        }
    }

    pub fn bold(self) -> bool {
        matches!(self, Style::Title | Style::Section | Style::Heading | Style::Label)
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
}

fn para(text: impl Into<String>, style: Style, gap: f64, keep: bool) -> Para {
    Para { text: text.into(), style, gap, keep, page: false }
}

/// A paragraph placed on a page: `y` is its top, from the page's top edge, in points. `shaped` is what
/// `layout`'s `measure` made of it, for drawing it without shaping it again.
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
/// if none) without chords (`parse_slides` strips them), and `copyright` (the output's copyright
/// line) under it.
pub(crate) fn lyric_sheets(songs: &[(Song, String)], new_page: bool) -> Vec<Para> {
    let mut out = vec![];
    for (ix, (song, copyright)) in songs.iter().enumerate() {
        let author = song.author.trim();
        out.push(Para { page: new_page && ix > 0, ..para(song.title.trim(), Style::Title, 2.2, true) });
        if !author.is_empty() {
            out.push(para(author, Style::Subtitle, 0.1, true));
        }
        let slides = song::parse_slides(&song.lyrics, &song.arrangement, 0);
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
                out.push(para(&slide.text, Style::Body, gap, false));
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

/// Lays `paras` out on pages of `setup` in `columns` columns. `measure(text, style, width)` is a
/// paragraph's height in points and the text shaped (kept in its `Placed`); `printed` goes in every page's footer.
pub(crate) fn layout<T>(
    paras: &[Para],
    setup: &Setup,
    columns: usize,
    printed: &str,
    measure: &dyn Fn(&str, Style, f64) -> (f64, T),
) -> Vec<Page<T>> {
    let (page_w, page_h) = setup.page();
    let (margin, base) = (MARGINS[setup.margin].2, setup.base());
    let columns = columns.max(1);
    let col_gap = base * 2.;
    let col_w = (page_w - 2. * margin - col_gap * (columns - 1) as f64) / columns as f64;
    let (top, bottom) = (margin, page_h - margin - footer_height(base));

    // A paragraph taller than a whole column is split, so it can break.
    let (mut blocks, mut shaped): (Vec<(Para, f64)>, Vec<T>) = (vec![], vec![]);
    for p in paras {
        let (h, whole) = measure(&p.text, p.style, col_w);
        if h <= bottom - top {
            blocks.push((p.clone(), h));
            shaped.push(whole);
            continue;
        }
        let lines = pieces(&p.text, &|line| measure(line, p.style, col_w).0 <= bottom - top);
        for (i, line) in lines.iter().enumerate() {
            let piece = Para {
                text: line.to_string(),
                gap: if i == 0 { p.gap } else { 0. },
                keep: if i + 1 == lines.len() { p.keep } else { false },
                page: p.page && i == 0,
                ..p.clone()
            };
            let (h, line) = measure(&piece.text, piece.style, col_w);
            blocks.push((piece, h));
            shaped.push(line);
        }
    }

    let mut pages: Vec<Vec<Placed<T>>> = vec![vec![]];
    let (mut col, mut y) = (0, top);
    for (ix, ((p, h), shaped)) in blocks.iter().zip(shaped).enumerate() {
        if p.page && !pages.last().is_some_and(|pg| pg.is_empty()) {
            pages.push(vec![]);
            (col, y) = (0, top);
        }
        let gap = |at: f64, p: &Para| if at == top { 0. } else { p.gap * base };
        // This paragraph and those it keeps with, up to the next page break.
        let mut chain = *h;
        let mut prev = p;
        for (next, nh) in blocks[ix + 1..].iter() {
            if !prev.keep || next.page {
                break;
            }
            chain += next.gap * base + nh;
            prev = next;
        }
        let fits = |need: f64| y + gap(y, p) + need <= bottom;
        if y > top && (!fits(*h) || (!fits(chain) && chain <= bottom - top)) {
            if col + 1 < columns {
                col += 1;
            } else {
                pages.push(vec![]);
                col = 0;
            }
            y = top;
        }
        let at = y + gap(y, p);
        let x = margin + col as f64 * (col_w + col_gap);
        let placed = Placed { text: p.text.clone(), style: p.style, x, y: at, w: col_w, h: *h, shaped };
        pages.last_mut().expect("starts with a page").push(placed);
        y = at + h;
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
mod tests {
    use super::*;

    const SETUP: Setup = Setup { paper: 0, margin: 1, size: 1, columns: 1, new_page: false };

    /// Every line (and every wrapped 80 characters) is 20 pt tall.
    fn measure(text: &str, _: Style, _: f64) -> (f64, ()) {
        (text.lines().map(|l| l.chars().count().div_ceil(80).max(1)).sum::<usize>() as f64 * 20., ())
    }

    fn texts(page: &Page) -> Vec<&str> {
        page.items.iter().map(|p| p.text.as_str()).collect()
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
            "print_new_page" => Some("on".into()),
            _ => Some("nonsense".into()),
        };
        let setup = Setup::load(all, true);
        assert_eq!(setup, Setup { paper: 0, margin: 2, size: 2, columns: 2, new_page: true });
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
        let paras = lyric_sheets(&[(song.clone(), copyright.into())], false);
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
        let plain = lyric_sheets(&[(Song { arrangement: String::new(), ..song.clone() }, String::new())], true);
        assert_eq!(plain.iter().filter(|p| p.text == "My chains").count(), 1);
        assert_eq!(plain.last().map(|p| p.text.as_str()), Some("Twas grace"));
        // Each song on a new page: the second title starts one.
        let two = lyric_sheets(&[(song.clone(), String::new()), (song, String::new())], true);
        assert_eq!(two.iter().filter(|p| p.page).count(), 1);
    }

    #[test]
    fn paginates_and_numbers_pages() {
        // A4, 54 pt margins: (841.89 - 108 - footer) / 20 pt = 35 one-line paragraphs a page.
        let paras: Vec<Para> = (0..80).map(|i| para(format!("line {i}"), Style::Body, 0., false)).collect();
        let pages = layout(&paras, &SETUP, 1, "12 December 2026", &measure);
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
        let pages = layout(&paras, &SETUP, 2, "", &measure);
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
        let pages = layout(&paras, &SETUP, 1, "", &measure);
        // One line was left on page 1, but the title moved over with its two-line verse.
        assert_eq!(texts(&pages[0]).len(), 34);
        assert_eq!(texts(&pages[1]), ["Title", "verse\nverse"]);
        // A 50-line stanza can't fit any page: it breaks between its lines.
        let long = (0..50).map(|i| format!("l{i}")).collect::<Vec<_>>().join("\n");
        let pages = layout(&[para(long, Style::Body, 0., false)], &SETUP, 1, "", &measure);
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[1].items[0].text, "l35");
        // Nor can 50 lines of one long note: it breaks at spaces, and loses no word.
        let long = (0..800).map(|i| format!("{i:04}")).collect::<Vec<_>>().join(" ");
        let pages = layout(&[para(&long, Style::Note, 0., false)], &SETUP, 1, "", &measure);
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
        let pages = layout(&paras, &SETUP, 1, "", &measure);
        assert_eq!(pages.len(), 2);
        // The gap above "two" is dropped at the top of its page.
        assert_eq!(pages[1].items[0].y, 54.);
        // A break on the first paragraph doesn't leave an empty page.
        assert_eq!(layout(&paras[1..], &SETUP, 1, "", &measure).len(), 1);
    }
}

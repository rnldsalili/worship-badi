//! What goes on which page, and where: the run sheet and lyric sheets as paragraphs, and their
//! pagination into columns and pages. Pure; `pdf` measures and draws.
use crate::db::{Item, Song};
use crate::song;

/// Paper sizes: setting value, label, width and height in points.
pub(crate) const PAPERS: [(&str, &str, f64, f64); 2] = [("a4", "A4", 595.28, 841.89), ("letter", "US Letter", 612., 792.)];
/// Margins on every side: setting value, label, points.
pub(crate) const MARGINS: [(&str, &str, f64); 3] = [("narrow", "Narrow", 36.), ("normal", "Normal", 54.), ("wide", "Wide", 72.)];
/// Body text sizes: setting value, label, points.
pub(crate) const SIZES: [(&str, &str, f64); 3] = [("small", "Small", 10.), ("normal", "Normal", 12.), ("large", "Large", 14.)];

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
        base * match self {
            Style::Title => 1.6,
            Style::Section => 1.3,
            Style::Heading => 1.1,
            Style::Subtitle | Style::Body | Style::Note => 1.,
            Style::Label | Style::Small => 0.8,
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

/// A paragraph placed on a page: `y` is its top, from the page's top edge, in points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Placed {
    pub text: String,
    pub style: Style,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page {
    pub items: Vec<Placed>,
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
            let key = (!s.key.trim().is_empty()).then(|| format!("Key {}", s.key.trim()));
            let tempo = (s.tempo > 0).then(|| format!("{} BPM", s.tempo));
            let order = (!s.arrangement.trim().is_empty()).then(|| format!("Order: {}", s.arrangement.trim()));
            let author = Some(s.author.trim().to_string()).filter(|a| !a.is_empty());
            [Some("Song".into()), author, key, tempo, order].into_iter().flatten().collect::<Vec<_>>().join(" · ")
        }
        (Item::Passage { .. }, _) => format!("Bible passage · {listed}"),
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
/// if none) without chords, and `copyright` (the output's copyright line) under it.
pub(crate) fn lyric_sheets(songs: &[(Song, String)], new_page: bool) -> Vec<Para> {
    let mut out = vec![];
    for (ix, (song, copyright)) in songs.iter().enumerate() {
        let author = song.author.trim();
        out.push(Para { page: new_page && ix > 0, ..para(song.title.trim(), Style::Title, 2.2, true) });
        if !author.is_empty() {
            out.push(para(author, Style::Subtitle, 0.1, true));
        }
        let slides = song::parse_slides(&strip_chords(&song.lyrics), &song.arrangement, 0);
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

/// Lyrics without inline chords: `[G]Amazing [C]grace` -> `Amazing grace`. A bracket token alone
/// on a line is a section marker and stays; a line of nothing but chords goes.
// shortcut: use the chords module's stripping once it is merged.
pub(crate) fn strip_chords(lyrics: &str) -> String {
    let is_chord = |t: &str| {
        let mut chars = t.chars();
        matches!(chars.next(), Some('A'..='G')) && chars.all(|c| c.is_ascii_alphanumeric() || "#/+-()".contains(c))
    };
    let mut out: Vec<String> = vec![];
    for line in lyrics.lines() {
        let t = line.trim();
        if t.starts_with('[') && t.find(']') == Some(t.len() - 1) {
            out.push(line.to_string());
            continue;
        }
        let (mut kept, mut rest, mut chords) = (String::new(), line, false);
        while let Some(open) = rest.find('[') {
            let Some(len) = rest[open..].find(']') else { break };
            let (before, token, after) = (&rest[..open], &rest[open + 1..open + len], &rest[open + len + 1..]);
            kept.push_str(before);
            if is_chord(token) {
                chords = true;
            } else {
                kept.push_str(&rest[open..=open + len]);
            }
            rest = after;
        }
        kept.push_str(rest);
        if !chords {
            out.push(kept);
        } else if !kept.trim().is_empty() {
            // Chords between words leave doubled spaces.
            out.push(kept.split_whitespace().collect::<Vec<_>>().join(" "));
        }
    }
    out.join("\n")
}

/// Lays `paras` out on pages of `setup` in `columns` columns. `measure(text, style, width)` is a
/// paragraph's height in points; `printed` goes in every page's footer.
pub(crate) fn layout(
    paras: &[Para],
    setup: &Setup,
    columns: usize,
    printed: &str,
    measure: &dyn Fn(&str, Style, f64) -> f64,
) -> Vec<Page> {
    let (page_w, page_h) = setup.page();
    let (margin, base) = (MARGINS[setup.margin].2, setup.base());
    let columns = columns.max(1);
    let col_gap = base * 2.;
    let col_w = (page_w - 2. * margin - col_gap * (columns - 1) as f64) / columns as f64;
    let (top, bottom) = (margin, page_h - margin - footer_height(base));

    // A paragraph taller than a whole column is split into its lines, so it can break.
    let mut blocks: Vec<(Para, f64)> = vec![];
    for p in paras {
        let h = measure(&p.text, p.style, col_w);
        if h <= bottom - top || !p.text.contains('\n') {
            blocks.push((p.clone(), h));
            continue;
        }
        let lines: Vec<&str> = p.text.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            let piece = Para {
                text: line.to_string(),
                gap: if i == 0 { p.gap } else { 0. },
                keep: if i + 1 == lines.len() { p.keep } else { false },
                page: p.page && i == 0,
                ..p.clone()
            };
            blocks.push((piece.clone(), measure(&piece.text, piece.style, col_w)));
        }
    }

    let mut pages: Vec<Vec<Placed>> = vec![vec![]];
    let (mut col, mut y) = (0, top);
    for (ix, (p, h)) in blocks.iter().enumerate() {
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
        let placed = Placed { text: p.text.clone(), style: p.style, x, y: at, w: col_w, h: *h };
        pages.last_mut().expect("starts with a page").push(placed);
        y = at + h;
    }
    let total = pages.len();
    pages
        .into_iter()
        .enumerate()
        .map(|(ix, items)| Page { items, footer: (format!("Printed {printed}"), format!("Page {} of {total}", ix + 1)) })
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
    fn measure(text: &str, _: Style, _: f64) -> f64 {
        text.lines().map(|l| l.chars().count().div_ceil(80).max(1)).sum::<usize>() as f64 * 20.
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
        let saved = setup.settings();
        assert_eq!(Setup::load(|k| saved.iter().find(|s| s.0 == k).map(|s| s.1.clone()), false), setup);
    }

    #[test]
    fn strips_inline_chords_but_keeps_markers() {
        let lyrics = "[Verse 1]\n[G]Amazing [C/E]grace how [F#m7]sweet\n[G] [D]\nA[Bbmaj7]mazing [x2]\n[Chorus]\nPlain";
        assert_eq!(strip_chords(lyrics), "[Verse 1]\nAmazing grace how sweet\nAmazing [x2]\n[Chorus]\nPlain");
        // Only chords before the end: not a marker.
        assert_eq!(strip_chords("[G]Amazing grace[C]"), "Amazing grace");
        assert_eq!(strip_chords("[G]"), "[G]");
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
        let song_item = Item::Song { song_id: 1, title: "Amazing Grace".into() };
        assert_eq!(item_detail(&song_item, Some(&song), "x"), "Song · John Newton · Key G · 72 BPM · Order: V1 C V2");
        assert_eq!(item_detail(&song_item, Some(&Song::default()), "x"), "Song");
        assert_eq!(item_detail(&song_item, None, "Song deleted"), "Song deleted");
        let passage =
            Item::Passage { bible_id: 1, book: 43, chapter: 3, verse_start: None, verse_end: None, label: "John 3".into() };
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

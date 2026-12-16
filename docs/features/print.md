# Print and PDF hand-outs

The run sheet, lyric sheets, one song's lyrics, the song index and the one-page guide as a PDF, opened in Preview on macOS (the default PDF viewer elsewhere), which prints it, or saved. Keys and dialogs: [ui.md](../agents/ui.md); settings keys: [data.md](../agents/data.md).

## Source

| Concern | Source |
|---|---|
| ⌘P action, Print dialog, reading the Db, background write, Preview / save panel | [operator/print/mod.rs](../../src/operator/print/mod.rs) |
| Page setup, documents as paragraphs, item details, pagination (pure) | [operator/print/layout.rs](../../src/operator/print/layout.rs) |
| Measuring and drawing, the PDF file, the footer: Core Text and a CGPDFContext on macOS | [operator/print/pdf.rs](../../src/operator/print/pdf.rs) |
| The same on every other system: cosmic-text shapes, krilla writes ([platform](../agents/platform.md)) | [operator/print/pdf_portable.rs](../../src/operator/print/pdf_portable.rs) |
| Entry points | `Print` bound in `print::bind_keys`; *Print…* in the services menu ([service.rs](../../src/operator/service.rs)); a row in [palette.rs](../../src/operator/palette.rs) |

## Flow

- `open_print` enables each choice (`WHAT`) only when it has something to print (an open service; a service song still available; the song in the editor, else the loaded song; a song in the library; the guide always) and preselects the edited song, else the run sheet, the loaded song, the index, the guide. A muted note under the choices says why one is greyed out. Where `platform::PRINT` is false (no system today) it warns that printing isn't available on this system, before anything else.
- `print` saves the page setup in one commit, then `print_document` reads the Db **on the main thread** (a service's songs in one `Db::songs` query) and builds `Para`s. Layout and drawing run in `background_spawn`: Core Text and a CGPDFContext per document are safe off the main thread, and so is the portable writer (it locks the shared font list for the document). Errors go through `report`.
- *Open in Preview* (*Open in PDF viewer* where `platform::MAC_CONVENTIONS` is false) writes `<temp dir>/worship-badi-print/<title>.pdf` (overwritten each time) and opens it with `platform::open_print_preview` (macOS: `/usr/bin/open -a Preview`, in the background task); a system without its own viewer call gets `cx.open_with_system`; *Save PDF…* uses the save panel (Documents, `<title>.pdf`) and notifies where it saved. The QA channel's `print/<what>/<path>` (`qa_print`) writes to a path, with the saved page setup.
- "This song" prints the editor's current values (`SongEditor::value`), unsaved changes included.

## Documents

- **Run sheet:** service name, its date (`date_label`), each item numbered by `item_numbers` (headers are unnumbered section dividers), its detail (`item_detail`: a song's author, key, tempo and order, the item's own arrangement via `Item::present`; "Bible passage · translation"; else the service list's detail, e.g. countdown length or *until* time) and the note in italics. With run-down timing ([services](services.md#run-down-timing)) the subtitle adds the planned run and each item's detail starts with its planned start and length ("10:05 · 5 min"). One column always.
- **Lyric sheets:** each song's title, author, sections in arrangement order via `song::parse_slides(…, 0)` (lyrics order if none; a repeated section prints again), section names as small labels, and `copyright_line` (the output's footer wording, with the `ccli_licence` setting) under the last verse. Service lyric sheets print each song once, in service order, in its first item's arrangement; the loaded song prints in its service item's.
- **Song index:** every song of the library in the Songs tab's order (`search_song_heads`), its author and key when it has them (`layout::song_index`).
- **One-page guide** (`guide`): for a volunteer. The keys named by `GUIDE_KEYS`, worded by their `SHORTCUTS` rows (a test fails when one is gone), then what to do when the screen is wrong. Two columns, at the largest text size that stays on one page: a scratch file is written from 24 pt down until it does, then the real one. Its help names other features' behaviour (Black, Clear, Lock, replug, *Resume*): change it with them.
- **Chords:** lyric sheets print `parse_slides` text, which has no chords or chord-only lines, the same as the audience sees ([songs](songs.md#chords)), unless *Chords above the words* is on ([below](#chords-above-the-words)). Translations are not printed ([bilingual](bilingual.md)).
- Every page's footer: "Printed <long date>" left, "Page n of m" right.

## Chords above the words

`Setup::chords`, for both lyric sheet choices, off by default. A song without chords makes exactly the paragraphs it makes with it off.

- `lyric_sheets` then takes `song::played_slides` (a section of chord-only lines, an intro, is in it), adds "Key G" to the author's line, and marks each verse that has chords (`Para.chords`; its text keeps the `[G]` tokens). Chords are the song's own: the stage's band transpose never reaches paper.
- `chord_rows` sets such a verse line by line from `chords::Line` (the stage's split): `set_rows` wraps whole words, `set_word` places one. A line without chords in it sets as in any verse.
- A chord's x is `Typeset::offset` in the word (or the part of it after a push) **as drawn**, never a prefix measured alone: kerning and ligatures move letters.
- A chord that would touch the one before it moves right with its syllable, splitting the word there as the stage does. A chord may reach over following words that have none. One with no text of its own (at a line's end, between words) takes its own width.
- A word wider than the column (Chinese, at 24 pt) breaks between grapheme clusters.
- Words are drawn one by one, so `set_runs` aligns their baselines: a Hangul word's fallback font has another ascent than a Latin one's.
- Each row (chords and their words) is one `Block` and never splits. The rows of a verse stay together while they fit a column with what is kept above them; else they break, so a label is never left alone.
- Bold at 0.9 of the text size tells chords from words without colour.
- Words run left to right (marked `shortcut:`), so a right-to-left lyric with chords prints its words in the wrong order.

## Layout contracts

- `layout` is pure: it takes a `Typeset` (measure, offset in a line, baseline), so tests use a fake and `pdf` uses Core Text's `suggest_frame_size`; the same attributed string draws in a frame of that height (+1 pt slack), so measure and draw agree. The portable writer measures and draws through one `shape` call (a cosmic-text `Buffer` wrapped at the column width), so the lines drawn are the lines measured.
- A paragraph's gap is dropped at the top of a column; `keep` holds it in one column with the next (title + author + first verse, a verse + the copyright line) when the chain fits a column; `page` starts a page unless the page is still empty.
- A paragraph taller than a column is split into its lines, so a stanza without blank lines still breaks. A single wrapped line taller than a column is split at its spaces (`pieces`).
- Columns fill left then right; the footer's height is kept free above the bottom margin (`footer_height`).
- Text is the system UI font at `Style::size`; Core Text's font fallback covers scripts it lacks (Korean, etc.). Bold and italic come from symbolic traits.
- **Portable writer:** the family is `platform::UI_FONT_FAMILY` (Segoe UI on Windows, Noto Sans on Linux), bold 700, italic face; cosmic-text's per-OS fallback lists find another installed font for a script it lacks (Hangul: Malgun Gothic on Windows), then any installed font; a character no font has draws the first font's missing-glyph box and never fails the print. Line height is the UI font's own (ascent + descent + line gap; 1.2 em if the family is missing), so Segoe UI sets lines looser than SF. krilla embeds each font used as a subset (a variable font at the weight shaped), text selectable. `FONTS` reads only the UI family's files (`platform::print_font_files`; every installed font when that finds none) once per run; a print with a glyph they lack (`missing`) reads every installed font once and is laid out again. Not yet run on Windows or Linux.

## Page setup

Text sizes (`SIZES`): Small, Normal, Large, 18 pt, 24 pt (body text; titles scale with it). Small print (the footer, the copyright line) stops growing at 14 pt. `Setup` (paper, margins, text size, columns, each song on a new page, chords) loads from the `print_*` settings ([data.md](../agents/data.md#current-contracts)) and saves when printing. Paper defaults to US Letter when the locale isn't metric (`NSLocale.usesMetricSystem`), else A4. The dialog hides what doesn't apply: columns for the run sheet and the guide, a new page per song for all but the service's lyric sheets, the chords for all but the two lyric choices, the text size for the guide.

## Tests

`layout.rs` tests cover the page setup (locale default, saved values round trip), run sheet numbering, headers and notes, item details, lyric order and the copyright line, pagination and footers, two columns, keep-together and long-paragraph breaks, page breaks and top-of-column gaps, the song index, a line taller than a column at 24 pt; and chords: paragraphs, placement, pushes, wraps, long words, rows across columns. `sets_chords_over_their_words` checks placement with each writer's real fonts. The e2e scenario `print` writes all five documents at 24 pt, checks the guide is one page, and that chords make a song's sheet longer (Core Text's page count; elsewhere only that a PDF comes out). `pdf.rs` tests write a two-song PDF (Tagalog, accents, Korean) to a temp dir, check `%PDF` and read the page count back with `CGPDFDocument`, and check measuring.

`pdf_portable.rs` tests (run on macOS and on the Windows CI job) write lyric and run sheets on A4 and Letter (page count, every MediaBox, an unassigned character), read them back through `platform::pdf_pages`/`render_pdf` where `PDF_SLIDES` is on and find ink on every page; check that accented Latin and Korean shape to real glyphs, Korean from a fallback font, and that three fonts are embedded; and that drawn lines stay inside what `measure` reserved. They need the UI family and a Hangul font installed.

Looked at by hand: the dialog in en and es, the guide in en, es and ko, chord sheets from both writers at 10, 12 and 24 pt in one and two columns. Not covered by tests: the dialog, Preview, the system PDF viewer and the save panel; a printed page from Windows.

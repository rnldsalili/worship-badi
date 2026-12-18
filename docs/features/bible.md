# Bible

Bible import (Zefania, OSIS, Beblia, OpenSong XML, eBible.org's USFX zip), translations, reference lookup, verse search and verse slides. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Bible file parsing, book ids, references, book names, text splitting | [bible.rs](../../src/bible.rs) |
| Bible panel, lookup, picker, slides, extending a passage | [operator/scripture.rs](../../src/operator/scripture.rs) |
| Storage and queries | `import_bible`, `bibles`, `books`, `chapter_count`, `chapter_counts` (every book's, one query), `verses`, `search_verses` in [db.rs](../../src/db.rs) |

## Import

- One entry point, `read_bible(path)` → `parse_bible(bytes, fallback_name)`; the *Import Bible…* menu item calls it (`import_bible_file`: parse and `import_bible` on a background thread with its own `Db::open`; `import_bible` replaces a Bible of the same name under the same id, since service passages name it by that, and clears the old copy's FTS rows), and any other import path (drag and drop) must too. No file filter: the format is detected from content.
- Formats, told apart by the root element (`XMLBIBLE`, `osis`, `bible`) and element names in one event loop: Zefania (`BIBLEBOOK`/`CHAPTER`/`VERS`), Beblia / Holy-Bible-XML-Format (`book number`/`chapter number`/`verse number`), OpenSong (`b n`/`c n`/`v n`) and OSIS. Another root, or no verses, fails with an error naming the formats; so does a file with over `MAX_BOOKS` books.
- **A verse given twice** (a New Testament numbered from book 1 again) fails the import with the verse's name, in every format: `import_bible`'s insert never replaces or joins.
- **USFX** (root `usfx`, what eBible.org's `<id>_usfx.zip` holds) has an arm of its own in the loop, since its `b` is a blank line and its ends are milestones: `v`…`ve`, where a new `v`, `c` or `book` also ends an open verse (some files leave `ve` out). `USFX_SKIPPED` elements (notes, references, headings) are skipped with all they hold, verse numbers too. A paragraph in a `USFX_HEADINGS` style is skipped only up to a `v`, `c` or `book` in it: some files put an acrostic's letter and its verse in one (`BETH. <v id="2"/>…`). A paragraph in a `USFX_LAST_LINES` style after a verse's `ve` goes on with that verse (eBible.org's own plain-text edition loses those lines); other text outside a verse is dropped. A psalm's title counts only where the file puts it inside verse 1. The book's name is its `h`; a book with no verses (preface, glossary) is not added. `¶` marks go.
- **The zip** is never unpacked: `read_bible` reads `*_usfx.xml` and the `<id>metadata.xml` beside it from memory, after `backup::checked` (names, links, declared size, entries) and capped at `MAX_BIBLE` as read. The folder Safari leaves in place of a download, or the XML in it, reads the same way. `is_usfx_name` leaves out macOS's `._` files and `__MACOSX/`. `is_usfx` tells a dropped zip or folder from others.
- **Details** from the metadata (`add_details`, the first `MAX_DETAILS` of it): the name (the English one, since many local ones only say "Holy Bible"; the local one when the English is over 40 characters) and the licence line, `ParsedBible::copyright` → `bibles.copyright`: the copyright statement's first line and the Creative Commons licence linked. It shows in the import's notification and under the translations in the menu.
- **Joined verses:** `Verse::last` is the last number a verse's text holds ("17-18" is stored at 17 with `last` 18; `verses.last`, 0 for verses stored before it existed, is read as `max(verse, last)`). Ask whether a verse is in a range with both ends: `Reference::missing` and `contains`, `merged_range`, packages, the phone's search and the listener do. A USFX verse in parts ("6a", "6b") is joined by the parser when they follow each other.
- OSIS: book, chapter and verse come from the verse's `osisID` (or `sID`), so container verses and milestones (`sID` … `eID`, text across other elements) both work. Notes (footnotes, cross-references) and titles inside books are dropped; `<w>` words are kept. A `<title short>` at the top of a book names it.
- Book numbers: 1–66 as `STANDARD_BOOKS`; deuterocanon 67–81 (`DEUTEROCANON`, Zefania's numbering); unknown OSIS and USFX ids from 100. OpenSong and name-only books map English names and `ALIASES`, else take the previous book + 1, so a non-English OpenSong file is numbered right only when it lists its books in canonical order from Genesis.
- Book names: the file's (Zefania `bname`, OpenSong `n`, OSIS `title short`, USFX `h`), else the app's English name (`default_name`).
- Translation name: Zefania `biblename` or first title, OSIS work title, Beblia `translation`, USFX its metadata file, else the file name.
- Encodings: UTF-8 with or without BOM, UTF-16 with a BOM, Latin-1 and any encoding named in the XML declaration (`decode`, shared with song import).
- Bible names are unique in the library. Removing a translation cascade-deletes its books and verses.
- **Rename…** (translation menu, `rename_bible` in both files): the app never shortens a file's name itself, as two editions cut to one name would replace each other. Passages name a Bible by id, so they keep it; the old name stays noted in `removed_bibles` ([data](../agents/data.md#current-contracts)). What goes by name sees another Bible: the file imported again while the renamed one is here adds a second, and so do the samples for the included one; packages match by the new name. The caption on screen changes at once, but that of a passage behind another loaded item only with the next slide, as its look does.
- **The included Bible:** with none in the library, the tab offers *Add the included Bible* (`samples::bible`, the King James Version) above *Import Bible…*, with its rights line ([packages](packages.md#starter-pack)).
- The selected translation is remembered in the `bible` setting.

## References

- `parse_reference(input, books)`: `John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-` (to chapter end), `john 3.16`, `john 3 16`, en dash ranges. A backward range (`3:18-16`, or `3:16-4` on the way to `3:16-4:2`) is its first verse.
- **Lists and ranges over chapters:** `3:16,18`, `3:16-18, 20-22`, `3:36-4:2`, `3:16; 4:2`. `,` and `;` both start a part; a bare number is a verse of the chapter before it. After a chapter alone a comma marks the verse (`3,16` is 3:16). `3:16a` is verse 16 (a, b, c; only after a verse number, so `1c` is a book's start): the file doesn't say where a verse divides. Not references: parts out of Bible order or over one another, more than `MAX_PARTS` (20) or over more than 10 chapters (`Reference::is_sound`, asked again of every list from a phone or a file).
- `Reference` is its first part (`chapter`, `verse_start`, `verse_end`) and `more`, the rest; read all of them through `parts()`. A range over chapters is one part per chapter, each but the last to its chapter's end (`u32::MAX`), which `reference_label` names as the range it was.
- **Every part must be there** (`Reference::missing`), else nothing loads and the notice names the verse ("John 3 has no verse 40"). Alone, a range may run past the chapter's end or start at a verse the translation leaves out.
- Book matching, in order: exact name (the Bible's own or the standard English name, only for books it contains), then the `ALIASES` table, then the lowest-numbered book whose name starts with the input. `suggest_book` uses the same rules for the hint.
- **The hint** under the search box names what Enter loads with the first verse's opening words, or what the translation lacks (`opening_words`, through `not_there` as loading is). It reads the passage once per change of the text or translation, never per draw. The palette's row for a typed reference says the same.
- Input that is not a reference searches the text instead.

## Search

`search_verses` uses FTS5 (`verses_fts`, see [data](../agents/data.md#full-text-search)): every word is a prefix and all must match, case and accents ignored; verses with the exact phrase (an FTS phrase match) first, then Bible order. The panel asks for 200 hits. No hits shows a warning notification. `import_bible` and `delete_bible` keep the index in step, so a new importer only has to call `import_bible`. A verse whose book, chapter or verse number is 1024 or more (no real Bible's) is imported and shown but never found by search: its reference doesn't fit the index's rowid.

Right-click a search result (that verse) or a chapter cell in the picker (the whole chapter) for *Add to service*: a passage in the Bible tab's translation, added without loading it (`passage`, `add_menu`; [services](services.md#adding-items)).

A reference typed, a verse result and a chapter cell all load through `cue_passage`, which asks before it drops unsaved edits (`unless_unsaved`); never call `load_chapter` from a new one.

The phone remote's Bible tab runs the same parser, search and loading (`cue_passage`, `extend_passage`, `passage`, the translation menu's `reload_bibles`), its searches on a read-only connection of its own: [remote](remote-tabs.md#bible-and-songs-tabs).

## Slides

- Loading a reference loads the **whole chapter** as slides and cues the first referenced verse. A list loads its chapters without the verses between its parts (`Db::passage_verses`), so Next goes from one part to the next and `Chapter.merged` stays one range.
- A typed range is "merged": the verses of each part share slides (a part always starts a new one, a part of one verse looks as that verse alone), filled greedily up to `MAX_SLIDE_CHARS` (320), always at least one verse each. Verse numbers are superscripts.
- Other verses get one slide each; a long verse splits with `split_text` at sentence or clause boundaries into near-equal parts (labels like `16 (1/2)`).
- Caption: `Book chapter:verse(s) (Translation)`, drawn per the theme's caption settings, each slide's from its own chapter. With several chapters the rows read `4:1`.
- `+` grows the passage the live slide belongs to by one verse and shows it, `-` by the verse before: of a list always the last part, or the first, whichever is live; never past its chapter. From a verse beside the passage it starts a passage of its own there (`extend_passage`, which then reads the verses a list left out).
- `read_passage` reads a passage for both loading it and NEXT (`first_slide`); `Chapter::merge` keeps `Chapter.reference` naming what `merged` shows, which the header, *Add to service* and the phone's bar read.
- A loaded chapter keeps its book name from its own translation (`Chapter.book_name`), so a service passage in another translation loads without changing the Bible tab's translation.
- Passages use the `bible_theme` theme; see [themes](themes.md).
- The clock button beside the search box lists the passages that were on screen earlier (`recent_passages`, [places](live-controls.md#places)), each in its own translations. It is in that row because two long translation names overflow the one above.
- A second translation (the tab's picker, `second_bible`; a service passage's own `second_bible_id`) puts each verse's text in it under the verse, paired by chapter and verse number (a joined verse has every verse it holds, and each verse of one the second translation joins has it), and names both in the caption: [bilingual](bilingual.md#passages).

## Passages in parts and older versions

`Item::Passage.more` holds the parts after the first; `Item::reference` reads them all. It is left out when empty, so every other passage keeps its JSON byte for byte, in the library and in packages, and the package `FORMAT` stays 1. 0.1.0 to 0.2.1 don't know the field: they show the item under its whole label but load **only its first part** (for `3:36-4:2`, 3:36 to the chapter's end), and drop the rest for good when they next save that service. They ignore fields an item has beyond theirs, so a package with such a passage also says `newer_items` at its top, which makes them warn that a newer version made it; a library opened by 0.1.0 to 0.1.2 says nothing (0.2.0 refuses it, [schema 3](../agents/data.md#current-contracts)). Without the translation, a package's passage becomes a custom slide with every part's verses, in those versions too.

## Tests

`bible.rs` tests cover each format (inline synthetic fixtures, no bundled Bibles), OSIS milestones, the USFX zip and folder, files cut short, verses in headings and after their end mark, a verse given twice, files made to be slow, book-id mapping, rejection, UTF-16 and other encodings, references, abbreviations, suggestions and text splitting; `operator/scripture.rs` tests cover slide building; `db.rs` tests cover import and verse search. The e2e scenario `bible_zip` imports a USFX zip, `rename_bible` renames one on screen. Tried on 2026-12-16 on 63 whole Bibles from eBible.org, each verse compared with the publisher's plain-text edition (`<id>_vpl.zip`): none is missing. The texts differ where that edition puts psalm titles, headings, speakers' names and acrostic letters in the verse, and where it loses a verse's last lines. Known gap: the Greek Esther of `guz`, whose lines after the end mark are in `qd`, the style of psalms' musical notes.

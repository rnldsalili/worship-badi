# Bible

Bible import (Zefania, OSIS, Beblia, OpenSong XML), translations, reference lookup, verse search and verse slides. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Bible file parsing, book ids, references, book names, text splitting | [bible.rs](../../src/bible.rs) |
| Bible panel, lookup, picker, slides, extending a passage | [operator/scripture.rs](../../src/operator/scripture.rs) |
| Storage and queries | `import_bible`, `bibles`, `books`, `chapter_count`, `chapter_counts` (every book's, one query), `verses`, `search_verses` in [db.rs](../../src/db.rs) |

## Import

- One entry point, `read_bible(path)` → `parse_bible(bytes, fallback_name)`; the *Import Bible…* menu item calls it (`import_bible_file`: parse and `import_bible` on a background thread with its own `Db::open`; `import_bible` clears an old copy's FTS rows only when one has the name), and any other import path (drag and drop) must too. No file filter: the format is detected from content.
- Formats, told apart by the root element (`XMLBIBLE`, `osis`, `bible`) and element names in one event loop: Zefania (`BIBLEBOOK`/`CHAPTER`/`VERS`), Beblia / Holy-Bible-XML-Format (`book number`/`chapter number`/`verse number`), OpenSong (`b n`/`c n`/`v n`) and OSIS. Another root, or no verses, fails with an error naming the four formats.
- OSIS: book, chapter and verse come from the verse's `osisID` (or `sID`), so container verses and milestones (`sID` … `eID`, text across other elements) both work. Notes (footnotes, cross-references) and titles inside books are dropped; `<w>` words are kept. A `<title short>` at the top of a book names it.
- Book numbers: 1–66 as `STANDARD_BOOKS`; deuterocanon 67–81 (`DEUTEROCANON`, Zefania's numbering); unknown OSIS ids from 100. OpenSong and name-only books map English names and `ALIASES`, else take the previous book + 1, so a non-English OpenSong file is numbered right only when it lists its books in canonical order from Genesis.
- Book names: the file's (Zefania `bname`, OpenSong `n`, OSIS `title short`), else the app's English name (`default_name`).
- Translation name: Zefania `biblename` or first title, OSIS work title, Beblia `translation`, else the file name.
- Encodings: UTF-8 with or without BOM, UTF-16 with a BOM, Latin-1 and any encoding named in the XML declaration (`decode`, shared with song import).
- Bible names are unique in the library. Removing a translation cascade-deletes its books and verses.
- **Rename…** (translation menu, `rename_bible` in both files): the app never shortens a file's name itself, as two editions cut to one name would replace each other. Passages name a Bible by id, so they keep it. What goes by name sees another Bible: the file imported again while the renamed one is here adds a second, and packages match by the new name. The caption on screen changes at once, but that of a passage behind another loaded item only with the next slide, as its look does.
- The selected translation is remembered in the `bible` setting.

## References

- `parse_reference(input, books)`: `John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-` (to chapter end), `john 3.16`, `john 3 16`, en dash ranges. Everything after a comma is ignored.
- Book matching, in order: exact name (the Bible's own or the standard English name, only for books it contains), then the `ALIASES` table, then the lowest-numbered book whose name starts with the input. `suggest_book` uses the same rules for the hint.
- Input that is not a reference searches the text instead.

## Search

`search_verses` uses FTS5 (`verses_fts`, see [data](../agents/data.md#full-text-search)): every word is a prefix and all must match, case and accents ignored; verses with the exact phrase (an FTS phrase match) first, then Bible order. The panel asks for 200 hits. No hits shows a warning notification. `import_bible` and `delete_bible` keep the index in step, so a new importer only has to call `import_bible`. A verse whose book, chapter or verse number is 1024 or more (no real Bible's) is imported and shown but never found by search: its reference doesn't fit the index's rowid.

Right-click a search result (that verse) or a chapter cell in the picker (the whole chapter) for *Add to service*: a passage in the Bible tab's translation, added without loading it (`passage`, `add_menu`; [services](services.md#adding-items)).

The phone remote's Bible tab runs the same parser, search and loading (`cue_passage`, `extend_passage`, `passage`, the translation menu's `reload_bibles`), its searches on a read-only connection of its own: [remote](remote-tabs.md#bible-and-songs-tabs).

## Slides

- Loading a reference loads the **whole chapter** as slides and cues the first referenced verse.
- A typed range is "merged": its verses share slides, filled greedily up to `MAX_SLIDE_CHARS` (320), always at least one verse each. Verse numbers are superscripts.
- Other verses get one slide each; a long verse splits with `split_text` at sentence or clause boundaries into near-equal parts (labels like `16 (1/2)`).
- Caption: `Book chapter:verse(s) (Translation)`, drawn per the theme's caption settings.
- `+` grows the passage the live slide belongs to by one verse and shows it.
- A loaded chapter keeps its book name from its own translation (`Chapter.book_name`), so a service passage in another translation loads without changing the Bible tab's translation.
- Passages use the `bible_theme` theme; see [themes](themes.md).
- A second translation (the tab's picker, `second_bible`; a service passage's own `second_bible_id`) puts each verse's text in it under the verse, paired by verse number, and names both in the caption: [bilingual](bilingual.md#passages).

## Tests

`bible.rs` tests cover each format (inline synthetic fixtures, no bundled Bibles), OSIS milestones, book-id mapping, rejection, UTF-16 and other encodings, references, abbreviations, suggestions and text splitting; `operator/scripture.rs` tests cover slide building; `db.rs` tests cover import, renaming and verse search.

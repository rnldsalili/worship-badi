# Bible

Zefania import, translations, reference lookup, verse search and verse slides. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Zefania parsing, references, book names, text splitting | [bible.rs](../../src/bible.rs) |
| Bible panel, lookup, picker, slides, extending a passage | [operator/scripture.rs](../../src/operator/scripture.rs) |
| Storage and queries | `import_bible`, `bibles`, `books`, `chapter_count`, `verses`, `search_verses` in [db.rs](../../src/db.rs) |

## Import

- Only Zefania XML (`parse_zefania`). It handles a BOM, a title element and Latin-1 encodings, and rejects other XML.
- Bible names are unique in the library. Removing a translation cascade-deletes its books and verses.
- The selected translation is remembered in the `bible` setting.

## References

- `parse_reference(input, books)`: `John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-` (to chapter end), `john 3.16`, `john 3 16`, en dash ranges. Everything after a comma is ignored.
- Book matching, in order: exact name (the Bible's own or the standard English name, only for books it contains), then the `ALIASES` table, then the lowest-numbered book whose name starts with the input. `suggest_book` uses the same rules for the hint.
- Input that is not a reference searches the text instead.

## Search

`search_verses` uses FTS5 (`verses_fts`, see [data](../agents/data.md#full-text-search)): every word is a prefix and all must match, case and accents ignored; verses with the exact phrase (an FTS phrase match) first, then Bible order. The panel asks for 200 hits. No hits shows a warning notification. `import_bible` and `delete_bible` keep the index in step, so a new importer only has to call `import_bible`.

Right-click a search result (that verse) or a chapter cell in the picker (the whole chapter) for *Add to service*: a passage in the Bible tab's translation, added without loading it (`passage`, `add_menu`; [services](services.md#adding-items)).

## Slides

- Loading a reference loads the **whole chapter** as slides and cues the first referenced verse.
- A typed range is "merged": its verses share slides, filled greedily up to `MAX_SLIDE_CHARS` (320), always at least one verse each. Verse numbers are superscripts.
- Other verses get one slide each; a long verse splits with `split_text` at sentence or clause boundaries into near-equal parts (labels like `16 (1/2)`).
- Caption: `Book chapter:verse(s) (Translation)`, drawn per the theme's caption settings.
- `+` grows the passage the live slide belongs to by one verse and shows it.
- A loaded chapter keeps its book name from its own translation (`Chapter.book_name`), so a service passage in another translation loads without changing the Bible tab's translation.
- Passages use the `bible_theme` theme; see [themes](themes.md).

## Tests

`bible.rs` tests cover Zefania parsing, encodings, references, abbreviations, suggestions and text splitting; `operator/scripture.rs` tests cover slide building; `db.rs` tests cover import and verse search.

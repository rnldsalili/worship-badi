# Bilingual slides

Two languages on one slide: a song's translation under its lyrics, a passage's second translation under each verse, styled by the theme. Cross-cutting rules: [rendering.md](../agents/rendering.md), [data.md](../agents/data.md).

## Source

| Concern | Source |
|---|---|
| The second-language line mark, drawing and fitting | `SECONDARY`, `plain_text`, `slide_text`, `line_ratios`, `fit_font` in [output.rs](../../src/output.rs) |
| Pairing a song's translation, splitting pairs | `translated_slides`, `pair`, `split` in [song.rs](../../src/song.rs) |
| Song field, column, search | `Song.translation`, `songs.translation` in `SCHEMA_V1`, `index_song` in [db.rs](../../src/db.rs) |
| Song editor's Translation area, slides | `SongEditor`, `song_slides` in [operator/songs.rs](../../src/operator/songs.rs) |
| A song item's *Translation* choice | `Item::Song.hide_translation`, `Item::present` in [db.rs](../../src/db.rs); `choices`, `song_item_menu`, `song_item_badges` in [operator/arrangements.rs](../../src/operator/arrangements.rs) |
| Bible tab picker, passage slides, caption | `second_for`, `load_passage`, `set_second_bible`, `chapter_slides`, `versions` in [operator/scripture.rs](../../src/operator/scripture.rs) |
| A passage item's second translation | `Item::Passage.second_bible_id`; `load_item`, `first_slide`, `passage_item` in [operator/service.rs](../../src/operator/service.rs); `problems` in [operator/readiness.rs](../../src/operator/readiness.rs) |
| Theme style and editor | `secondary_size`, `secondary_color`, `secondary_italic` in [theme.rs](../../src/theme.rs); `Knob::SecondarySize`, `Paint::Secondary`, `SAMPLES` in [settings/themes.rs](../../src/settings/themes.rs) |
| Packages, OpenLyrics | `Passage.second` in [package.rs](../../src/package.rs); `to_openlyrics`, `openlyrics` in [songfile.rs](../../src/songfile.rs) |

## How the second language travels

- A line of slide text starting with `output::SECONDARY` (U+001F) is a second-language line, drawn under the line above it. It rides inside `SlideItem.text` and `Live.text`, so fades, the slide group, NEXT, thumbnails, the stage and the up-next cache carry it with no extra field.
- `render_text` draws text without the mark exactly as before; with it, one block per line, second-language lines at `secondary_size`% in their colour (None = the text colour) and italic when `secondary_italic`. `fit_font` takes each line's (em width, height in lines), so auto-fit sizes both languages together, the slide group included.
- Trap: any UI that shows slide text as text (the slide list, spoken names) must pass it through `plain_text`. The audience text never holds chords in either language.

## Songs

- `Song.translation` (`songs.translation`) is a second lyrics text with the same `[Section]` markers. `translated_slides` pairs it before the arrangement: within each section (label matched ignoring case and spaces) translation line *n* goes under lyric line *n*, counting across the section's slides; the translation's blank lines and chords don't count. A section it lacks, or lines past its end, show alone; a section written out twice pairs from the start each time.
- Lines per slide count a line and its translation as one (`split` keeps them together). `Slide.chords` stays the original's lines, so the stage's Chords layout shows the original only; on a slide without chords `stage_chords` drops the `SECONDARY` lines too.
- Search: `index_song` puts the translation's words (chords stripped) in `songs_fts`' lyrics column.
- Editor: the *Translation* switch above the lyrics adds the translation box beside them (under them while the form is under 400 pt wide), on when the song has one; hidden, its text is still saved. Its placeholder is hand-broken into short lines: textarea placeholders don't wrap. The preview shows both.
- **Rule:** loading a song from Songs (or the palette or a URL) shows its translation when it has one. A service song item shows it too unless its *Translation* choice is *Hide the translation* (`hide_translation`, written only when true): row menu submenu, options panel and a *No translation* badge, offered only when the song has a translation ([services](services.md#song-items-own-choices)).

## Passages

- The Bible tab's second-translation picker (beside the translation menu, shown with two or more translations) lists None and the other installed translations; the choice is the `second_bible` setting. `second_for` ignores it when it is the passage's own translation or no longer installed.
- Changing it rebuilds the loaded passage with the new second translation (the output changes at the next slide) and, when that passage is a service item, saves it as the item's own. Passages added or looked up afterwards take it.
- `Item::Passage.second_bible_id` (serde default, not written when None, so items without one keep their old JSON byte for byte). A service passage loads in its own two translations (`load_passage`); stepping chapters keeps them. One no longer installed shows the primary only, and *Check service…* reports it.
- `chapter_slides`: verses pair by verse number, joined ones by any number they share (a verse the second translation joins is under each of its verses, once per slide); each verse is its own line with the second's under it; merged ranges fill `MAX_SLIDE_CHARS` counting both texts; a long pair splits both halves into as many slides. Caption and subtitle: `KJV / ADB` (`versions`). A `shortcut:` marks verse-number pairing (no versification mapping).

## Round trips

- Service packages carry `Song.translation` through `Song`'s serde and the passage's second translation by name (`Passage.second`), matched on import like the first; one not installed there is dropped from the item.
- OpenLyrics: verses in the first verse's language (`lang` + `translit`) are the lyrics, the next language met the translation, others are left out. Export writes the translation's verses with `lang="und"` (songs record no language codes: `shortcut:` in `to_openlyrics`). Other formats ignore translations.
- Print leaves translations out: lyric sheets print the lyrics only.

## Tests

`song.rs` (pairing by position, sections, lines per slide), `output.rs` (fitting with second-language lines), `db.rs` (v9 → v10 upgrade and translation search, passage JSON byte-identity, `present` hiding), `operator/songs.rs`, `operator/scripture.rs` (pairs, merged, long pairs), `operator/arrangements.rs`, `operator/readiness.rs`, `package.rs` (second translation by name, song translation), `songfile.rs` (OpenLyrics languages and round trip), `theme.rs` and `settings/themes.rs`. Drawing on a real projector, the picker, the editor layout and the theme controls were not tried in the running app.

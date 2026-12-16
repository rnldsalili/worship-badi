# Songs

Lyrics → slides, chords, the song editor and search, the copyright footer, and the song usage report. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Parsing, arrangement, line splitting, section kinds | [song.rs](../../src/song.rs) |
| Chord tokens, segments, stripping, transposition (pure) | [chords.rs](../../src/chords.rs) |
| The lyric line a song was found by, misspelled words (pure) | [find.rs](../../src/find.rs) |
| Library panel, editor, footer, slide items | [operator/songs.rs](../../src/operator/songs.rs) |
| Storage, search, tags, usage | `Song`, `search_songs`, `search_song_heads`, `find_songs`, `song_tags`, `last_shown`, `save_song`, `record_song_use`, `song_usage_report`, `song_usage_csv` in [db.rs](../../src/db.rs) |
| Section jump keys | `Operator::on_key`, `find_section` in [operator/mod.rs](../../src/operator/mod.rs) |
| Named arrangements: storage, editor picker | `Song.arrangements`, `named_arrangement`, `save_song` in [db.rs](../../src/db.rs); `render_order_picker` in [operator/arrangements.rs](../../src/operator/arrangements.rs) |

## Lyrics format

- `[Name]` alone on a line starts a section; a blank line starts a new slide within it. Text before any marker has an empty label.
- `parse_slides(lyrics, arrangement, max_lines)` is the single entry point: parse, apply the arrangement, then split by lines.
- **Lines per slide** (`max_lines` setting, default 4, 0 = no limit, capped at 20 in Settings): a longer slide splits into near-equal parts, larger first (5 lines by 4 → 3 + 2).
- A song may hold a translation (`Song.translation`): its lines show under the lyrics' lines, paired per section; slides come from `translated_slides`, which `parse_slides` calls without one. Detail, the Songs-tab rule and the service item's *Translation* choice: [bilingual](bilingual.md#songs).
- A song's own `max_lines` (None = the setting, 0 = no limit; the editor offers up to 10) wins. Build song slides only through `song_slides` in [operator/songs.rs](../../src/operator/songs.rs), which applies it, so the output, previews, thumbnails, stage and the service's next-item preview agree.

## Chords

- ChordPro-style inline: `[G]Amazing [G7]grace`, mid-word too (`glo[D]ry`). A chord token is root A–G, optional `#`/`b`, a quality built from `chords::is_quality`'s words and numbers (`m`, `maj7`, `sus4`, `m7b5`, `7(#9)`…), optional `/bass`. Other bracketed text in a line stays literal.
- **Ambiguity rule:** `chords::is_section` is the one test, used by `parse_document`, `tidy` and transposition: a line bracketed at both ends is a section unless it has chord tokens, except one chord token alone (`[C]` alone is a section, as before chords). A line of two or more chord tokens and nothing else (`[G] [C] [D]`) is a chord-only line; `[G]Amazing grace[C]` is a sung line. Without chord tokens every line reads as before.
- `Slide.text` is what the audience sees (chords stripped, chord-only lines dropped, spaces around a removed chord closed up); `Slide.chords` keeps the raw lines for the stage and equals `text` when there are none. `split` counts only sung lines; a chord-only line goes with the sung line after it. A slide of only chord lines has no text and is left out. `SlideItem.chords` is empty unless it differs from `text`.
- Lyrics without chords give exactly the slides they gave before chords (tested on the fixtures).
- `strip_lyrics` (chords and chord-only lines out, markers kept) feeds search and is the helper for anything printing lyrics.
- **Transpose:** `transpose` moves root and bass, keeps the quality. Spelling follows the target key: F, Bb, Eb, Ab, Db, Gb and their relative minors use flats, others sharps (`flats_after`: the song's key, else its first chord). The editor's *Transpose* −/+ (`transpose_song`) rewrites every chord in the lyrics field (section lines untouched) and the Key field (`transpose_key`); an unsaved edit like typing, undo history cleared. The stage's band transpose is separate ([stage](stage.md#chords-layout)).

## Arrangement (*Order*)

- Tokens like `V1 C V2 C B C` name sections; repeated tokens repeat the section; sections left out are skipped. Empty = as written.
- A token matches a section's exact label first (normalised: case, spaces, hyphens and dots ignored), else by kind and number via `section_kind` (`V2` = `Verse 2`, `C` = `Chorus`, `PC` = `Pre-Chorus`…).
- The editor shows `arrangement_problems`: unknown tokens, then labelled sections the order never uses; named orders' problems follow, prefixed with their name.

## Named arrangements

- Besides its default order (`songs.arrangement`) a song keeps any number of named ones ("Short", "Christmas") in `song_arrangements` ([data](../agents/data.md)): same token syntax, names unique per song ignoring case, deleted with the song.
- `Song.arrangements` is (name, order) in creation order. `search_songs` and `song` fill it; `save_song` replaces the whole list in one savepoint with the song row (`add_songs` writes the same way inside its one transaction, without a savepoint), refusing empty or duplicate names. Trap: a `Song` built without them and saved over an existing id deletes its arrangements.
- Editor: the *Arrangement* picker beside *Order* lists Default and the named ones; the Order field edits the checked one (`SongEditor.orders`, Default first, the others wait there). *New arrangement…* starts from the order being edited; rename and delete apply on Save. The preview plays the order being edited.
- Loading from Songs always plays the default order; a service item may pick a named one ([services](services.md#song-items-own-choices)).
- OpenLyrics has one `verseOrder`, so export and import carry only the default order; backups carry everything.

## Section kinds and keys

- `section_kind` maps a label to `SectionKind` + optional number; aliases live in that function.
- Keys while not typing: `C B P T I E` jump to the next chorus, bridge, pre-chorus, tag, intro, ending; `1`–`9` to verse n. The search starts after the cue (else the live slide) and wraps. A section without a number counts as verse 1.
- Kinds also pick the section pill colour (`section_colors`).

## Editor and search

- ⌘N or *+* starts a new song; ⌘S saves; a title is required (`save_song` rejects an empty one). `id == 0` means unsaved.
- **Saving during a service** (`save_song`): the loaded song is rebuilt in place and `restyle` puts its corrected words on screen at once (locked: on unlocking), also when it is on air behind an item loaded since (`on_air_live`). The live slide and the cue stay on their words through added, split and removed slides (`same_place` in [operator/place.rs](../../src/operator/place.rs), used by every `build_slides`). Another saved song loads only while nothing is on screen; a new one always loads.
- ***Edit this slide*** (`edit_slide` in [operator/service.rs](../../src/operator/service.rs); songs and custom slides only): the right-click menu of a slide, or ⌘K for the live, else the cued one. It opens the same editor with the cursor where the slide starts. Slides carry no source line, so `song::line_of` looks for the slide's words in its section (chords and translation left out), else for its first line, else the marker. The slide list has one menu for all rows (`menu_slide`), so `show` draws no more.
- **Layout** (`render_editor`): header with Save, Cancel and a quiet *Delete…* set apart (existing songs). Tabs *Lyrics* (Title, Writers, the lyrics box filling the pane, the *Translation* switch splitting it in two) and *Details* (every other field, two columns that wrap to one when narrow); the preview column shows on both. Focus opens on Title for a new song, the lyrics for a saved one. The editor measures its width (`SongEditor.width`) to shrink the preview cards from 220 to 120 pt and turn *Delete…* into an icon in a narrow window.
- **Preview parsing:** the preview's slides and problems are parsed once per change (`editor_preview`, cached while its `PreviewOf` inputs are equal); the lyrics, translation and arrangement fields redraw only the centre, on a text change (`preview_follows`), never on a caret blink. **Trap:** a new field the preview reads must be in `PreviewOf` and follow it, or the preview goes stale.
- **Clean up** (on the row above the lyrics, `clean_up_lyrics`): `songfile::clean_up` (pure) turns headings into markers (all-capitals ones in title case, never a line with chords), moves chord lines above the words inline (`chords::inline_chord_lines`: by character column, a chord past the end at the end, a chord line with no words under it a chord-only line, a lone chord there dropped since `[G]` alone is a section, a lone `A` read as a word), takes a trailing CCLI/© footer out and `tidy`s. The footer fills only empty writers, copyright and CCLI fields.
- Clean up writes with `replace_all`, which keeps each box's undo history (`set_value`, used by Transpose, clears it). Its note replaces the syntax hint with *Revert* while the lyrics are unchanged since; Revert restores the lyrics and empties the fields it filled unless edited.
- Song records: key, tempo (BPM, 0 = none), tags (comma-separated; `Song::tag_list` splits them), song book and number, alternate title, notes and lines per slide. Notes are operator-only: nothing that builds slides reads them.
- Search is FTS5 (`songs_fts`, see [data](../agents/data.md#full-text-search)): every word is a prefix, all must match across title, alternate title, author, tags, song book number and lyrics (indexed without chords, so `glo[D]ry` finds "glory"; the translation's words count as lyrics); case and accents ignored. Ranked: title starts with the query, title has every word, the non-lyric fields have every word, the words in a row in the lyrics, lyrics needed otherwise; then by title. A blank query lists all; a query with no letters or digits lists none. ↑/↓ load a song, Enter cues one: the first result after typing (`SongList.typed`), else the loaded song; no result, nothing. **Trap:** the kit's input reports `Change` after Enter too, so only a text that differs from `SongList.text` counts as typing. The phone remote's Songs tab uses `find_songs` (lyrics from `bare_songs`) and `cue_song` too, never the editor ([remote](remote-tabs.md#bible-and-songs-tabs)).
- **The matching line** (`SongHead.in_lyrics`: the last two ranks): the row's second line, the ⌘K row and the phone's row show the lyric line the search found the song by (`find::matching_line`: the first line the typed words run on from, else the first with the most of them; lyrics, then translation), read from the song because the index keeps no text. Enter, ↑/↓, a click and ⌘K cue the first slide with that line (`slide_with`, on the slides as ordered; slide 1 when the order leaves it out); a title match, a command URL and the phone start at slide 1. The list reads a line when its row first draws (about 17 µs each) and keeps it until the next answer (`SongList.lines`). **Trap:** the list shows the old answer until a new one lands, so lines go by `SongList.found_by`, never the box's text. The row stays two lines high (`SONG_ROW_H`).
- **Closest matches:** `Db::find_songs` runs `close_song_heads` only when the normal search finds nothing: at most 30 songs, under that heading (`SongList.close`). A typed word no song has stands for the 20 nearest of the index's own words (`find::Typed`: one edit for 4–7 letters, two from 8, none for shorter words and numbers; two letters swapped are one edit; compared with the start of the known word; a Hangul syllable counts as its letters); still nothing, and one of three or more words may be missing. The normal search comes first and before the tag filter, so a tag that empties the list never starts it. In ⌘K the close songs are the last group and only looked for when no song or passage matched, so Enter never takes a guess over a row that matched. Command URLs (`find_song`) and the whole-library readers use the normal search alone: they must not guess.
- Resting the pointer on a row shows the song's title and first four lines (read then, `first_lines`).
- **Search runs off the main thread** (`find_songs` → `search_library`, on a `Db::open_read_only` connection the first search opens on its thread; one that will not open sends searches to the main connection): the list keeps its rows until the answer lands, and a newer search drops an older one's answer. Enter and ↑/↓ first finish a pending search on the main connection (`finish_song_search`), so they act on the text as typed; `reload_songs` searches at once. A library without a file (tests) always searches on the main thread. The list holds `SongHead`s (id, title, author, key, tags, whether the lyrics found it); loading, a click and Edit read the whole song (`full_song`).
- The list is virtual (GPUI `list()`, `Operator.song_rows`): only rows in view (and 200 pt past it) are built and measured each frame; the rest count as `SONG_ROW_H`, the tallest a row gets (measuring all 3,000 after each search took a 40–60 ms frame). Up/Down's next row is always in that overdraw, so it is revealed exactly. A row style that makes a row taller needs `SONG_ROW_H` raised, or a reveal from far off stops short of its row. **Trap:** whatever replaces `songs` or the *Shown* dates must call `reset_song_rows`, or rows keep a stale count or height. Rows hold a song's id and look it up on click.
- The list shows each song's key and *Shown <date>* (`last_shown`, from song usage; a day's first use sets that one song's label, [usage](#song-usage)). Tag chips above it (`song_tags`, case-insensitive) filter the answer (`show_songs`): a song must have every chosen tag; a chosen tag that disappears stops filtering. A keystroke or a tag chip runs only the search; `reload_songs` (tags and *Shown* dates too) is for changed songs.
- Right-click a song row for *Add to service* (added without loading it, [services](services.md#adding-items)), *Edit* and *Delete…* (the editor's confirmation; it clears the loaded song and closes the editor only when they are that song; *Undo* or Settings restores it for 30 days, [below](#recently-deleted-songs)).
- A song's theme is `theme_id` (None = the default song theme); see [themes](themes.md).
- A song's backing track is `track_id`, an audio file of the media bin picked in the editor's Details tab: [when it starts](media.md#backing-tracks).
- *Theme for all N listed songs* in the same menu (from two songs on, `listed_theme_menu`) gives the songs listed when the menu opened one theme, after a question. It and the header's theme menu write the theme alone (`set_song_themes` in the operator and `Db`). **Trap:** never `save_song` the loaded `Song` for such a change: it is a copy in memory and would put old words back over a song changed elsewhere. An open editor on one of the songs follows, unless another theme was picked in it.

## Recently deleted songs

- `delete_song` (so a merge too) moves the song, named arrangements included, to `deleted_songs`: the `Song` as JSON, its old id (`song_id`) and the local day. A table of its own, not a flag on `songs`: no query over `songs` can show a deleted song by mistake.
- **Older versions:** an import that gives a song new words ([library-files](library-files.md#songs-here-with-other-words)) keeps it as it was in a row too (`keep_version`), so one song can have several. A row is an older version (`DeletedSong.older`) while its song is in the library or has a later row; no column says so.
- **`restore_song` takes the row's id, not the song's** (`AUTOINCREMENT`, so a late *Undo* never meets another song's row). With the song in the library it swaps the two versions: restoring twice gives back the first.
- A deleted song comes back under its old id, so its service items and *Shown* date fit again; a merged song's stay with the song kept. `delete_theme` and `delete_media` clear the theme and the backing track in these rows too: the id may go to another one.
- *Undo* on the notice (`confirm_delete`) and *Restore* in Settings → Library → *Recently deleted* (`deleted_rows`) both call `settings::restore_song`, which notifies `Prefs`; the operator then reads its songs and the open service again. Neither changes the words on screen (an older version waits for the next slide). A restored song that was on screen is loaded again at its slide, and an item loaded while its song was deleted gets its slides (`song_back`, [places](live-controls.md#places)). The question says so when unsaved edits to the song would go with it.
- `deleted_rows` draws every row of a short list (Tab and a screen reader reach only what is drawn) and, past 200, only those in view: an import can put thousands there.
- `purge_deleted_songs` runs at launch (`main`) and drops rows over 30 days old; the last row of the highest `song_id` stays, its data emptied to `{}`, so that id is never given again ([data](../agents/data.md#current-contracts)).
- Backups carry the table; service packages never do (`pack` reads only the songs in the service).

## Footer

`copyright_line` builds the footer on the **first slide only** (every slide keeps its room, `Live.item_footer`, so the lyrics don't shift): title · author · © copyright · CCLI Song # · CCLI Licence # (the `ccli_licence` setting). No © before "Public domain" (in the app's languages) or a text with its own ©; a licence with a letter in it ("OneLicense A-701234") prints as typed. It is empty when the song has neither copyright nor CCLI number.

## Song usage

- `show()` notes a use only when the song is saved (`id != 0`) **and** an output window is open: only what reaches the screen counts.
- After the slide, never before it (`note_song_use`): a song already noted today (`ShownToday`, cleared when the local day changes) costs nothing; a new one is written 100 ms later by `record_song_uses`, which also runs at quit, so a use just before quitting still counts. A failed write is logged and forgotten (`ShownToday::record`), so the song's next slide that day tries again.
- One row per song per local day (`INSERT OR IGNORE`), so two services on one day count once. This is a marked `shortcut:` in `record_song_use`.
- Settings → Library → Song usage → *Export…* opens a dialog ([settings/usage.rs](../../src/settings/usage.rs)): from and to (this year at first) and *Only days with a service dated that day*, which takes out rehearsals in past data too and says how many days it leaves out. *Export…* writes `song_usage_report`, one row per song (its words as at the last use, the number of days, first and last day); *Every use…* writes `song_usage_csv`. Both RFC 4180 quoting, CRLF, English headings.
- **A song in the report is its `song_id` and its title** (case ignored): up to 0.2.0 a new song could take a deleted one's id, so one id may hold two songs.

## Tests

`song.rs` tests cover markers, blank lines, arrangement order and precedence, line splitting, problems, chords off the audience text, lines per slide with chord lines and the no-chords-unchanged property; `find.rs` tests cover near words and the matching line (a phrase across two lines, chords inside a word, the translation, a repeated chorus); `chords.rs` tests cover recognition, segments, stripping, transposition and chord lines moved inline; `songfile.rs` tests *Clean up* on a pasted SongSelect sheet; `db.rs` tests cover the record fields, FTS search (ranking bands, close songs, prefixes, special characters, index kept in step, chords and translations), tags, last shown, named arrangements (CRUD, unique names, all-or-nothing save, cascade) and usage/CSV; `operator/songs.rs` tests the per-song lines override, the slide a found line is on and slides built in a service item's choices; `operator/arrangements.rs` tests arrangement names. The editor's layout (both tabs, the Translation split, light and dark, the minimum window) was checked in the running app; its Transpose buttons, Clean up and Revert, the arrangement picker and the song row menu were not clicked there.

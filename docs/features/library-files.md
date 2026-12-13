# Library files

Song import and export, and backing up or restoring the whole library. Cross-cutting rules: [architecture.md](../agents/architecture.md), [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Song file parsers, format detection, OpenLyrics and ChordPro export | [songfile.rs](../../src/songfile.rs) (`parse`, `read_all`, `export_all`, `to_openlyrics`, `export_chordpro`, `to_chordpro`) |
| Other apps' files and databases, folder expansion, RTF, protobuf | [songimport/](../../src/songimport/mod.rs) (`parse`, `expand`, `read_database`; one file per source) |
| Backup zip, unpack and check, staging, startup swap | [backup.rs](../../src/backup.rs) (`Snapshot`, `unpack`, `Unpacked::stage`, `apply_staged`) |
| Automatic backups: names, due check, pruning; scheduling and settings | `auto_backup_due`, `Snapshot::write_auto` in [backup.rs](../../src/backup.rs); `start_auto_backups`, `AutoBackup` in [settings/library.rs](../../src/settings/library.rs) |
| Settings → Library page, pickers, confirm dialog, relaunch | [settings/library.rs](../../src/settings/library.rs) |
| Batch insert, schema version, consistent copy | `add_songs`, `schema_version`, `vacuum_into` in [db.rs](../../src/db.rs) |
| Duplicate detection: title normalization, buckets, confidence, `Not duplicates` memory | [duplicates.rs](../../src/duplicates.rs) (`find`, `normalize_title`, `is_dismissed`) |
| Merging, its dry run and report; song usage and service counts for the list | `merge_songs`, `MergeReport`, `repoint_song_item`, `song_use_counts`, `song_services` in [db.rs](../../src/db.rs) |
| Find duplicates dialog | [settings/duplicates.rs](../../src/settings/duplicates.rs); operator side `follow_merged_songs` in [operator/songs.rs](../../src/operator/songs.rs) |
| *Inbox folder* row (service packages and song files from a shared folder) | `inbox_rows` in [settings/library.rs](../../src/settings/library.rs); detail in [packages](packages.md#inbox) |

## Import and export

- `parse(name, bytes)` detects the format from content as well as extension: plain text, SongSelect `.txt`/`.usr`, OpenLyrics, ChordPro, OpenSong. Each is converted to the app's lyrics format (see [songs](songs.md)); OpenLyrics `verseOrder` becomes the arrangement.
- `parse` asks `songimport::parse` first, for ProPresenter 6 (`.pro6` or an `RVPresentationDocument` root), ProPresenter 7, FreeShow (`.show` or show-shaped JSON), PowerPoint and Word (any zip). Their section orders (ProPresenter's selected or first arrangement, FreeShow's active layout) become the arrangement, as label tokens without spaces (`Verse1`).
- **`.pro` trap:** it is both ChordPro and ProPresenter 7. The protobuf reader runs first; when it fails on bytes with no NUL, the file is read as ChordPro text.
- `read_all(paths)` is the entry point for picked or dropped paths (drag and drop can call it too): `songimport::expand` swaps a folder for the song files and song databases directly inside it (not recursive, hidden files skipped), and any file with the SQLite header goes to `read_database` instead of `parse`. A database's failure reason is shown in the "couldn't be read" list, because the fix is the user's (a missing `SongWords.db`).
- Databases open read-only and are told apart by their tables: OpenLP (`songs` + `authors_songs`), EasyWorship (`song`, with `SongWords.db` beside it; picking `SongWords.db` itself is refused with a hint). Each importer's doc comment lists the tables, columns and protobuf field numbers it relies on.
- Word and PowerPoint files are unpacked with `backup::unzip` ([zip files](#zip-files)) into a temp folder, capped at 1 GB and 10,000 entries (`office.rs` constants). A Word document's text goes back through `parse` as a `.txt` file (title line, headings, blank paragraphs between slides); slides follow the `presentation.xml` order and the file name is the title. Their size limit is `MAX_OFFICE`, not the 1 MB one.
- EasyWorship words and ProPresenter text are RTF: `songimport/rtf.rs` reads `\'hh` as Windows-1252 whatever the code page says, and a `\u` surrogate pair (an emoji) comes out as U+FFFD (both marked `shortcut:`).
- A song whose title and lyrics match one already in the library, or earlier in the same batch (case and surrounding whitespace ignored, `db::song_key`, also used by service packages), is skipped. `add_songs` inserts the batch in one transaction; a file that fails to parse never stops the rest.
- After an import or a merge, Settings notifies `Prefs`; the operator's `Prefs` observer sees `Db::song_writes` moved and reloads the song list as well as restyling ([duplicates](#duplicate-songs)).
- Export writes one file per song, never overwriting (`Title (2).xml`): Settings → Library → Export songs → *OpenLyrics…* (`export_all`) or *ChordPro…* (`export_chordpro`, `.cho`). The OpenLyrics writers field goes out as a single `<author>` so it round-trips exactly. Both round-trips are tested.
- **Chords** ([songs](songs.md#chords)) survive import and export. ChordPro import keeps them inline and keeps chord-only lines (tabs, `#` comments and `[*annotations]` dropped; a lone chord line is dropped, since it would read as a section); it also reads `{key}` and `{tempo}`. OpenLyrics `<chord name>` (0.8) and `<chord root structure bass>` (0.9, `min7`→`m7`, `dom7`→`7`) become inline tokens and export writes `<chord name="…"/>`. OpenLP's inline `[G]` chords are kept. `tidy` tells markers from lyric lines with `chords::is_section`.
- ChordPro export: `{title}`, `{artist}`, `{key}`, `{tempo}`, `{copyright}`, `{ccli}`, then each section: chorus kinds inside `{start_of_chorus}`…`{end_of_chorus}` (labelled when not plain "Chorus"), other labels as `{comment: Label}`. Our importer only turns a comment that `heading` recognises into a section, so custom labels and the arrangement don't round-trip.
- OpenLyrics song records: a second `<title>` ↔ alternate title (extra titles on import join with `; `), `<key>`, `<tempo type="bpm">` (other tempo types import as none), the first `<songbook name entry>`, `<themes>` ↔ tags and `<comments>` ↔ notes. Lines per slide has no OpenLyrics field and is not exported. Second-language verses (`lang`) ↔ the song's translation ([bilingual](bilingual.md#round-trips)).
- Text that is neither UTF-8 nor UTF-16 is read as Latin-1 (marked `shortcut:`).
- **SongSelect `.txt`** is told by a trailing footer (`footer_start`): the last blank-separated blocks that each hold a CCLI, ©, licence or `ccli.com` line, one of them a `CCLI Song` line. A CCLI line anywhere else leaves the file plain text, every line kept. `read_footer` takes the first other line as writers (`|` between them) and later ones as copyright. The same footer helpers serve the editor's *Clean up* ([songs](songs.md#editor-and-search)).
- **SongSelect `.usr`**: `[S A…]` → CCLI number, Author → writers, Copyright (+ `Admin`) → copyright, the first of `Keys` → key, `Themes` (`/t` between) → tags, `Fields`/`Words` → `[Section]` markers and lines. No real SongSelect file was tried; fixtures follow the published layout.
- **Chord sheets in plain text** (and Word documents, which go through the same `lyrics` helper): chord lines above the words move inline by column (`chords::inline_chord_lines`) only when the file has at least two such lines, since one could be a lyric that looks like chords.

## Duplicate songs

- The import skips only exact duplicates (`song_key`). Settings → Library → *Find duplicates* opens a dialog (as wide as the window allows, up to 860 pt) of likely ones from `duplicates::find`, run on every song on the main thread when it opens and after each merge.
- **Matching:** the same normalized title, a title equal to another's alternate title (split on `;`), or the same first 8 lyric words with bigram Jaccard ≥ 0.6. Titles drop bracketed parts, accents (Latin only, `shortcut:`), punctuation and one leading `the`/`a`/`an`; lyrics drop chords, chord-only lines and `[Section]` markers.
- **No all-pairs comparison:** songs are bucketed by those keys and lyrics compared only within a bucket; a bucket over 100 songs is skipped (`shortcut:`). Groups are connected pairs; confidence is the best pair's (title 40 or alternate title 30, plus 60 × lyric likeness). A 10,000-song test bounds the time.
- **Not duplicates** saves the group's ids in `duplicates_dismissed` (JSON list of id lists, not `Prefs`); a group is hidden while all its ids are in one saved set.
- **Merge** (`merge_songs`, one transaction; the preview is the same call rolled back): song items' JSON in `service_items.data` gets the kept id with every other byte unchanged; `song_usage` moves (`UPDATE OR IGNORE`, a day both were shown stays one use); named arrangements the kept song lacks by name are copied (so an item's chosen arrangement survives); the kept song's empty author, copyright, CCLI, key, tempo, tags, song book and number, alternate title, notes and translation are filled; then `save_song` and `delete_song` (both savepoints, so they nest in the merge).
- Unchecking *Merge* on a song leaves it out; the dialog draws the 40 most likely groups (`shortcut:`).
- **Operator:** Settings records removed → kept ids in the `MergedSongs` global and notifies `Prefs`; the operator's observer takes them (`follow_merged_songs`): the loaded song and its service item move to the kept song, the open service is read again, a clean editor on a merged song closes, and a removed song's editor with unsaved edits saves as a new song.

## Backup and restore

- **Backup:** `Snapshot::take` runs `VACUUM INTO` on the main thread (never a raw copy of a WAL database); `write_zip` copies `media/` and zips with `zip_dir` (the folder `Worship Badi backup/` inside the zip, as ditto's `--keepParent` made it), writing and syncing `.zip.partial` then renaming.
- **Restore** is two-phase. `unpack` extracts (`unzip`, capped by `MAX_BACKUP_BYTES`/`MAX_BACKUP_ENTRIES`) into `restore-unpacked/` beside the library and checks the database: a `songs` table and `user_version` no newer than the open library's `schema_version` (so new migrations need no change here). Confirming moves it to `restore-staged/` and relaunches.
- **The swap runs in `main` before `Db::open`** (`apply_staged`): the current `library.db`, `-wal`, `-shm` and `media/` move to `before-restore-<date time>/`, then the staged files move in. Any failed rename moves everything back. Never swap under an open connection: a stale `-wal` would corrupt the restored database.
- Relaunch is `platform::relaunch`: on macOS a `/bin/sh` loop that waits for this process to exit and execs the same binary, not `cx.restart()`, which goes through `open -n` and drops `WORSHIP_BADI_DB`; on Windows GPUI's `cx.restart()`, which waits the same way and keeps the environment.
- Theme backgrounds are stored relative to `media/`, and older absolute paths relink by file name (also a path written on another OS: `/Users/…` read on Windows, `C:\Users\…` read on a Mac), so a restore on another computer or a moved library keeps its backgrounds ([themes](themes.md#model)).

## Zip files

- `backup::zip_dir` and `backup::unzip` make and read every zip (backups, `.wbservice` packages, `.docx`/`.pptx`) with the `zip` crate, deflate only, the same code on every OS. Never shell out to `ditto` or another tool. Files stream through `io::copy`.
- Writing: names use `/`, UTF-8 flagged when not ASCII; every folder gets an entry, so empty ones survive; already-compressed media (`STORED` extensions) is stored, the rest deflated. Entries carry no date (1980-01-01, `shortcut:`). A file name with a backslash fails the backup or export with a message: no reader would accept it.
- Reading: names are tried as UTF-8 first (ditto, which wrote backups and packages before, doesn't set the flag), then CP437; `__MACOSX/`, `.DS_Store` and `._*` are skipped. Every name is checked before anything is written: absolute, a drive letter, a backslash, an empty, `.` or `..` part, or a link refuses the whole zip. So do more entries or bytes than the caller's limits, declared in the central directory or actually written (a lying header stops at the cap). Refusals are `t!` sentences, shown as the error.
- `tests/fixtures/ditto-backup.zip` and `ditto-package.wbservice` were made by `/usr/bin/ditto` with the old flags; tests read them.

## Automatic backups

- Off by default. Settings → Library: a switch, a folder (turning it on with no folder asks for one) and *Keep the last* N (default 10, 1–100). Keys: [data.md](../agents/data.md#current-contracts).
- `start_auto_backups` (from `main`, with the operator window) checks 10 s after launch, then hourly: due when the folder has no automatic backup stamped within 24 hours. `Snapshot::take` on the main thread, `write_auto` (zip, then prune) in the background.
- Names are `Worship Badi backup <yyyy-mm-dd HHMM>.zip`. Pruning deletes only files matching exactly that pattern beyond the newest N, never manual backups (date only) or other files. The newest is never pruned.
- A missing or unwritable folder logs an error each check and shows one warning notification per run (again after the settings change). The folder is never created: it may be an unplugged drive.
- No backup at quit: zipping big videos could hold quitting up, and the next launch's backup holds the session's changes.

## Tests

`songfile.rs` tests cover each format (SongSelect also with CRLF, a BOM, Latin-1, missing fields and a CCLI line that isn't a footer), plain-text chord sheets, ChordPro chords kept, OpenLyrics chords both ways and both export round-trips; `songimport` tests build small OpenLP and EasyWorship databases, protobuf bytes, `.pro6` XML, a FreeShow show, RTF snippets and `.pptx`/`.docx` files zipped in code, plus folder expansion and the `.pro` fallback; no file saved by those apps was tried. `duplicates.rs` tests cover title normalization, lyric words, grouping and ranking, remembered decisions and a generated 10,000-song library; `db.rs` tests cover the item JSON rewrite (byte identity, keys inside strings and nested objects) and a merge's dry run, items, usage, arrangements, filled fields and search index. The dialog and the operator's follow-up were not run in the app. `backup.rs` tests cover a zip round trip (accented and Korean names, nested and empty folders, flat and with a parent folder), the ditto fixture restored, each refused name and a link, the entry and size caps (declared and a lying header), backup then check, refusing a newer schema or a zip with no database, the startup swap including rollback, and automatic backup naming, due check and pruning (pure and on a temp folder). The Settings buttons and pickers were not clicked in the running app; the backup → stage → swap path was run for real on scratch libraries. Automatic backups were not run in the app (timer, switch, folder picker, warning).

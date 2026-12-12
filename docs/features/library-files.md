# Library files

Song import and export, and backing up or restoring the whole library. Cross-cutting rules: [architecture.md](../agents/architecture.md), [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Song file parsers, format detection, OpenLyrics export | [songfile.rs](../../src/songfile.rs) (`parse`, `export_all`, `to_openlyrics`) |
| Backup zip, unpack and check, staging, startup swap | [backup.rs](../../src/backup.rs) (`Snapshot`, `unpack`, `Unpacked::stage`, `apply_staged`) |
| Automatic backups: names, due check, pruning; scheduling and settings | `auto_backup_due`, `Snapshot::write_auto` in [backup.rs](../../src/backup.rs); `start_auto_backups`, `AutoBackup` in [settings/library.rs](../../src/settings/library.rs) |
| Settings → Library page, pickers, confirm dialog, relaunch | [settings/library.rs](../../src/settings/library.rs) |
| Batch insert, schema version, consistent copy | `add_songs`, `schema_version`, `vacuum_into` in [db.rs](../../src/db.rs) |

## Import and export

- `parse(name, bytes)` detects the format from content as well as extension: plain text, SongSelect `.txt`/`.usr`, OpenLyrics, ChordPro, OpenSong. Each is converted to the app's lyrics format (see [songs](songs.md)); OpenLyrics `verseOrder` becomes the arrangement.
- A song whose title and lyrics match one already in the library, or earlier in the same batch (case and surrounding whitespace ignored), is skipped. `add_songs` inserts the batch in one transaction; a file that fails to parse never stops the rest.
- After an import, Settings notifies `Prefs`; the operator's `Prefs` observer reloads the song list as well as restyling.
- Export writes one OpenLyrics file per song, never overwriting (`Title (2).xml`). The writers field goes out as a single `<author>` so it round-trips exactly. Round-trip is tested.
- OpenLyrics song records: a second `<title>` ↔ alternate title (extra titles on import join with `; `), `<key>`, `<tempo type="bpm">` (other tempo types import as none), the first `<songbook name entry>`, `<themes>` ↔ tags and `<comments>` ↔ notes. Lines per slide has no OpenLyrics field and is not exported.
- Text that is neither UTF-8 nor UTF-16 is read as Latin-1 (marked `shortcut:`).

## Backup and restore

- **Backup:** `Snapshot::take` runs `VACUUM INTO` on the main thread (never a raw copy of a WAL database); `write_zip` copies `media/` and zips with `/usr/bin/ditto`, writing `.zip.partial` then renaming.
- **Restore** is two-phase. `unpack` extracts into `restore-unpacked/` beside the library and checks the database: a `songs` table and `user_version` no newer than the open library's `schema_version` (so new migrations need no change here). Confirming moves it to `restore-staged/` and relaunches.
- **The swap runs in `main` before `Db::open`** (`apply_staged`): the current `library.db`, `-wal`, `-shm` and `media/` move to `before-restore-<date time>/`, then the staged files move in. Any failed rename moves everything back. Never swap under an open connection: a stale `-wal` would corrupt the restored database.
- Relaunch is a `/bin/sh` loop that waits for this process to exit and execs the same binary, not `cx.restart()`, which goes through `open -n` and drops `WORSHIP_BADI_DB`.
- Theme backgrounds are stored relative to `media/`, and older absolute paths relink by file name, so a restore on another Mac or a moved library keeps its backgrounds ([themes](themes.md#model)).

## Automatic backups

- Off by default. Settings → Library: a switch, a folder (turning it on with no folder asks for one) and *Keep the last* N (default 10, 1–100). Keys: [data.md](../agents/data.md#current-contracts).
- `start_auto_backups` (from `main`, with the operator window) checks 10 s after launch, then hourly: due when the folder has no automatic backup stamped within 24 hours. `Snapshot::take` on the main thread, `write_auto` (zip, then prune) in the background.
- Names are `Worship Badi backup <yyyy-mm-dd HHMM>.zip`. Pruning deletes only files matching exactly that pattern beyond the newest N, never manual backups (date only) or other files. The newest is never pruned.
- A missing or unwritable folder logs an error each check and shows one warning notification per run (again after the settings change). The folder is never created: it may be an unplugged drive.
- No backup at quit: zipping big videos could hold quitting up, and the next launch's backup holds the session's changes.

## Tests

`songfile.rs` tests cover each format and the export round-trip; `backup.rs` tests cover backup then check, refusing a newer schema or a zip with no database, the startup swap including rollback, and automatic backup naming, due check and pruning (pure and on a temp folder). The Settings buttons and pickers were not clicked in the running app; the backup → stage → swap path was run for real on scratch libraries. Automatic backups were not run in the app (timer, switch, folder picker, warning).

# Data

Read when: tables, columns, migrations, settings keys, media files, queries, the song usage CSV. Related: [architecture.md](architecture.md), [themes](../features/themes.md).

## Ownership / entry points

| Concern | Source | Notes |
|---|---|---|
| Schema and migrations | `SCHEMA_V1` and `Db::init` in [db.rs](../../src/db.rs) | The first release's schema; migrations after it ordered by `PRAGMA user_version` |
| Songs | `Song`, `search_songs`, `search_song_heads` (what a list row shows), `song`, `songs` (several by id in one read; `bare_songs` without arrangements), `save_song`, `delete_song`, `song_tags`, `last_shown` | Named arrangements in `song_arrangements`; `songs.translation` ([bilingual](../features/bilingual.md)); detail: [songs](../features/songs.md) |
| Bibles | `import_bible`, `books`, `chapter_counts`, `verses`, `search_verses` | Detail: [bible](../features/bible.md) |
| Themes and media | `themes`, `save_theme`, `delete_theme`, free fn `import_media` | Detail: [themes](../features/themes.md) |
| Media bin | `Media`, `media`, `add_media`, `rename_media`, `delete_media`; table `media` | Detail: [media](../features/media.md) |
| Settings | `setting`, `set_setting` | Key/value strings |
| Song usage | `record_song_use`, `song_usage_csv` | Detail: [songs](../features/songs.md#song-usage) |
| Services | `Item`, `ServiceItem`, `services`, `service_items`, `save_service_items` | Item JSON tagged by `kind` with an optional `note` and `planned_minutes`; song items' optional `arrangement`, `theme_id`, `max_lines`, `hide_translation`; passages' optional `second_bible_id`; `services.date`, `services.start`; detail: [services](../features/services.md#data) |
| Import, backup | `add_songs`, `schema_version`, `vacuum_into` | Detail: [library-files](../features/library-files.md) |
| Duplicate songs | `merge_songs`, `song_use_counts`, `song_services` | Detail: [library-files](../features/library-files.md#duplicate-songs) |
| Service packages | `in_transaction`, `insert_service_rows`, `song_key`, `song_keys`; serde on `Song` | Format and import: [packages](../features/packages.md) |

## Current contracts

- One SQLite file, opened with `foreign_keys` on and WAL journaling. Bible books and verses cascade-delete with their Bible.
- **Durability (`synchronous = NORMAL`, set by `Db::init` only when WAL took):** a commit does not wait for the disk. After a power cut or OS crash the last commits can be missing; the file is never corrupted, and the app crashing loses nothing. Backups are unaffected: `VACUUM INTO` copies one committed state. Every connection (`Db::init`, `open_read_only`) also gets `tune`: sorts in memory and a 16 MB page cache.
- **The first release's schema is `SCHEMA_V1`**: a new library gets it and the preset themes in one transaction. The twelve migrations of the builds before that release were folded into it, so a library those builds made (version 2 to 12) is refused as newer; one at 12 has this schema and works once its `user_version` is set to 1.
- **Migrations are append-only**, from `MIGRATE_V2` on (none yet). Each runs when `user_version` is below its number and sets the new version inside the same transaction. Never edit `SCHEMA_V1` or a shipped migration: existing libraries already ran them.
- **A newer library is refused, untouched:** `Db::init` reads `user_version` before the app writes anything (even the switch to WAL) and returns `NewerLibrary` when it is above `SCHEMA_VERSION`; `main` then shows the startup error ([architecture](architecture.md#flow--state)). Releases without a migration share one number, so going back between them still opens. 0.1.0–0.1.2 predate the guard and open any library.
- **Settings** are untyped string pairs. Keys are string literals at their call sites; find them with `rg -n 'setting\("' src`. App-wide ones are loaded into `Prefs` ([library.rs](../../src/library.rs)) with their defaults; a missing or unparsable value falls back to that default.
- `outputs` and `looks` (JSON lists, `Prefs` keys) hold the output windows and the user's own looks; with no `outputs` the older `output_display` UUID becomes the first output's display, so keep reading it ([outputs](../features/outputs.md#model-and-settings)).
- `logo_theme` (theme id, empty = none) is a `Prefs` key; a deleted theme reads as none (`Prefs::logo`), so `delete_theme` need not touch it.
- `remote` (`on`; anything else = off, the default) and `remote_port` (1–65535; empty or unparsable = automatic) are `Prefs` keys for the local-network server; the operator starts or stops it when they change ([remote](../features/remote.md#settings-and-connecting)). `remote_pin` (six digits) is the phone remote's PIN, made when the server first starts and replaced by *New PIN* ([signing in](../features/remote.md#signing-in)).
- JSON-valued keys for output layers ([live controls](../features/live-controls.md#output-layers)): `overlay` and `captions` (`Prefs` keys; the overlay's image stored by file name in `media/`), and `messages`, `message_style`, read by the operator's Messages dialog. Captions are never saved as on: `captions` holds only their look. Parsers in [layers.rs](../../src/layers.rs) fall back to defaults and clamp.
- **Themes** store `id` and `name` in columns and everything else as JSON in `data` (`#[serde(default)]`). A row that fails to parse loads as the default look rather than failing. So a new `Theme` field only needs a default. Trap: it needs no migration either, so the guard misses it: an older version drops the fields it doesn't know when it saves that theme.
- **Media:** imported backgrounds are copied into `media/` beside the library (`name-2.jpg` when taken; `import_media` claims the name with `create_new`, `fs::copy`s to a hidden `.name.import` beside it, a clone on APFS, then renames it over the claim; a source `platform::copies_plainly` refuses, such as a Finder-locked one, and a failed fast copy, are copied byte by byte into the claim instead). The fast copy keeps extended attributes; a quarantined video still plays; themes reference the copy, never the original, stored by its path relative to `media/` and resolved when loaded ([themes](../features/themes.md#model)). Deleting a theme does not delete its file.
- The `media` table records media-bin files the same way (`file` relative to `media/`). `delete_media` deletes a row and its file only when no theme background is that file and no service's `Item::Media` names it; it returns those users instead ([media](../features/media.md#library)).
- `second_bible` (Bible id, empty = none) is the Bible tab's second translation, read and written by the operator, not `Prefs` ([bilingual](../features/bilingual.md#passages)).
- `ui_language` (a code from `i18n::LANGUAGES`, empty or missing = follow the Mac) is read by `i18n::apply` and written by Settings, not `Prefs` ([i18n](i18n.md#choosing-the-language)).
- `listener_locale` (BCP 47 tag, default `en-US`) is read by the operator when listening starts, not `Prefs`; Settings lists only on-device languages ([listener](../features/listener.md#settings)).
- Print page setup keys `print_paper`, `print_margins`, `print_text`, `print_columns` and `print_new_page` are read and written by `Setup` in [print/layout.rs](../../src/operator/print/layout.rs) (not `Prefs`; not `setting("…")` literals), saved when printing ([print](../features/print.md#page-setup)).
- Automatic backup keys `auto_backup` (`on`), `auto_backup_dir` and `auto_backup_keep` are read by `AutoBackup::load` in [settings/library.rs](../../src/settings/library.rs), not `Prefs` ([library-files](../features/library-files.md#automatic-backups)).
- `song_arrangements` holds songs' named orders, cascading with the song. `save_song` rewrites a song's rows from `Song.arrangements` inside a `SAVEPOINT`, not a transaction, so it nests (merges, packages) ([songs](../features/songs.md#named-arrangements)).
- Inbox keys `inbox_dir` (folder; empty or missing = off) and `inbox_seen` (JSON list of imported or dismissed files: name, size, modified ms; newest 500) are read by [inbox.rs](../../src/inbox.rs), not `Prefs` ([packages](../features/packages.md#inbox)).
- `duplicates_dismissed` (JSON list of song id lists marked not duplicates) is read and written by [settings/duplicates.rs](../../src/settings/duplicates.rs), not `Prefs`.
- `Song` is serde (`#[serde(default)]`) because service packages carry it: a new `Song` field needs a default, and travels in packages with no other change.
- `song_usage` is a snapshot (title, author, copyright, CCLI) keyed by song and local date, so editing or deleting the song keeps the history.
- `LIKE` searches escape `%`, `_` and `\` with `like_escape`; reuse it wherever `LIKE` remains (the song title-prefix band).

## Full-text search

- Two FTS5 tables (bundled SQLite has FTS5), each holding its own copy of the text: `songs_fts` and `verses_fts`, verse text with the reference as `UNINDEXED` columns (`verses` has no rowid).
- `songs_fts` stores lyrics through `chords::strip_lyrics`, so `glo[D]ry` is indexed as "glory" ([songs](../features/songs.md#chords)). It has no triggers: SQL can't strip chords, and an SQL `strip_chords` function would make song writes fail on a connection without it (sqlite3, an older build).
- **Trap:** nothing keeps either index in step automatically. Song writes must go through `save_song` / `delete_song` (`add_songs` uses their `write_song` and `write_arrangements` with no savepoint per song: FTS5 writes its index out at each savepoint), which call `index_song` in the same transaction (it binds the indexed fields from the `Song` as written, title trimmed, not `INSERT … SELECT`: that opens a statement savepoint per song); a raw `INSERT`/`UPDATE` of title, alternate title, author, tags, song book number, lyrics or translation (indexed with the lyrics) leaves search stale. Verses and Bibles go through `import_bible` / `delete_bible`; a per-row trigger would scan the index per verse.
- **`verses_fts` rowids run in Bible order within each Bible** (`import_bible` inserts its verses `ORDER BY book, chapter, verse`); `search_verses` reads matches in rowid order and stops at its limit (phrase matches first, then the rest) instead of sorting them all. Anything else that fills `verses_fts` must keep that order.
- User text reaches `MATCH` only through `fts_prefix_query`: each word quoted, `"` doubled, `*` appended, words without a letter or digit dropped. Never pass raw input to `MATCH`.

## Change safely

- New column or table: add `MIGRATE_V<n+1>` (`BEGIN; …; PRAGMA user_version = n+1; COMMIT;`) and `if version < n+1` in `Db::init`, where a new library runs it too, on top of `SCHEMA_V1`, and raise `SCHEMA_VERSION` to n+1 (`a_new_library_has_the_schema_and_preset_themes` fails if you forget; the app would then refuse every library it migrated). Add a test that upgrades an older library in place: open a new one, undo the change by hand (`ALTER TABLE … DROP COLUMN …; PRAGMA user_version = n`), reopen, and check the data.
- Data seeded or rewritten by a migration (like the preset themes with `SCHEMA_V1`) must run in the same transaction as the schema change.
- `in_transaction` wraps several calls in one transaction; inside it, never call a method that opens its own (`add_songs`, `save_service_items`, `import_bible`, `delete_theme`, `merge_songs`…): SQLite refuses a nested `BEGIN`. Every write transaction starts with `write_tx` (`BEGIN IMMEDIATE`): a deferred one that read first fails with "database is locked" when another connection (an import) committed meanwhile; immediate ones wait up to the 5 s busy timeout `tune` sets. `save_song` and `delete_song` use savepoints, so they nest.
- A new `Db` method that changes songs without going through `save_song` or `delete_song` must call `wrote_songs`, or the operator's song list misses the change when Settings makes it ([architecture](architecture.md#flow--state)).
- Tests use `Db::open_in_memory()` (test-only; gives each test its own temp media dir). Keep new queries covered there.
- Stage display keys (`stage_display`, `stage_layout`, `stage_sermon_minutes`) are read by the operator, not `Prefs`; values and defaults in [stage](../features/stage.md#layouts-timers-and-message).
- Dropping or renaming a settings key strands users' saved values; read the old key as a fallback or leave it.
- Restore accepts backups up to the running `schema_version`, so a new migration needs no restore change; never copy the live database file raw, use `vacuum_into`.

# Service packages and the inbox

A `.wbservice` file carries one service with everything it needs, so a worship leader plans at home and the operator imports it in one step. The inbox offers packages and song files that arrive in a shared folder. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md), [architecture.md](../agents/architecture.md).

## Source

| Concern | Source |
|---|---|
| Format, export (`pack`, `Packed::write`), unpack (`read`), import (`Here`, `prepare`, `import_prepared`, `Summary`) | [package.rs](../../src/package.rs) |
| Folder scan, new-file filter, remembered files, the 2-minute check | [inbox.rs](../../src/inbox.rs) (`scan`, `fresh`, `check`, `remember`, `Inbox` global) |
| *Import service…*, *Export service…*, dropped packages, the toolbar Inbox menu | [operator/packages.rs](../../src/operator/packages.rs) |
| Services menu entries, empty-state button | `render_service` in [operator/service.rs](../../src/operator/service.rs) |
| Drop routing (`Dropped::Package`) | `import_dropped` in [operator/commands.rs](../../src/operator/commands.rs) |
| Media-bin files (`PackedMedia`, `import_media_files`) | [package.rs](../../src/package.rs); [media](media.md#services-and-packages) |
| Settings → Library → *Inbox folder* | `inbox_rows` in [settings/library.rs](../../src/settings/library.rs) |
| One transaction, raw item rows, duplicate rule | `in_transaction`, `insert_service_rows`, `song_key` in [db.rs](../../src/db.rs) |

## Format

- A zip made and read by `backup::zip_to`/`unzip` ([zip files](backups.md#zip-files)), files at the top: `manifest.json` (format, app version, export time), `service.json` (`Content`: name, date, start time, items, songs, themes, passages, media; item lengths ride in the item JSON) and `media/` (background and media-bin files, flat, zipped straight from where they are; `Packed::write` keeps the sorted order zipping a folder gave).
- Items are the stored `ServiceItem` JSON, notes and headers included; an `Item::Unknown` row travels as its raw JSON. Songs are `Song` JSON (serde on `Song`, `#[serde(default)]`), so a field added to `Song` with a default travels with no package change.
- Themes: every theme an item's `theme_id` (any kind, read from the JSON so new item fields come along) or a song names; `data` is `Theme` JSON whose image or video path is a file name in `media/` (`media_name` numbers clashes).
- Media: every media-bin file a media item names or a song has as its backing track (id, name, kind as text, how it plays, file name in `media/`, numbered by `media_name` with the backgrounds).
- Passages carry the translation's name, the second translation's name when the item has one (`second`), and the verses of their range or ranges (no start = the whole chapter, no end = one verse), keyed by item index. What older versions do with a passage in parts: [bible](bible.md#passages-in-parts-and-older-versions).
- `FORMAT` is 1. Bump it only for a change an older reader would get wrong; new optional fields need no bump (see tolerance below).
- Named arrangements travel as `Song.arrangements` in the song JSON; a song item's own choices (arrangement name, `theme_id`, `max_lines`) ride along in its JSON, its theme mapped like any other. A reused song keeps this library's arrangements, so an item naming one it lacks plays the default order (*Check service…* says so).
- A song's backing track (`track_id`) is mapped like its theme. A reused song keeps the track it has here, and takes the package's when it has none (`fill_song_track`). An older version drops the track and says the package is newer.

## Import

- **Off the main thread:** `read` unpacks into a temp folder (deleted with the `Package`, which `import_package` drops in the background), and `prepare` does the file work against `Here` (themes, media bin and media folder read on the main thread first): byte comparisons, copies into `media/`, probing. `import_prepared` then runs on the main thread in **one transaction** (`Db::in_transaction`), writing rows only, after checking the library's themes and media bin, as stored (`Db::themes_and_media_stored`: never the resolved paths, which change when the import's own copy is the file a gone path falls back to), still equal `prepare`'s `Here`: if not (another package imported meanwhile, a theme edited, a file deleted), it returns None and `import_package` prepares again, so packages imported together end as if imported one after another. After 5 tries it stops with a `t!` message. A `Prepared` dropped unsaved, or a failed import, deletes its copies. `import` (both on one thread) is test-only. Inside it, never call a `Db` method that opens its own transaction (`add_songs`, `save_service_items`, `import_bible`): SQLite refuses a nested `BEGIN`. Items are written raw with `insert_service_rows`.
- Songs: `song_key` (title and lyrics, case and outer spaces ignored, the Library import's rule) reuses a song here (`Db::song_keys`), else adds it. A reused song keeps this library's version. With several here, the last in the song list's order wins: by title compared as `COLLATE NOCASE` (ASCII case folded, so "Élan" comes before "élan"), then the newest; usually the newest copy.
- Themes: a theme with the same name, or an earlier import's "<name> (imported)" / "(imported 2)"…, that looks the same (settings equal, background file with the same bytes) is reused; else it is added under the first of those names not taken. New themes' files go through `db::import_media` (never overwrites); copies are removed if the import fails.
- Media files: one here with the same name, kind and bytes is reused; else the file is copied (`import_media`) and probed again for length and pages (never the package's word), and recorded with the package's volume (a file reused here keeps this library's); a copy that fails the probe is deleted and counted as skipped. An unknown kind or a file missing from the package is skipped and counted.
- Ids are mapped: `song_id` (0 when the song isn't in the package: listed as deleted), any `theme_id` (null when unknown), a media item's `ids` (0 when not in the package), `bible_id` to the installed translation with the same name, `second_bible_id` likewise (dropped when not installed). Without one, the passage becomes a custom slide (title "<label> (<translation>)", one verse per slide, the Bible theme), counted in the summary. A passage unavailable at export gets `bible_id` 0.
- The service gets the caller's name, made unique with `service::unique_name` ("(2)"), and the package's date when it is `yyyy-mm-dd` and start time when under 24 hours; an item length outside 1–999 minutes is dropped. It opens on the Service tab with nothing loaded: the output never changes.
- The notification (`Summary::message`) counts songs added/reused, themes, media files (backgrounds and media bin), converted passages and unreadable parts; it is a warning when something needs a look.

## Untrusted input

- `manifest.json` ≤ 64 KB, `service.json` ≤ 32 MB, read through `take`; serde rejects bad JSON. A song without a title, a theme that doesn't parse or an item without a `kind` is skipped and counted.
- `unzip` refuses the whole package for an absolute, backslash or `..` name, a part that is a drive on Windows (anywhere in the name; a legal file name elsewhere), a link, more than `MAX_ENTRIES` (10,000) entries or more than `MAX_UNPACKED` (64 GB, a service with several long videos) unpacked, declared or written ([zip files](backups.md#zip-files)).
- Every file is still reached through `inside`: the relative path must be plain names only, and its canonical path must stay in the (canonical) temp folder. A theme path like `../x` fails the whole import, which rolls back.
- A newer `format`, fields this version doesn't know (`unknown_fields`, top level of manifest, service, songs and themes) or an unknown item kind set `Summary.newer`: the import continues and the notice says so.

## Inbox

- `inbox_dir` (empty or missing = off) and `inbox_seen` keys: [data.md](../agents/data.md#current-contracts). Off by default; Settings → Library → *Inbox folder* (*Choose…*, *Turn off*) calls `inbox::changed`.
- The scan opens no file whose extension names a song format, and sniffs any other file for an SQLite header once per run while its size and modification time stay (`databases::kind_of_file`), so the 2-minute check is a listing and a stat per file.
- `inbox::start` (from the operator window's build closure) checks 1 s after launch, then every 2 minutes; *Check inbox* in the menu checks now. The scan runs on a background thread, so a slow sync folder never blocks.
- Offered: `.wbservice` files and the song files `songimport::expand` takes from a folder (what Settings → Library → Import reads), directly in the folder, hidden files skipped, newest first. `fresh` drops files whose name, size and modification time (ms) are remembered.
- Import (a package through `import_package`, remembered once imported; a song file through `settings::import_song_files`, remembered at once) or Dismiss remembers the file in `inbox_seen` (JSON, the newest 500). A file saved again with a new size or time is offered again.
- **The app never deletes, moves or writes files in the inbox folder.** A missing or unreadable folder is logged and shown once per run (again after the setting changes).
- The menu is rendered from the `Inbox` global; a check redraws the operator window (`window.refresh()`) only when whether a folder is set or the files offered changed (`Inbox.drawn`). It shows only while a folder is set, with a kit `Badge` counting new files.

## Starter pack

The samples for a first run: the King James Version, 17 hymns and the service "Sample service", embedded from [assets/starter/](../../assets/starter/) by [samples.rs](../../src/samples.rs) (about 1.3 MB of the app). *Try a sample service* (the welcome) and Settings → Library → *Samples* (*Add*, *Remove*) dispatch `AddSamples`/`RemoveSamples`, handled in [operator/samples.rs](../../src/operator/samples.rs); *Add the included Bible* (an empty Bible tab) adds only the Bible.

- **Files:** `kjv.xml.gz` is gzipped Zefania XML for `bible::parse_bible`. `sample.wbservice` holds the hymns, tagged "Sample", and the service, which uses two of them and John 3:16–17. `hymns/*.txt` are the hymns' source, with the book and scan each was copied from (kept in the song's notes).
- Never edit the first two by hand: change a hymn file and run [scripts/starter.py](../../scripts/starter.py) (its docstring has the commands and the hymn format). It downloads nothing and the same input gives the same bytes (on one Python version). Commit a new `kjv.xml.gz` only when its text changed: each version adds 1.3 MB to the git history.
- **`samples::add`** runs on a background thread with its own `Db`. First the Bible, under the name in its file ("King James Version"), or the passage becomes a custom slide; one of that name stays as it is (`add_bible`, which looks in its own transaction; `import_bible` would replace it). The rest is one transaction: a hymn `song_key` finds here is used as it is and not noted as a sample; one deleted before comes back under its old id (`deleted_copy`, `put_back`), so no copy waits in *Recently deleted*; the service goes in through `import_plain`, under a free name, unless the one added before is still there.
- **The record:** the setting `samples` keeps what was added, whole: the songs, and the service's name and items. **`samples::remove` takes only what still equals it** (not `songs.changed`, which every save sets, an import's too): a hymn no service uses, with no track and no open edits; the service if its name, items, date and start time are as added and no edit of one of its items is open. Hymns go through `delete_song` (30 days in *Recently deleted*); the Bible stays. What is kept stays in the record, so adding again makes no second copy of an edited hymn.
- **Traps:** service ids are used again, so `drop_service` calls `forget_service`; `merge_songs` calls `keep_song` (the merged song is the church's). A `Song` or `ServiceItem` field added later compares by its serde default. Showing a hymn doesn't count as using it: *Remove* takes it, and its usage history stays.
- Nothing is loaded, cued or shown by adding, and no output opens. The sample service opens on the Service tab, except while a slide is up, an editor or dialog is open, or a name or search is being typed: then the tab, the keyboard and the open service stay (with none open, the sample service opens behind). *Remove* leaves the words on screen.
- The credits are in [NOTICES.md](../../NOTICES.md), the Crown's rights in the United Kingdom among them; `samples::bible_rights` is the line beside the buttons that add the Bible. Every package carries that file ([release](../release.md)).

## Tests and verification

- `package.rs` tests: prepared on another thread, dropped unsaved (copies gone), a reused file deleted or a theme edited before saving (prepared again, copies gone), three packages prepared together equal to one by one, a gone theme background that the import's own copy brings back (imported first time), a file failing its probe leaving no copy; media items' files (reused, copied, ids mapped, a path out of the package refused); round trip between two in-memory libraries (songs reused and added with all fields, themes reused/added/renamed, media copied, passages kept and converted, headers, notes, unknown items, a second import adding nothing), "(imported 2)" naming, the exact entry list and stored/deflated choice (a clashing name numbered, a file gone by export time left out), a newer-format package with unknown fields and kinds, crafted packages with `../` and absolute theme paths and a link in the zip (refused, nothing added), `inside` refusing a link out (Unix only), a package made by ditto (names, bytes, layout, Mac metadata skipped), non-packages.
- `samples.rs` tests: the samples in, again, out and in again (no duplicates, no kept copies); what the church had, changed, renamed, merged or uses elsewhere stays; a reused service id. `qa.py e2e`: `samples`, `samples_kept`.
- `inbox.rs` tests: `fresh` over a listing and the remembered set, the 500 limit, `scan` on a temp folder (subfolders, hidden and non-song files left out, nothing changed).
- Not run in the app: the save panel and file picker, the services menu entries, dropping a package, the Inbox menu and badge, the 2-minute check, the Settings row and the warning.

# Architecture

Read when: startup, windows, app-wide state, how a change reaches the output, logging. Related: [data.md](data.md), [rendering.md](rendering.md), [ui.md](ui.md).

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| Startup | [main.rs](../../src/main.rs) | Library path, `diag::init`, claim the one running copy, staged restore swap, open `Db`, load `Prefs`, set the `Library` global, keys, menus, operator window |
| Shared state | [library.rs](../../src/library.rs) | `Library` global (`Rc<Db>` + `Entity<Prefs>`); `Prefs` = themes and app-wide settings |
| Storage | [db.rs](../../src/db.rs) | Everything persistent; see [data.md](data.md) |
| What is on screen | [output.rs](../../src/output.rs) | `Live` entity, `OutputView` (projector window), shared slide renderer |
| Operator window | [operator/mod.rs](../../src/operator/mod.rs) | Library panels, slide list, cue/live control, previews; output windows in [output_window.rs](../../src/operator/output_window.rs) |
| Settings window | [settings/mod.rs](../../src/settings/mod.rs) | General options, song usage export, Library page ([library-files](../features/library-files.md)), theme editor page |
| Diagnostics | [diag.rs](../../src/diag.rs) | Panic hook and `log` backend writing local files |
| Operating system | [platform/](../../src/platform/mod.rs) | The only code that calls the OS: dates, times, locale, window tweaks, PDF pages, relaunch ([platform](platform.md)) |
| QA channel | [qa.rs](../../src/qa.rs) | Off unless `WORSHIP_BADI_QA` names a folder: a test driver's command lines in, the app's state out ([driver](../../.agents/skills/quality/E2E.md)) |
| Command URLs | [command_url.rs](../../src/command_url.rs), `on_open_urls` and `claim_instance` in [main.rs](../../src/main.rs) | `worshipbadi://` URLs from macOS, a launch argument, or a later launch on Windows or Linux, parsed and run by the operator ([operator-access](../features/operator-access.md)) |
| Phones and screens | [remote/](../../src/remote/mod.rs), [operator/remote.rs](../../src/operator/remote.rs) | Optional local-network server on a thread of its own, started and stopped by the operator from `Prefs`; the only network code ([remote](../features/remote.md)) |

## Flow / state

1. `main` resolves the library: `WORSHIP_BADI_DB` if set, else `<local data dir>/worship-badi/library.db` (`dirs::data_local_dir`: `~/Library/Application Support/…` on macOS, Local AppData on Windows, `~/.local/share` on Linux).
2. `diag::init` runs first, so even a failed `Db::open` is logged.
3. `platform::claim_instance` makes this process the library's one running copy, or hands its `worshipbadi://` arguments to the copy already running and `main` returns: two processes never open one library ([platform](platform.md#current-contracts)).
4. `backup::apply_staged` swaps in a restore staged from Settings, **before** `Db::open`: nothing may open the library earlier, or a stale `-wal` could corrupt the restored file ([backups](../features/backups.md#backup-and-restore)). Then `backup::open_library` (`Db::open`, after a [copy](../features/backups.md#copy-before-an-update) of a library it is about to migrate) and `Prefs::load`: if either fails, `show_startup_error` runs the app with only a small window in place of the operator: the reason in the system's language (a newer library's own sentence for `db::NewerLibrary`, else the folder and the English error), the `backups/` folder when there is one, and Quit. Closing it quits; a later launch brings it forward.
5. `Library` is set as a GPUI global **before any window opens**; every window and `settings::apply_appearance` read it. `i18n::apply` then picks the interface language and sets the menu bar ([i18n](i18n.md#choosing-the-language)). The operator window's build closure, once it has the operator, starts automatic backups (`settings::start_auto_backups`, first check 10 s later; [backups](../features/backups.md#automatic-backups)) and the inbox check (`inbox::start`, 1 s later, then every 2 minutes; [packages](../features/packages.md#inbox)).
6. The operator owns one `Entity<Live>`. Showing a slide replaces it and notifies; the operator passes it through each output's look into that output window's own `Live`, which redraws ([outputs](../features/outputs.md)).
7. `worshipbadi://` URLs: the launch's own arguments, `on_open_urls` (macOS, registered before `run`) and later launches (Windows and Linux, through `claim_instance`) all go down one channel; a task drains it into `Operator::open_url` once the operator window has opened, and an empty list activates the window. Only the bundled macOS app and the Windows installer register the scheme (Linux: not yet).
8. **QA channel:** `qa::from_env()` runs first in `main`; with a channel, `Qa::start` starts it in the operator window's build closure and its lines go through `Operator::run_command`, as URLs do. A driven app never asks for the keyboard (`qa::behind`: no `cx.activate(true)` at launch, no `give_back_focus`) unless `WORSHIP_BADI_QA_FRONT` is set, and starts no automatic backups (the line `auto_backup` runs one check): its library may be a copy of a real one. Unset, nothing runs. The state comes from `Operator::qa_state`; a new field goes in `qa::State`, the table at the top of `qa.rs` and `state_keys_are_the_protocol`, since the driver reads those names. `qa::render(name, cx)` at the top of a view's render (the operator, its panes, the stage view, the remote feed's refresh) counts it for the `bench` metrics: one thread-local check with the channel off.
9. Settings and theme edits: save to the `Db` first, then update the `Prefs` entity and `cx.notify()`. The operator observes `Prefs` and restyles the loaded item and the live slide in place. It reloads the song list only when `Db::song_writes` moved (any `save_song`, `delete_song` or `delete_theme`, from any window), which is how a song import or a duplicate merge from Settings reaches it; a slider tick does not. A slider or colour drag updates `Prefs` at once but holds its `Db` write (`settings::hold`) until release, a 300 ms pause, the Settings window closing or quit (`write_held`; a failed write stays held for the next).

## Current contracts

- Single-threaded UI: `Db` is a plain `rusqlite::Connection` behind `Rc`, used on the main thread only. Do not move it to background tasks without changing that. Work too slow for the main thread opens its own connection to `Db::file` in the background instead (WAL lets it read beside `Db`): automatic and manual backups do (`Snapshot::take_file`), as do the song and song-usage exports and *Find duplicates* (`Db::open_read_only`), the Bible and song-file imports (`Db::open`, a writer: then `wrote_songs` on the main `Db`), and the phone remote's searches keep one, `Db::open_read_only` (`query_only`, no migrations), on the server's side ([remote](../features/remote-tabs.md#bible-and-songs-tabs)). With no file (in memory) there is none: such work runs on the main thread.
- **Closing the operator window quits** (macOS and Windows): the `Operator` entity's `on_release` calls `cx.quit()`, which closes every output, stage and Settings window. So nothing outside the operator window may hold a strong `Entity<Operator>`: `main`'s URL task and the stage hold a `WeakEntity`. A strong one kept a covered projector up with no window to close it from. Closing any other window never quits.
- Output windows are created and dropped by the operator (`toggle_output`, `sync_output` when a display comes or goes, `outputs_changed` after Settings → Outputs), one per enabled output. The stage display window likewise (`sync_stage`); it only reads operator state ([stage](../features/stage.md)). So does the local-network server (`sync_remote`): its `remote` thread never touches GPUI or the main thread's `Db` (only its own read-only connection); the main thread hands it JSON strings ([remote](../features/remote.md)). The Settings window is a singleton tracked by the `SettingsWindow` global.
- Errors the operator should see go through the window's `report` helper (logs, then shows a notification). Errors with no user action (e.g. recording song usage) are `log::error!` only.

## Diagnostics

- Panics append a backtrace, app version and OS version (`platform::os_version`) to `crash.log`. Release binaries have no symbol names: the entry records the build, CPU and `diag::init`'s address, and `scripts/symbolicate.sh` names the frames from the build's debug file ([release](../release.md#crash-logs)); `log::error!` (from the app and GPUI) appends to `errors.log`. Both live beside the library file. One report is left out, in debug builds only: GPUI's that Direct3D's debug layer is missing (`diag::no_debug_layer`), which every launch of a debug build made on a Windows PC without *Graphics Tools*.
- A log over 1 MB at startup is renamed to `.log.old`. Only `Error` level is recorded.
- Nothing is uploaded and the app never connects out. Keep it that way ([AGENTS.md](../../AGENTS.md)). Its only network use is the optional local-network server, off by default, which only accepts connections; network code stays in `src/remote/`, which a guard test enforces ([remote](../features/remote.md)). `qa.py check` fails when an HTTP/TLS crate would be built for macOS, Windows or Linux; today such crates are in `Cargo.lock` only for wasm32, through `gpui-kit-assets`. The QA channel reads and writes local files only.
- **Speech:** the Sermon Listener's recognizer is on-device only (`requiresOnDeviceRecognition`; a language without an on-device model is refused, never sent to a server) and keeps audio and transcripts in memory only, never in logs or files ([listener](../features/listener.md#privacy-contracts)).

## Change safely

- A new app-wide preference: add it to `Prefs` and `Prefs::load` (with its default), save it with `Db::set_setting`, then update `Prefs`; never read the setting directly from a window that `Prefs` already covers.
- A per-window preference (e.g. slide view, output display) stays a plain setting read where it is used.
- Keep `diag::init` before anything that can fail.

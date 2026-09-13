# L01 settings and process contracts

Originally implemented in app version 0.1.0, with [Effect/theme integration in 0.3.0](editor-workflows.md). Song contracts are now implemented in [L02](songs.md); presentation remains planned.

## Data flow

The operator uses TanStack Router with memory history, Form for the library-name input, and Query for the initial asynchronous read. Query uses `networkMode: always` because IPC works offline. A per-form save controller owns drafts, the 300 ms debounce, serialized writes, and save feedback. Query refetches do not overwrite the mounted draft.

The sandboxed preload exposes only `window.settings`. Main validates the registered operator webContents ID, top-level frame, and exact application URL before accepting read/update/close responses. A database utility process owns the only application SQLite connection. The shared domain/contracts packages contain no Electron or database imports.

## Public interfaces

- `LibrarySettings = { libraryId: string; name: string }`; the library ID is generated once and persists through renames.
- `SettingsRepository.read()` and `updateLibraryName({ name })` return committed `LibrarySettings`; local repository errors throw inside the utility and become typed IPC failures.
- `SettingsBridge.read()` and `updateLibraryName({ name })` return `Promise<Result<LibrarySettings>>`.
- `Result<T>` is `{ ok: true; value: T }` or `{ ok: false; error: { code; message } }`. Codes: `VALIDATION`, `STORAGE`, `UNAUTHORIZED`, `UNAVAILABLE`.
- Payload validation accepts exactly one string property, `name`, trims surrounding whitespace, and rejects blank names and additional properties. There is no product-imposed name-length limit in L01.
- `onCloseRequested(callback)` returns an unsubscribe function. Zod validates requests/responses; the callback receives a main-generated request ID; `completeClose({ requestId, saved })` replies to that request. A stale or unauthorized response cannot close the window.
- IPC channels are `settings:read`, `settings:update-library-name`, `settings:close-requested`, and `settings:close-complete`. Argument and result definitions live in `@worship-badi/contracts`.

Main-to-utility messages carry a monotonic request ID and a named settings or song command. Requests time out after 15 seconds; utility exit rejects outstanding requests. Subsequent requests reconnect. Database errors preserve the operator draft and never report Saved.

## Save and close semantics

Writes serialize, and an older acknowledgement cannot mark newer text Saved or replace it. Failed/uncertain writes invalidate the controller's last-known committed name: retry must send a write even when the user returns to that former name.

Normal close requests freeze the field, drain pending changes, and close only after success. Failed saves restore editing. If the renderer cannot answer within 20 seconds, main keeps the app open and displays a message. Before the form mounts there is no draft to flush. Forced termination can lose an unsaved draft; durable draft recovery belongs to a later milestone.

## Persistence and migrations

The database lives under the selected profile. Schema version 1 creates `libraries(id TEXT PRIMARY KEY, name TEXT NOT NULL)`. L01 creates one row named My Library. Drizzle reads and updates that row, with related operations inside a SQLite transaction. WAL, foreign keys, and a 3-second busy timeout are enabled.

Migration files are versioned, contiguous SQL files in the local database package, copied into packaged resources. Startup refuses unknown newer schema versions before changing journal mode. Existing databases get a SQLite-aware backup, including WAL data, before pending migrations run in one transaction. Failed migrations roll back and leave the original data and backup available. Backups are retained; there is no automatic restore or backup-management UI in L01.

## Build and security

electron-vite bundles portable workspace code and Drizzle into the relevant entrypoints; better-sqlite3 remains external and is rebuilt for Electron ABI 149. electron-builder includes its native module outside ASAR and copies migrations to resources.

The packaged renderer CSP allows same-package scripts/styles and forbids network connections. Development allows the local Vite connection and uses a nonce for its injected scripts/styles. Unexpected navigation, new windows, webviews, and permission requests are blocked. The app requires no login, credentials, or network fetches.

Verified dependency metadata on 2026-09-13: Electron 44.3.0, electron-vite 5.0.0, electron-builder 26.15.3, Vite 7.3.6, React plugin 5.2.0, React 19.3.0, TypeScript 7.0.2, Drizzle 0.45.2, better-sqlite3 13.0.3. Exact remaining versions are in the manifests and `bun.lock`. Vite 8 and React plugin 6 were excluded because electron-vite 5 declares Vite compatibility only through major 7.

Sources checked: [electron-vite](https://electron-vite.org/guide/), [Electron utility processes](https://www.electronjs.org/docs/latest/api/utility-process), [Electron security](https://www.electronjs.org/docs/latest/tutorial/security), [Drizzle SQLite](https://orm.drizzle.team/docs/sqlite/get-started-sqlite), [Vite CSP nonce](https://vite.dev/config/shared-options.html#html-cspnonce), package registry metadata and installed Ultracite configuration exports.

# Internal library and close contracts

The app supports one local library. Its former rename screen, /settings route and renderer rename operation have been removed. No database migration or data deletion is required: existing library IDs, stored names and songs remain intact for future Bible support.

## Renderer boundary

The legacy-named `window.settings` bridge is internal infrastructure:

- `read() → Promise<Result<LibrarySettings>>` provides the library ID used when creating songs.
- `onCloseRequested(callback)` registers a main-generated close request and returns an unsubscribe function.
- `completeClose({ requestId, saved })` acknowledges the matching request after the song editor flushes.

There is no renderer rename method or main-process rename handler. Zod validates payloads/results. Main checks the registered operator, top-level frame and application URL. Unauthorized windows cannot read the library or acknowledge a close.

## Storage and compatibility

`LibrarySettings = { libraryId: string; name: string }` remains compatible with saved data. The stored name is legacy metadata, not a user-facing setting. The local repository retains its metadata update helper for historical native storage tests; it is not exposed through the renderer.

The library row, SQLite-aware backups, WAL configuration, schema migration protection and one-connection utility process remain unchanged. See [current editor and Effect contracts](editor-workflows.md) for resource lifetimes and save recovery. Appearance stays in the separate per-profile preferences file.

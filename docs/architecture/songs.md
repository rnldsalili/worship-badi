# L02 songs and editing

Implemented in application version 0.2.0. L03 preview and audience output remain planned.

## Domain and storage

A Song has an opaque ID, library ID, title, integer revision, and ordered named sections. Each section has its own ID and an ordered list of slides with IDs and plain text. Sections and slides are ordered by array position; IDs remain stable when moving them.

Migration 002 adds a library-scoped songs table. Each row stores title, revision, ordered section/slide JSON, and normalized searchable text. A whole-song save is one SQLite transaction. Version 1 profiles receive a SQLite-aware backup before upgrading to version 2; their library names and IDs remain intact. An older L01 app refuses the newer schema rather than rewriting it.

Drizzle/better-sqlite3 remains inside the existing database utility process. No renderer or main-process database connection was added. No dependencies were added or upgraded.

## IPC

The narrow `window.songs` bridge exposes:

- `list({ query }) → Result<SongSummary[]>`: ID, title, revision, and slide count, ordered by title then ID.
- `get({ id }) → Result<Song>`: returns NOT_FOUND if the song is absent from the active library.
- `save({ song, expectedRevision }) → Result<Song>`: revision 0 creates a new song; existing songs require their exact current revision. A committed save increments the revision.

Channels are `songs:list`, `songs:get`, and `songs:save`. Main validates the operator window, main frame, exact application URL, and payload before forwarding named commands to the utility. Invalid senders receive UNAUTHORIZED before payload validation. Library IDs must match the active local library.

STALE_REVISION prevents overwriting another committed version. VALIDATION rejects malformed structures, unknown properties, blank titles/section names, duplicate section/slide IDs, and inconsistent revisions. Database/process failures use the existing STORAGE/UNAVAILABLE result codes.

## Editing and save recovery

The app starts on Songs with a searchable list on the left and the selected song editor on the right. The header and independently scrolling panes keep navigation accessible. Library settings remains available in the header. Narrow windows retain the split layout with a smaller list.

New song creates Untitled song with a Verse 1 section and one empty slide. Titles, section names and slide text can be edited; Add section, Add slide, and labelled move buttons preserve explicit order. Whole-song deletion, section/slide removal and lyric import are not implemented in L02.

A per-mounted-song controller owns the draft and 300 ms autosave debounce. TanStack Form manages the title field and form submission; section and slide inputs update the controller's ordered draft. Saves serialize and use the last committed revision. Query caches update only after commit, and background reads do not replace a mounted draft. Save feedback distinguishes Saving, Saved and Not saved.

Navigation between songs or routes and normal close flush the current editor first. Controls lock during that transition. A failed save retains the complete draft and keeps the current editor open. Retry resends the draft. A lost acknowledgement is reconciled against persisted content and revision before proceeding; content equality ignores object-property ordering.

If a different persisted version exists, the draft remains visible with **Save as new song**. This creates a new ID with the local content and preserves the other version. Reverting text to its former value does not bypass an unresolved conflict. There is no forced overwrite action.

## Search and limits

Title and lyric text use Unicode NFKC normalization and lowercase matching. Search is literal substring matching; `%` and `_` are not SQL wildcards. It runs in the utility process, not the renderer. Search queries have distinct TanStack Query keys, and abandoned requests check the abort signal before and after IPC; an old result cannot replace the active query. IPC computation itself is not cancelled.

Payload bounds protect local processing: IDs use 1–128 ASCII word/hyphen characters; title up to 500 characters; section name up to 200; 200 sections; 1,000 total slides; 256,000 total lyric UTF-16 code units; query up to 1,000 characters. At least one section and one slide per section are required. Empty slide text is valid. Title/section surrounding whitespace is trimmed; lyric whitespace and Unicode text are preserved. UI controls enforce field and structural limits; oversized aggregate lyrics remain an editable unsaved draft.

Search scans normalized text rather than using FTS. Large-library performance qualification remains future work. No network or login is required.

## Verification

See [L02 verification](../testing/l02-verification.md) for fixtures, automated checks, packaged execution, and remaining platform limitations.

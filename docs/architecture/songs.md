# L02 songs and editing

Implemented in 0.2.0 and revised by [E01 in version 0.3.0](editor-workflows.md). L03 preview and audience output remain planned.

## Domain and storage

A Song has an opaque ID, library ID, title, integer revision, and ordered named sections. Each section has its own ID and an ordered list of slides with IDs and plain text. Sections and slides are ordered by array position; IDs remain stable when moving them.

Migration 002 adds a library-scoped songs table. Each row now also stores authoritative lyric source and an optional line limit; derived sections/slides and search text are compiled in the same transaction. A whole-song save is one SQLite transaction. Older profiles receive a SQLite-aware backup before upgrading to version 3; their library names and IDs remain intact. An older L01 app refuses the newer schema rather than rewriting it.

Drizzle/better-sqlite3 remains inside the existing database utility process. No renderer or main-process database connection was added. No dependencies were added or upgraded.

## IPC

The narrow `window.songs` bridge exposes:

- `list({ query }) → Result<SongSummary[]>`: ID, title, revision, and slide count, ordered by title then ID.
- `get({ id }) → Result<Song>`: returns NOT_FOUND if the song is absent from the active library.
- `save({ song, expectedRevision }) → Result<Song>`: revision 0 creates a new song; existing songs require their exact current revision. A committed save increments the revision.

Channels are `songs:list`, `songs:get`, and `songs:save`. Main validates the operator window, main frame, exact application URL, and payload before forwarding named commands to the utility. Invalid senders receive UNAUTHORIZED before payload validation. Library IDs must match the active local library.

STALE_REVISION prevents overwriting another committed version. VALIDATION rejects malformed structures, unknown properties, blank titles/section names, duplicate section/slide IDs, and inconsistent revisions. Database/process failures use the existing STORAGE/UNAVAILABLE result codes.

## Editing and save recovery

The app starts on Songs with a searchable list on the left and the selected song editor on the right. The header and independently scrolling panes keep navigation accessible. Library identity remains internal; the former rename screen and its navigation have been removed. Narrow windows retain the split layout with a smaller list.

New song creates Untitled song with a [Verse 1] source heading and four lines per slide. A single textbox replaces the former individual slide inputs. Standalone section headings and -- separators define structure; the line limit is optional. A read-only breakdown shows derived slides. Editing source rearranges or removes content.

Scoped Effect workflows preserve the 300 ms debounce, serialized saves, committed revisions, uncertain-write reconciliation, and draft retention. Query caches update after commit. Navigation and normal close flush first; failed writes keep the editor open. Conflicts can still be saved as a new song. See [the complete current contract](editor-workflows.md).

## Search and limits

Title and lyric text use Unicode NFKC normalization and lowercase matching. Search is literal substring matching; `%` and `_` are not SQL wildcards. It runs in the utility process, not the renderer. Search queries have distinct TanStack Query keys, and abandoned requests check the abort signal before and after IPC; an old result cannot replace the active query. Effect cancels abandoned waits and cleans up callbacks; interruption does not undo a committed database transaction.

Payload bounds protect local processing: IDs use 1–128 ASCII word/hyphen characters; title up to 500 characters; section name up to 200; 200 sections; 1,000 total slides; 256,000 total lyric UTF-16 code units; query up to 1,000 characters. At least one section and one slide per section are required. Empty slide text is valid. Title/section surrounding whitespace is trimmed; lyric whitespace and Unicode text are preserved. UI controls enforce field and structural limits; oversized aggregate lyrics remain an editable unsaved draft.

Search scans normalized text rather than using FTS. Large-library performance qualification remains future work. No network or login is required.

## Verification

See [current verification](../testing/editor-refinement-verification.md) for fixtures, automated checks, packaged execution, and remaining platform limitations.

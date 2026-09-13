# Text editor, appearance, and Effect workflows

Implemented in version 0.3.0 as E01, the approved refinement between L02 and L03. This supersedes L02's individual slide-input UI. Preview and live presentation remain unimplemented.

## Lyric source and derived content

Song now stores `lyricsSource: string` and `linesPerSlide: number | null`, alongside its existing ordered sections/slides. Raw source is authoritative; the database recompiles it with the shared portable domain compiler on every save. The renderer's derived slide text is never trusted. A transaction commits source, line limit, compiled sections/slides, normalized search text, and the incremented revision together.

The editor preserves the exact raw source after saves. Title and section-name normalization does not rewrite the textbox. Source is included in conflict/content identity; object property order and generated IDs are not. This preserves lost-acknowledgement reconciliation and conflict-copy behavior.

Grammar:

- A standalone `[Section name]` starts a section. Names can repeat; written order is authoritative. Pre-heading text belongs to Verse 1.
- A standalone `--`, with optional surrounding whitespace, forces a new slide.
- New songs default to four entered lines per slide. Users can disable automatic splitting or choose 1–20. Each explicit block is split independently; automatic splitting never crosses section/manual boundaries.
- Blank lines remain and count. A final newline represents an entered blank line; it can produce an empty final slide at a line-limit boundary. Textbox visual wrapping does not count.
- Prefix a reserved lyric line with a backslash to treat it literally: `\--` or `\[Chorus]`. Double a leading backslash. Other backslashes remain literal.
- Empty sections and explicit empty slides are supported. Empty section names such as `[]` are invalid. Incomplete/unmatched bracket lines remain ordinary lyric text until they form a heading.
- Migration uses JSON-quoted heading names for legacy names containing newlines or beginning with a quote, for example `["Verse\ncustom"]`. This syntax is also understood by the parser.
- Original newline sequences in lyric content are preserved, including CRLF. The structural newline immediately before a heading/separator belongs to that marker; additional blank lines remain lyric content.

Unchanged sections are matched before edited sections so inserting a repeated heading cannot take their IDs. Matching slide text retains IDs. New content receives new IDs. Derived content retains the existing 200-section/1,000-slide/256,000-lyric-character limits; raw source allows 512,000 UTF-16 code units to accommodate headings and escaping. Title and section-name limits remain 500 and 200.

## Schema 3 migration

Migration 003 adds source and nullable line-limit columns, then serializes existing sections and explicit slide boundaries within the same migration transaction. It escapes literal markers and preserves all IDs, lyric text, section order, revisions, and library metadata. Legacy songs have automatic splitting Off. Serialization uses CRLF for structural delimiters so a legacy trailing carriage return cannot merge into and be consumed by a separator. Migration never increments content revisions.

The existing SQLite-aware backup runs before pending migrations. Invalid legacy structures abort and roll back the whole migration, including schema changes. Older app versions refuse the newer schema. Keep backups; downgrading by editing `user_version` is unsupported.

## Zod validation

Zod 4.6.4 is pinned. Portable domain schemas define inferred Song, section, slide, summary, settings and theme types. Strict contract schemas validate internal library/song requests and responses, appearance updates, close acknowledgements, database command/reply envelopes, and shutdown messages.

Main still authorizes the registered operator webContents, top-level frame and exact application URL before accepting payloads. Authorization is separate from validation. Preload validates responses by operation; malformed or mismatched payloads cannot become successful application records. No Effect objects, filesystem access or generic IPC methods are exposed to renderers.

## Effect lifetimes

Effect 4.0.0-rc.115 is pinned deliberately under the user's `effect@rc` requirement. The app retains React and TanStack Router/Query/Form. Process/workflow runtimes own scopes; editor disposal, search cancellation and process shutdown interrupt their fibers and run resource finalizers.

- Main: Effect callback workflows correlate request IDs and validate replies. Request timeout removes its pending callback, terminates the affected utility, and waits for exit before replacement. Normal disposal first requests graceful utility shutdown, with a one-second termination fallback.
- Utility: an Effect semaphore serializes commands. SQLite acquisition/release belongs to its runtime scope; native database work remains entirely in the utility process. Graceful shutdown disposes the scope before process exit.
- Renderer: scoped Effect sleeps replace autosave timers; Effect generators sequence saves with committed revisions. Promise-returning methods remain adapters for React and IPC. Scoped close subscriptions and Effect finalizers manage save-before-navigation and unlock controls after failures. Query abort signals interrupt waiting workflows and detach callbacks.
- Cancelling a wait never proves that a SQLite transaction did not commit. An uncertain write still reconciles by persisted source/content and revision. Failed drafts and conflict copies remain supported.

Existing native SQLite repository entrypoints remain available for tests. The production utility acquires them through an Effect resource. Effect uses Electron's Node runtime and ordinary Node APIs; Bun remains development tooling.

## Appearance

Light is the default regardless of OS appearance. A header toggle saves `{ theme: "light" | "dark" }` in the selected profile's `preferences.json`, separately from portable library records. Writes serialize and use a temporary file plus atomic rename. Failed writes leave the current theme/draft intact and show a retryable message.

Main loads the preference before constructing the window, sets native theme/window background, and passes the validated initial theme to preload. The renderer applies it before mounting React and signals readiness after a rendering frame. Main reveals only the authorized ready window. Missing/unreadable/invalid preferences fall back to light without rewriting the file during startup.

Semantic CSS variables cover both palettes, fields, text, errors, focus, selection, disabled controls and scrollbars. The original split library/editor layout remains; individual slide editing/reordering controls are replaced by the single textbox and read-only breakdown.

## Dependency evidence

Registry metadata was verified before installation. Effect's [v4 installation guide](https://effect.website/docs/v4/getting-started/installation) specifies the `rc` tag and supports the installed TypeScript/Node baseline. Zod's [schema documentation](https://zod.dev/api) and the installed RC type declarations informed the implementation. Exact versions are committed in manifests and `bun.lock`.

See [E01 verification](../testing/editor-refinement-verification.md) for commands, fixtures, and platform limitations.

## Single-library simplification

The library-name form, /settings route, header navigation and renderer rename operation have been removed. Existing library rows and IDs remain unchanged. The internal settings.read bridge still supplies the library ID; its close-request/acknowledgement methods continue to protect song drafts. Song-to-song navigation replaces the removed route in regression checks.

## Compact desktop layout

The header is 44px; the song sidebar is 224px (196px below 760px), and controls are 28–30px. Title and save status share a row. At 1100px, the read-only breakdown becomes a 240px independently scrolling pane beside the full-height lyrics editor. Below that width it is a collapsed disclosure with visible counts. No persistence, parsing, IPC or density-preference changes accompany this layout. See [compact workspace verification](../testing/compact-workspace-verification.md).

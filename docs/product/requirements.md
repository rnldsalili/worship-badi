# Product requirements

## Purpose

Worship Badi is an offline-first worship presentation desktop application for church volunteers. Prioritize MacBooks and Apple Silicon; check Windows builds early and qualify Windows hardware and distribution later.

Occasional volunteers who need minimal training and experienced presentation operators are equally important audiences. Confirmed during product-context initialization. Support understandable controls and efficient repeated operation.

## Non-negotiable behavior

- Preparing and presenting a service never requires an account or network connection.
- Every edit saves locally first. Network activity never blocks live presentation.
- Editing, imports, background work, and remote changes do not mutate live output.
- Preview and Live are visibly separate. The interface distinguishes requested cues from acknowledged output.
- Go Live captures the whole song. Next/Previous advances that frozen version. Publishing again is required to incorporate edits. Confirmed by the user.
- After an audience display disconnects, preserve the captured content and position. Reconnect black and require explicit Resume. Confirmed by the user.
- Bible imports support Zefania XML only. Other Bible formats are outside current scope. Requested by the user.
- Bible support follows the local song slice and precedes playlists/cloud sync. It includes user-imported multiple translations, browse/reference/range lookup, text search and presentation. Preserve basic emphasis and show reference/translation; omit notes/cross-references. Each verse starts a new slide, with continuations for long verses. All confirmed by the user; see [Bible design](bibles.md).

## Core capabilities

Song library and search; named lyric sections and explicit slides; durable editing; operator preview; selected-display audience output; Go Live, Next, Previous, blackout and Resume; managed images and looping video; service playlists; reusable templates; Zefania XML Bible library and passage presentation.

Optional later capabilities: accounts, structured-data synchronization, media synchronization, stage display, advanced integrations, qualified Windows distribution.

## First local song slice

Create a song with several lyric slides, save and restart, preview, publish to an audience window, navigate the frozen song, blackout, loop a local video, and edit without changing live output. Complete this before cloud implementation.

## Default presentation behavior

- One audience output; English operator interface; light operator controls by default, with a persistent dark-mode toggle.
- Fixed 16:9 scene coordinates, letterboxing on other display ratios, bundled fonts.
- Muted looping background video; hard-cut lyric changes initially.
- Next/Previous stops at the captured sequence boundaries.
- Blackout covers the entire scene while video continues. Navigation under blackout changes the hidden position; only Resume reveals it. Go Live does not implicitly cancel blackout.
- Application startup and audience renderer recovery begin black. Windowed output is available for single-screen verification.
- Editing controls do not trigger slide shortcuts. Presentation shortcuts apply when focus is outside text-entry controls; buttons remain available.

## Save and recovery semantics

Autosave uses a short debounce and visible Saving/Saved/Error state. Saved means the database acknowledged the transaction. Flush before normal navigation, close, and publication. Save failure preserves the draft and blocks publication of that uncommitted revision. An abrupt process termination can lose changes still labelled Saving; documentation must not promise otherwise. Later recovery work adds a recoverable draft journal.

## Documentation and task policy

L01, L02 and E01 implementation was subsequently authorized and is implemented. Later tasks still require explicit implementation authorization. Tasks must identify dependencies, an observable deliverable, automated checks, reproducible manual checks, failure cases, and evidence. Platform or hardware limitations are recorded explicitly. Later cloud and advanced feature milestones receive detailed executable tasks after their own product design is approved.

## Implemented L02 editor decisions

The user selected a split song-list/editor layout. Songs open on the left through title/lyric search; a whole-song lyrics textbox and derived slide breakdown appear on the right. There is one local library; its identity is internal and no rename screen is exposed. Section headings and standalone -- separators define structure; new songs split automatically at four entered lines per slide, adjustable or Off. Blank lines are retained and count. The editor preserves raw textbox content and retains failed drafts when navigating or closing. Revision conflicts can be preserved as a new song instead of overwriting the committed version. See [song contracts and limits](../architecture/songs.md). Audience output remains L03 onward.

## E01 editor refinement

The user approved light as the default regardless of OS appearance, a persistent per-profile light/dark toggle, Zod validation, and Effect RC for asynchronous workflows. One full-song textbox replaces per-slide inputs. [Section name] headings support verses, choruses, custom names and repetitions; -- forces a slide boundary. Existing songs preserve manual boundaries with auto-splitting Off. See [the implemented contract](../architecture/editor-workflows.md).

The user requested removal of the single-library rename feature. Preserve the internal library record and existing songs for future Bible support; do not expose library naming until multiple libraries provide a real user need.

## Compact desktop density

The user approved compact density as the default. Preserve the light/dark palettes and save/recovery behavior. Keep a dense song list and full-height source editor; the breakdown sits beside lyrics in wide windows and collapses below on narrower windows. The duplicate Songs header button, oversized headings and promotional captions are removed.

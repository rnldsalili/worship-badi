# Local Presentation Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans to implement this plan task-by-task only after implementation is explicitly authorized. Steps use checkbox syntax for tracking. Do not dispatch subagents without authorization.

**Goal:** A packaged offline song presentation slice with durable editing and isolated live output.

**Architecture:** Main coordinates typed IPC and cues, a utility process owns SQLite, and separate operator/audience renderers share scene rendering. Live snapshots are independent of editor/query state.

**Tech Stack:** Bun workspaces, Turborepo, Electron, electron-vite, React, TypeScript, TanStack Router/Query/Form, Drizzle/better-sqlite3, Ultracite/Oxlint/Oxfmt.

**Spec:** [Product requirements](../product/requirements.md), [architecture](../architecture/overview.md).

## Global constraints

- L01, L02 and E01 implementation was explicitly authorized and is implemented. Later tasks require their own implementation authorization.
- All workspace packages use @worship-badi/* names.
- Bun manages development; Electron uses its bundled Node.js; never use bun:sqlite in Electron.
- No network/login dependency, no renderer database access, no query-cache live-state authority.
- Frozen live song and reconnect-black behavior are confirmed product decisions.
- Execute one task at a time. Each task must leave a runnable app and update its manual evidence.
- Later task status remains Not started. Manual checks are optional for the user to perform, but the implementer must report which checks they actually ran.

## Files and shared interfaces

Use apps/desktop/src/main for orchestration, preload for narrow bridges, operator for React features, audience for output, and utility for background entrypoints. Shared package entrypoints are packages/{domain,contracts,presentation,db-local}/src/index.ts. Keep features in small modules under these roots; test files sit beside their behavior or in apps/desktop/tests for integration checks.

Contract vocabulary: SongId, LibraryId and AssetId are opaque string IDs. Song contains id, libraryId, title, revision and ordered named sections; each section contains ordered slides with text. Repository commands return committed records or typed errors. Content revisions increment on committed updates.

SceneSnapshot contains source kind/id/revision, resolved text/layout/style and optional AssetId. CapturedSequence contains an immutable ordered list of SceneSnapshot values. OutputState contains outputSessionId, requestedSequence, appliedSequence, selectedIndex, blackout and health. IPC exposes named methods, including songs.list/get/save, displays.list, output.open/publish/next/previous/setBlackout and output.subscribe. Actual arguments/results live in contracts, never duplicated in renderer declarations.

Automated checks use bun run test through a Node-compatible runner. Native database integration launches Electron's actual runtime. Tests must assert behavior rather than merely matching implementation details. For each task: write the behavioral regression first, observe a meaningful failure, implement, rerun, then run typecheck/lint/format:check/build. Do not run a formatter merely to verify formatting.

## L01 — Launch a packaged desktop app with persistent local settings

**Depends on:** None. **Status:** Ready for verification. [Build and check evidence](../testing/l01-verification.md).

**Deliverable:** A real application window with an editable local library name, save status, restart persistence, and a packaged macOS ARM64 build. This makes the toolchain/database foundation manually observable.

**Files:** Root package.json, bunfig.toml, bun.lock, turbo.json, strict TS and lint/format configs; apps/desktop/package.json and electron.vite.config.ts; apps/desktop/src/main/index.ts, preload/index.ts, operator/main.tsx, utility/database.ts; packages/db-local/src/{schema,migrate,settings}.ts; apps/desktop/tests/startup.test.ts; CI workflow and setup README.

**Interfaces:** Establish SettingsRepository.read/updateLibraryName and the validated settings IPC bridge. Add a development/test --profile directory override; normal mode uses application user data. One utility process owns the connection.

- [x] Establish the verified dependency set, scripts, minimal operator route, sandboxed preload and database process. Include the initial migration and a real library-name form.
- [x] Test a settings round trip and restart through Electron, migration failure preserving the original, and rejection of invalid IPC/senders.
- [x] Produce a macOS ARM64 app bundle; add Windows CI build and native SQLite-load smoke checks. Document missing runner evidence honestly.

**Manual verification:**

1. Follow the README's bun install and bun run dev steps using a disposable profile. Expect an app window without login.
2. Set the library name to Manual Test Library. Wait for Saved, quit, reopen the same profile. Expect the exact name.
3. Disconnect networking. Repeat the edit/restart check. Expect identical behavior.
4. Run bun run package:mac and launch the produced app outside the development server. Repeat the check. Expect no missing native-module or utility-entrypoint errors.
5. Inspect the Windows CI result if available; record Not run if no runner executed it.

**Acceptance evidence:** Commands/results, packaged path, runtime versions and persistence observations. Do not substitute a Bun-native SQLite test for the Electron check.

## L02 — Create, edit and find multi-slide songs

**Depends on:** L01. **Status:** Ready for verification. [Build and check evidence](../testing/l02-verification.md).

**Deliverable:** Song list, title/lyric search, named sections, ordered slides, autosave and restored content. The original per-slide UI is superseded by [E01](04-editor-refinement.md); use its current textbox-based manual checks.

**Files:** packages/domain/src/song.ts; packages/contracts/src/songs.ts; packages/db-local/src/songs.ts and migrations; apps/desktop/src/operator/features/songs/*; apps/desktop/src/main/song-handlers.ts; apps/desktop/tests/song-persistence.test.ts.

**Interfaces:** songs.list({query}), songs.get({id}), songs.save({song, expectedRevision}) return committed data or validation/stale-revision/storage errors. Save commands serialize per song; stale responses cannot overwrite newer drafts. Query invalidation follows commit.

- [x] Add song schema/repository and IPC validation with persistence, ordering, and stale-revision tests.
- [x] Build Form-based editing and Query-based reads with Saving/Saved/Error states; debounce saves by 300 ms and flush before navigation/normal close.
- [x] Add failure recovery preserving unsaved form content, search cancellation/stale-result protection, and restart coverage.

**Manual verification:**

1. Create Manual Song. Enter [Verse 1], Beta, --, Alpha, [Chorus], and Gamma on separate lines. The source order now defines the slide order; individual slide controls were replaced in E01.
2. Wait for Saved, restart, and reopen. Expect title, section names, text and order preserved.
3. Search Manual, then Gamma. Expect the song by title and lyric text respectively. Clear search; expect the full list.
4. Enter rapid successive edits and navigate away after saving. Reopen; expect the newest text, not a stale response.
5. Use the documented storage-failure test harness on a disposable profile. Expect Error, retained draft and no false Saved. Restore storage and retry; expect Saved.

**Automated acceptance:** Transaction rollback, empty/invalid title handling, Unicode text round trip, ordered slides, restart, save races and failed-write draft retention.

## L03 — Preview and publish a frozen song to an audience window

**Depends on:** L02 and E01. **Status:** Not started.

**Deliverable:** Matching preview/output text and an explicit Go Live action that captures the entire song.

**Files:** packages/contracts/src/presentation.ts; packages/presentation/src/{scene,layout,SceneRenderer}.tsx/ts as appropriate; apps/desktop/src/main/output-controller.ts; apps/desktop/src/audience/main.tsx; apps/desktop/src/operator/features/presentation/*; apps/desktop/tests/live-snapshot.test.ts.

**Interfaces:** output.open({displayId, mode}), output.publish({capturedSequence, index}), and output.subscribe(listener). The main process validates and copies published data. A new audience session has a new ID. Preload exposes separate audience receive/ack operations.

- [ ] Define immutable scene/sequence contracts, bundled-font layout, 16:9 scaling and overflow validation; test source edits against a captured sequence.
- [ ] Build a display selector, windowed/fullscreen output, Preview and Live panels, and publication with requested/applied feedback.
- [ ] Add audience acknowledgements and timeout/error state; preserve the last applied scene on rejected or failed publication.

**Manual verification:**

1. Open output in windowed mode. Expect black before publication.
2. Preview Alpha, then Go Live. Expect matching text wrapping/position and acknowledged Live status.
3. Edit Alpha to Alpha edited and save. Expect preview to change and audience to retain Alpha.
4. Go Live again. Expect Alpha edited only after publication.
5. Enter more text than fits. Expect visible overflow feedback and blocked publication; the previous live scene remains.
6. With an external display, select it and open fullscreen output. Expect operator controls to remain on the laptop. Record Not run without hardware.

**Automated acceptance:** Deep snapshot independence, route/query updates leaving live state unchanged, identical layout, rejected malformed scenes, session/ack validation, unavailable display handling.

## L04 — Navigate live slides and control blackout predictably

**Depends on:** L03. **Status:** Not started.

**Deliverable:** Next/Previous, blackout/Resume, keyboard controls and ordered cue acknowledgements.

**Files:** apps/desktop/src/main/output-controller.ts; packages/contracts/src/presentation.ts; apps/desktop/src/audience/cue-reducer.ts; apps/desktop/src/operator/features/presentation/controls.tsx; apps/desktop/tests/cue-ordering.test.ts.

**Interfaces:** output.next(), output.previous(), output.setBlackout({blackout}); all resulting state updates use the current outputSessionId and monotonic sequence. Next/Previous operate on captured slides only. Use ArrowRight/ArrowLeft and B outside editable controls; Resume is an explicit button or B toggle.

- [ ] Test cue ordering, repeated navigation, boundaries and blackout with deliberately delayed cue preparation and acknowledgements.
- [ ] Implement controls and focus-aware shortcuts; show requested/applied state without claiming an unacknowledged cue is live.
- [ ] Verify republishing while black retains blackout and navigation never implicitly resumes.

**Manual verification:**

1. Publish the three-slide song, move forward/backward and test first/last boundaries. Expect no wrap.
2. Edit the second slide after publication. Advance to it. Expect its captured original text.
3. Blackout, advance once, then Resume. Expect black until Resume, then the new selected captured slide.
4. While black, publish an edited song. Expect black to remain until Resume.
5. Type arrow keys and B in a lyric editor. Expect normal editing without output changes.
6. Use the automated delay harness for old cue/ack messages. Expect no late rollback or unexpected unblackout.

**Automated acceptance:** The sequence above plus stale output-session messages, duplicate acknowledgements, timeout health feedback and keyboard focus guards.

## L05 — Present lyrics over managed looping video

**Depends on:** L04. **Status:** Not started.

**Deliverable:** Local video import and selection, continuous muted playback, and persistence independent of the original file location.

**Files:** apps/desktop/src/main/media-protocol.ts; apps/desktop/src/utility/media-import.ts; packages/db-local/src/media.ts and migrations; packages/presentation/src/VideoBackground.tsx; apps/desktop/src/operator/features/media/*; apps/desktop/tests/media-playback.test.ts.

**Interfaces:** media.importVideo() opens a native picker and returns an AssetId only after verified import; media.list(); song background stores AssetId. Audience resolves controlled asset URLs, never operator-supplied paths. Assets referenced by captured scenes remain available for that session.

- [ ] Implement staged import, content hash/metadata, range-capable media protocol and controlled asset resolution. Bound background concurrency to one import initially.
- [ ] Add decode readiness before publication and persistent video rendering keyed by asset identity. Supported initial fixture is muted H.264 MP4; report unsupported decoding clearly.
- [ ] Test interrupted import cleanup, path traversal rejection, missing/corrupt assets, and playback continuity across slide cues.

**Manual verification:**

1. Import the documented local fixture, assign it to Manual Song, Go Live. Expect looping video with lyrics and no audio.
2. Edit/search repeatedly and advance slides for five minutes. Expect video time to progress without restarting at each cue.
3. Blackout for ten seconds and Resume. Expect video to have continued underneath.
4. Move the original imported file, restart and present again. Expect managed-copy playback.
5. Attempt a corrupt video. Expect a clear failed import/publication; current live output stays intact.
6. Repeat in the packaged app offline. Record fixture codec/resolution and any dropped frames.

**Automated acceptance:** Atomic import visibility, interrupted copy, authorized range requests, traversal denial, stale media preparation versus blackout and stable video element identity.

## L06 — Recover output safely and qualify the local milestone

**Depends on:** L05. **Status:** Not started.

**Deliverable:** Predictable reconnect-black behavior, black audience restart, recoverable database errors and a measured local milestone report.

**Files:** apps/desktop/src/main/display-routing.ts and output-controller.ts; apps/desktop/src/main/utility-supervisor.ts; apps/desktop/tests/output-recovery.test.ts; docs/testing/local-milestone-report.md and setup/recovery instructions.

**Interfaces:** Display routing keeps device-only selection metadata; ambiguous changed display identity requires reselection rather than guessing. Recovery opens a new output session black and rehydrates the captured sequence/index. Database reconnection never auto-publishes.

- [ ] Implement/test display removal, reconnect, audience crash and utility-process failure using controlled adapters.
- [ ] Add safe operator recovery messages and retry actions; ensure output is hidden on lost display rather than relocated over the operator.
- [ ] Run packaged offline regression and the hardware/long-session checklist; record exact measured results and unavailable checks.

**Manual verification:**

1. Publish slide two to an external display, unplug, then reconnect. Expect operator to remain usable; restored output is black. Resume; expect captured slide two.
2. Repeat while already black. Expect it to stay black.
3. Use the documented test harness to restart the audience renderer. Expect new session, black output and explicit Resume.
4. Stop the database utility in the test harness while presenting. Expect live navigation to continue, saves to fail visibly, and no lost saved records after recovery.
5. Restart the whole app. Expect saved library content and black output, not automatic live restoration.
6. Complete the two-hour test in [manual verification](../testing/manual-verification.md), including edit/search activity, and attach measurements.

**Acceptance:** All automated recovery checks pass. Hardware checks are individually marked Passed/Failed/Not run; any shared-process limitation is stated. No production-readiness claim. Bible tasks begin after the local behavior is accepted; unavailable hardware evidence remains visible.

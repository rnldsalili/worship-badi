# Zefania Bible Implementation Plan

> **For agentic workers:** Use superpowers:executing-plans task-by-task only after implementation is explicitly authorized. Do not dispatch subagents without authorization.

**Goal:** Import, browse, find and present user-owned Zefania XML translations entirely offline.

**Architecture:** Parse XML outside main, stage normalized Bible rows in the local database, and expose typed Bible reads through IPC. Passage publication uses the existing frozen scene sequence and audience renderer.

**Tech Stack:** Existing Electron/Bun/React/Drizzle stack, a maintained streaming XML parser qualified against the documented import profile, bundled font assets.

**Spec:** [Bible design](../product/bibles.md), [architecture](../architecture/overview.md).

## Global constraints

- All tasks are Not started; documentation does not authorize implementation.
- Execute after L06 and before playlists/cloud sync.
- User-imported Zefania XML only; no translation downloads or bundled real scripture.
- Multiple translations, offline browse/reference/text search, one translation per presentation.
- Basic bold/italic emphasis, reference and translation footer; no notes/cross-references.
- One verse per slide; readable continuation slides; all live changes require publication.
- Use the exact import limits, normalization, lookup and layout behavior in the Bible design.
- Each task inherits typecheck/lint/format:check/build and its own behavior checks. Native tests run under Electron.

## Files and interfaces

Add packages/domain/src/bible.ts, packages/contracts/src/bibles.ts, `packages/db-local/src/bibles/*`, `apps/desktop/src/utility/bible-import/*`, apps/desktop/src/main/bible-handlers.ts and `apps/desktop/src/operator/features/bibles/*`. Fixtures live at apps/desktop/tests/fixtures/zefania/. Do not create a separate parser package unless reuse warrants it.

TranslationId is an opaque ID scoped to LibraryId. Translation stores source metadata, source hash, local displayName and committed status. VerseAddress stores translationId, bookNumber, chapterNumber, verseStart and optional verseEnd. VerseContent holds ordered runs {text, bold, italic} and explicit breaks, plus normalized plainText. ImportJob exposes progress, warnings, error and cancellation; incomplete rows are never returned by Bible reads.

Bridge operations: bibles.startImport() opens the picker and returns a job ID; bibles.importStatus({jobId}); bibles.confirmImport({jobId}); bibles.cancelImport({jobId}); bibles.list(); bibles.rename({translationId, displayName}); bibles.remove({translationId}); bibles.books({translationId}); bibles.chapter({translationId, bookNumber, chapterNumber}); bibles.resolveReference({translationId, input}); bibles.search({translationId, query, offset}). Resolved passages return ordered VerseContent and explicit missing-address information. Renderer builds a captured scene sequence through presentation, then uses output.publish from L03.

## B01 — Import a translation and inspect its contents

**Depends on:** L06. **Status:** Not started.

**Deliverable:** Bibles empty state, native import, progress/summary/confirmation, translation list and readable first chapter. Include minimal browse here so import is manually observable.

**Files:** Bible domain/contracts, local migrations/repository, background parser/import jobs, main handlers, operator import/list/chapter views, fixtures and apps/desktop/tests/bible-import.test.ts.

- [ ] Select and pin the XML parser using current documentation; demonstrate disabled external/entity resolution and bounded streaming. Document schema-profile coverage and parser version.
- [ ] Add staged schema, parser normalization and import commands. Commit visibility only after confirmation; preserve original source and descriptive metadata.
- [ ] Build progress/cancel/report UI and basic chapter inspection. Supply the synthetic A/B/malformed/duplicate/unsafe fixtures described in the spec.
- [ ] Test rollback, cancellation, repeat import, emphasis, text order, aliases, Unicode/encodings, range verses and unsupported content.

**Manual verification:**

1. Disconnect networking and import Manual Test A. Expect a summary with one book, one chapter, three verses and warnings about omitted annotations.
2. Confirm. Open John 3. Expect Alpha gentle omega, with gentle italic; Second bold; no hidden note/reference tokens.
3. Restart, then move the source file. Expect the translation and text to remain available.
4. Import identical bytes again. Expect Already imported and one library entry.
5. Import Manual Test B. Expect two distinct translations.
6. Try malformed, duplicate-address and unsafe fixtures. Expect actionable errors and no partial translation. Cancel a large synthetic import; expect no partial translation after restart.

**Automated acceptance:** Atomic visibility, staging cleanup after termination, XXE/DTD rejection, bounded input, preservation of scripture runs, excluded annotations, duplicate/hash behavior and metadata escaping.

## B02 — Browse and select exact references

**Depends on:** B01. **Status:** Not started.

**Deliverable:** Translation/book/chapter controls, reference input and selected passage preview text with clear range/missing-address feedback.

**Files:** packages/domain/src/bible-reference.ts; packages/db-local/src/bibles/read.ts; Bible IPC handlers; operator reference/browser components; apps/desktop/tests/bible-reference.test.ts.

- [ ] Implement reference grammar and imported book-name/short-name lookup, including ambiguity and range validation.
- [ ] Build complete browse controls and passage selection; preserve the active translation across restart as device preference.
- [ ] Add combined-range, missing-address, additional-book and cross-chapter fixtures and tests.

**Manual verification:**

1. Select Manual Test A, John, chapter 3. Expect the three existing verses in order.
2. Enter Jn 3:16-18. Expect exactly those three entries selected. Enter John 3:16; expect one.
3. Try an absent verse and invalid/reversed range. Expect explicit errors, no guessed selection, and unchanged live output.
4. Test a fixture with a combined 16-17 entry: look up 17 and then 16-17. Expect the whole combined entry once with its range label.
5. Use a partial/additional-book fixture. Expect imported books visible without invented missing books/verses.
6. Switch to Manual Test B. Expect its text and no lingering results from A.

**Automated acceptance:** All documented grammar forms, ambiguity, Unicode names, sparse content, range limit, combined overlap deduplication and latest-selection response handling.

## B03 — Search verse text offline

**Depends on:** B02. **Status:** Not started.

**Deliverable:** Translation-scoped text search with readable results and selection of a result into passage preview.

**Files:** packages/db-local/src/bibles/search.ts; Bible search contract/handler; operator search view; apps/desktop/tests/bible-search.test.ts.

- [ ] Implement literal Unicode-case-folded substring matching over normalized verse text; bind SQL parameters and escape SQL wildcard semantics.
- [ ] Add 50-result pagination, stable source order, empty-state/error feedback and stale-request protection. Use Virtual if the result view warrants it.
- [ ] Verify performance on a generated full-size synthetic translation while a song is live; tune storage/indexing without altering matching semantics.

**Manual verification:**

1. Search gentle in A. Expect John 3:16 even though the word is italic.
2. Search Hidden note token. Expect no results.
3. Search in B, then A. Expect results restricted to the active translation.
4. Enter %, apostrophes and XML-looking text. Expect literal safe search, never errors or rendered markup.
5. Type several queries rapidly. Expect only the latest query's results.
6. With a larger fixture, page results and select one. Expect correct preview reference. While searching, confirm audience video/cues keep working.

**Automated acceptance:** Matching semantics, excluded notes, parameter escaping, pagination boundaries, stable ordering, cancellation and profile/translation isolation.

## B04 — Present passages with readable continuation slides

**Depends on:** B03. **Status:** Not started.

**Deliverable:** Formatted Bible preview and Go Live, one verse per slide, long-verse continuation, reference/translation footer and existing output controls.

**Files:** packages/presentation/src/bible-scene.ts and BibleSceneRenderer.tsx; portable verse-run contract; operator Bible preview; apps/desktop/tests/bible-presentation.test.ts; long-verse fixture.

- [ ] Extend scene source variants with Bible passage data without adding Bible lookups to audience. Implement measured fixed-font pagination and emphasis-preserving fragments.
- [ ] Add passage preview, background selection and Go Live. Capture translation displayName and complete normalized passage text/layout in the sequence.
- [ ] Test full text reconstruction across fragments, Unicode graphemes, footer overflow, font readiness and frozen passage independence.

**Manual verification:**

1. Preview John 3:16-18 in A. Expect three slides with reference/translation footer and matching emphasis.
2. Go Live, then Next twice. Expect the selected verses only; another Next stops.
3. Publish the long-verse fixture. Expect at least three continuation slides with the same verse reference and part fractions, no clipping, lost words or shrunken text.
4. Change translation/search/selection while live. Expect audience content unchanged until another Go Live.
5. Blackout, navigate, Resume. Expect the same behavior as songs. Reconnect a display if available; expect black recovery.
6. Compare Preview and audience at different window sizes. Expect matching wrapping, emphasis and placements; only overall scale/letterboxing differs.

**Automated acceptance:** Lossless pagination, shared geometry, one entry per new slide, combined-range labels, focus guards, snapshot independence and stale preparation not undoing blackout.

## B05 — Manage translations and qualify Bible behavior

**Depends on:** B04. **Status:** Not started.

**Deliverable:** Rename/remove translations, safe handling of duplicate-name imports, packaged offline Bible validation and a compatibility report.

**Files:** Bible metadata/removal repository and handlers; operator translation settings; apps/desktop/tests/bible-lifecycle.test.ts; docs/testing/bible-milestone-report.md.

- [ ] Implement local display-name edits and confirmed removal; do not allow scripture editing or automatic replacement on matching metadata.
- [ ] Test removal/rename during a live captured passage and clean removal of search rows/staged jobs.
- [ ] Run packaged offline workflow, representative user-file compatibility checks when available, and live-playback-during-import/search measurements. Record unsupported profiles without claiming universal format support.

**Manual verification:**

1. Publish a passage from A, rename A. Expect library/preview to use the new name and live footer to keep its captured name until republished.
2. Remove A after confirming. Expect it absent from browsing/search after restart; already live passage remains intact and navigable.
3. Import a changed file with the same source name/identifier as B. Expect a separate entry, not overwritten scripture.
4. In the packaged app offline, import, restart, browse, search and present. Expect all actions to work without login/network.
5. While video is live, import a large synthetic translation and search an existing one. Expect usable live controls; record timing, memory and any stalls.

**Acceptance:** Bible-specific tests plus local output regressions pass. Report fixture coverage, representative real files tested without redistributing them, unsupported inputs and hardware checks not run. No Bible upload or synchronization is added.

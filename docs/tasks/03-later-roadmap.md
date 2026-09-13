# Later product tasks

These are scoped backlog tasks with manual acceptance criteria, not yet executable coding plans. All are Not started. They preserve the roadmap without authorizing an entire-roadmap implementation pass. Before starting each subsystem, refine its product decisions and produce a focused plan with exact contracts, failure tests and implementation steps. Do not substitute placeholders for the behavior below.

All inherit offline-first operation, immutable live scenes, the [architecture](../architecture/overview.md), and [verification policy](../testing/manual-verification.md).

## P01 — Build a mixed service playlist

**Depends on:** B05. **Deliverable:** Create/name a service, add songs and selected Bible passages, reorder/remove entries, restart and present entries in sequence.

**Implementation boundary:** Add a discriminated song/passage service-item model in domain, local service tables/commands and operator service route. Store selected Bible reference and captured passage text with translation metadata so a removed source does not erase a prepared reading. Refreshing a source is explicit and changes preview only. Song entries likewise retain a prepared revision until explicitly refreshed. Service-item switching is explicit; reaching the last slide never auto-starts the next item.

**Manual check:** Create Test Service with song, passage, song; reorder passage first, restart and verify order. Publish the passage, edit/reorder the service and confirm audience stays unchanged. Remove its translation from the library and verify the prepared passage remains readable with a source-unavailable indication. Publish the next selected item explicitly.

**Automated check:** Ordered persistence, duplicate source items, prepared content retention, source refresh and live independence.

## P02 — Save and apply templates

**Depends on:** P01. **Deliverable:** Create/reuse templates for songs and Bible passages with font, text size, placement, color and background; warn about overflow.

**Implementation boundary:** Template records and editor use the shared presentation layout. Store resolved values in published scenes. Basic Bible emphasis and reference/footer remain legible under templates. Source XML still cannot supply arbitrary CSS.

**Manual check:** Create a template, apply it to a song and passage, restart, verify preview/output layout. Publish, then edit the template; expect audience unchanged until Go Live. Set an oversized font; expect overflow feedback or Bible continuation, never hidden clipped text.

**Automated check:** Template persistence, deterministic layout, resolved snapshot independence and continuation after style changes.

## M01 — Manage images and video assets

**Depends on:** P02. **Deliverable:** Import images/videos, see thumbnails/metadata, reuse assets, identify references, and safely remove unused files.

**Implementation boundary:** Extend managed asset storage and background jobs. Deduplicate by content hash; never delete an asset pinned by live output or prepared services without resolving those references. Add image scenes/backgrounds through shared rendering.

**Manual check:** Import identical media twice, use it in two services, rename the original external file and restart. Expect managed playback and no duplicate bytes. Attempt to remove a referenced/live asset; expect clear usage information and preserved output. Remove an unused asset and verify cleanup.

**Automated check:** Hash deduplication, image validation, reference tracking, pinned live assets and interruption recovery.

## M02 — Verify and repair offline readiness

**Depends on:** M01. **Deliverable:** A service readiness view identifying every unavailable asset/source and repair action.

**Implementation boundary:** Readiness derives from prepared content, usable local media and font/layout validity, not just a successful import record. A captured Bible passage can remain ready with source-unavailable metadata because its prepared text is retained. Add local relink/reimport actions; cloud download becomes available only in C04.

**Manual check:** Mark a valid service ready, then remove a managed test asset through the documented disposable-profile harness. Expect Not ready and the exact failing item. Repair it, disconnect networking and present every item. Expect readiness only after validation completes.

**Automated check:** Corruption/missing asset detection, shared references, repair and revalidation races.

## R01 — Recover drafts and restore backups

**Depends on:** M02. **Deliverable:** Recover unsaved drafts after abrupt termination and export/restore a complete local library with media.

**Implementation boundary:** Durable draft journal separate from committed records; SQLite-aware consistent backup including managed assets and version metadata. Restore into a new validated profile before switching. Never overwrite the only intact copy or silently discard pending sync data once cloud exists.

**Manual check:** Edit, force-quit while Saving, reopen and recover the draft. Export a test library, change it, restore into a separate profile and verify songs/services/Bibles/media. Try corrupt and newer-schema backups; expect errors with existing profile untouched.

**Automated check:** Draft recovery, consistent backup/WAL handling, invalid archive/path rejection, schema compatibility and atomic profile switch.

## R02 — Qualify live-service reliability

**Depends on:** R01. **Deliverable:** Measured release-candidate report and fixed failures for long playback, display changes, sleep/wake and background load.

**Implementation boundary:** Extend platform adapters and failure reporting only where observed tests warrant changes. No claims of independent output survival after main/GPU/OS failure.

**Manual check:** Run a full mixed service for two hours; edit, search, import, blackout, reconnect displays and sleep/wake on supported hardware. Record cue p50/p95/max, memory trend, CPU and dropped frames. Any unexpected live mutation/unblackout fails acceptance; unavailable hardware remains Not run.

**Automated check:** Repeatable simulated display/process failures and regression coverage for every discovered failure.

## C01 — Sign in without disrupting local work

**Depends on:** R02. **Deliverable:** Optional system-browser login, explicit library linking/opening, logout and account switching with isolated local work.

**Design checkpoint before coding:** Choose supported identity provider(s), account recovery and whether libraries are personal or church-shared. These affect ownership and are deliberately not guessed in a local-only documentation pass.

**Implementation boundary:** Hono Worker, Better Auth, Drizzle/D1 and Electron's supported PKCE/state callback flow. Qualify current adapter transactions and runtime peers. OS-protected credential storage stays outside renderers. Device settings stay local.

**Manual check:** Prepare and present offline without login. Log in to account A and explicitly link/open a library. Log out and verify edits remain. Switch to B and verify no A records, credentials or pending operations appear. Expire authentication while presenting; expect uninterrupted local use and a separate sign-in status.

**Automated check:** Ownership on every endpoint, callback/state verification, credential handling, account partitioning and auth-expiry behavior.

## C02 — Synchronize structured library data

**Depends on:** C01. **Deliverable:** Songs/templates/service records synchronize between two clients with visible pending/error state and no live mutation.

**Implementation boundary:** Implement explicit outbox transaction, stable IDs, operation deduplication, revision/cursor pull and atomic D1 acceptance/change log. Begin with startup/reconnection/edit/manual-refresh triggers. Bible corpora/source XML are excluded; decide rights-aware treatment of prepared passage text before transmitting service items that contain it.

**Manual check:** Edit on offline A, restart twice and verify pending operations remain. Reconnect, interrupt the request after server acceptance, retry, and verify one result on B. Publish on B, download changes and verify live remains frozen.

**Automated check:** Local transaction atomicity, duplicate retries, push/pull interruption, monotonic revisions and durable outbox recovery.

## C03 — Resolve conflicts and recover old clients

**Depends on:** C02. **Deliverable:** Explicit conflict resolution, deletion propagation, expired-cursor recovery and unsupported-protocol feedback.

**Implementation boundary:** Preserve concurrent versions, tombstones and operation receipts. Fresh-snapshot cursor recovery overlays pending work without losing edits or resurrecting deletions. An unsupported client remains fully functional locally while cloud sync is disabled with an upgrade explanation.

**Manual check:** Edit the same record offline on A/B, reconnect both and verify both versions available for resolution. Delete on A while editing on B and verify a conflict is preserved. Force a stale cursor in a disposable test environment, recover, and verify unsent work survives. Use an older protocol client and verify local presentation still works.

**Automated check:** Concurrent update/delete cases, atomic conflict acceptance, cursor recovery and older-client compatibility contract.

## C04 — Synchronize private media

**Depends on:** C03. **Deliverable:** Authorized uploads/downloads with verified completion and offline-ready service checks on another device.

**Implementation boundary:** Private R2, Worker ownership authorization, expiring transfer URLs, completion validation and restart-safe transfers. Media readiness never means merely obtaining an upload URL. Bible imports do not enter this pipeline automatically.

**Manual check:** Upload on A, interrupt/restart, finish and download on B. Expire a transfer URL and verify recovery. Before download, expect Not ready; after verified download disconnect networking and present. Attempt another account's asset through the test harness; expect denial. Downloads must not replace live scenes.

**Automated check:** Cross-account authorization, expired links, corrupt/incomplete assets, retry deduplication and offline readiness.

## S01 — Add an independent stage display

**Depends on:** R02. **Deliverable:** Separately routed stage window without changes to audience output.

**Design checkpoint before coding:** Agree stage contents, such as current/next text and clock, and whether stage use is local-display-only. Do not assume remote web access or network infrastructure.

**Manual check:** Route audience and stage to separate windows/displays, navigate a song and Bible continuations, blackout audience, disconnect stage and verify audience remains unchanged. Confirm stage does not reveal unsent editor changes as live content.

**Automated check:** Independent routing/state, captured sequence consistency and stage failure isolation within documented process limits.

## W01 — Qualify Windows and distribution

**Depends on:** R02. **Deliverable:** Qualified Windows package plus documented macOS/Windows signing, installation and upgrade behavior.

**Design checkpoint before coding:** Agree minimum OS/CPU support, signing identities, distribution channel and update policy. Updates must never automatically restart an active presentation.

**Manual check:** On actual Windows hardware, install into a clean user account, import songs/Bible/media, restart, use two displays and run a long playback session. Upgrade with existing data, verify migrations and rollback instructions. On macOS verify signed/notarized artifacts when credentials are available; record unavailable signing checks explicitly.

**Automated check:** Existing Windows CI plus native dependency loading, path handling, installer artifacts, migration compatibility and update deferral during live use.

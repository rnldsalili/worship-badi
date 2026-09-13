# Architecture

## Process boundaries

Electron runs with its bundled Node.js. Bun is the package manager and script runner, not the desktop or cloud runtime. Workers runs the optional backend. Never use `bun:sqlite` inside Electron.

Electron main owns windows, display routing, narrow IPC validation, cue sequencing, and platform services. A database utility process owns Drizzle and better-sqlite3. The operator and audience have separate sandboxed renderers. Expensive media processing uses separate background work; do not put it on main or the live renderer.

The database utility process avoids synchronous SQL blocking main. This is process separation, not complete failure independence: main, GPU, OS, and hardware failures can still affect output. A database-process failure prevents saves but does not invalidate an already captured presentation. Audience recovery begins black.

## Packages

| Location / package | Responsibility | Dependencies allowed |
| --- | --- | --- |
| apps/desktop / @worship-badi/desktop | Main, preloads, operator, audience, platform and worker entrypoints | Appropriate shared packages; Electron only outside renderer code |
| packages/domain / @worship-badi/domain | Domain models, commands, repository ports | Runtime-independent code |
| packages/contracts / @worship-badi/contracts | Runtime-validated IPC and message contracts | Domain and portable validation |
| packages/presentation / @worship-badi/presentation | Scene building, layout, React rendering | Domain, contracts, React; no database/platform dependencies |
| packages/db-local / @worship-badi/db-local | Local schema, repositories, migrations | Domain, Drizzle, Electron-compatible SQLite driver |
| apps/api / @worship-badi/api | Later Hono Worker and authentication endpoints | Portable contracts, cloud database adapter |
| packages/db-cloud / @worship-badi/db-cloud | Later D1 schema and migrations | Drizzle/D1; no Electron/native driver |
| packages/sync / @worship-badi/sync | Later protocol state machine and transport/storage ports | Portable domain/contracts |

Create packages only when used. Keep Bible import orchestration in desktop background services initially, Bible definitions in domain, and Bible tables in db-local. Do not create empty cloud packages. Share configuration/UI packages only when reuse exists.

## Operator and scene state

TanStack Router handles navigation, Form handles editing, and Query handles repository reads through typed IPC. Scoped Effect workflows own autosave, resource lifetimes, request timeouts and cancellation. Zod defines portable domain and transport schemas. Table and Virtual are introduced when a real interface needs them. Query cache is neither durable storage nor the live-state authority.

Use immutable scene data: source identity/revision, captured slide content, resolved style/layout, and managed media identity. Main stores the currently captured sequence and selected index; audience owns application of the received scene and its continuous playback. Audience never fetches a song or Bible record to resolve a live cue.

Cue messages carry an output-session ID and increasing sequence number. Audience ignores older cues and acknowledges applied sequence and state. Main ignores stale acknowledgements. Async asset preparation must not let an old cue override blackout or a newer scene. Acknowledgement indicates renderer application and a scheduled rendering frame, not proof of photons on a physical projector.

Shared scene rendering uses fixed coordinates and the same bundled font metrics in preview and audience. Keep video elements stable when their asset identity remains unchanged. Preview playback is independent; matching text layout does not imply frame-synchronized video.

## Storage and security

Use library-scoped client-generated IDs and local revisions. Store editable content and media metadata in SQLite; managed media files live under application-owned storage. Keep device paths, window bounds, displays and hardware settings separate from portable library data.

SQLite uses foreign keys and WAL. Execute related writes atomically. Ship versioned SQL migrations, back up existing databases before migration, refuse unknown newer schemas, and preserve originals on migration failure. Use SQLite-aware backup rather than copying a live database without its WAL.

Renderers have sandboxing, context isolation, no Node integration, and restrictive CSP. Preloads expose named application operations, not generic invoke/filesystem/SQL access. Validate payloads and sender role in main. Audience can receive scenes and acknowledge them, not edit the library. Block unexpected navigation/window creation and permission requests.

Import files with native pickers, stage copies, verify content, then atomically promote them. Resolve media IDs through a restricted local protocol supporting range requests. Reject traversal, arbitrary paths and unrecognized assets.

## Optional cloud boundary

When cloud synchronization is implemented, local edits and outbox operations commit in one transaction. Use stable IDs, idempotent operation IDs, server revisions, cursor downloads, tombstones and a versioned protocol. Preserve concurrent versions for explicit resolution. Accepted cloud writes, operation receipts and change-log entries must be atomic using D1-compatible operations, not assumed interactive transactions.

Cursor expiry downloads a fresh snapshot while preserving pending operations and conflicts. Restart and interrupted-request recovery must not discard the outbox. Trigger synchronization on startup, reconnection, edits and manual refresh. No realtime infrastructure initially.

Login explicitly links the local library or opens an existing account library. Logout stops synchronization without deleting local content. Account switching partitions databases/media references, pending operations and credentials. Authentication expiry never interrupts local editing or output. System-browser authentication uses the supported PKCE/state callback flow; credentials remain in OS-protected storage outside renderers.

D1 stores structured records; private R2 stores media. Worker-authorized short-lived transfers require ownership checks, completion verification, and local download before offline readiness. Queues and Durable Objects need a demonstrated requirement.

## Implemented local foundation

The settings/database/process foundation (L01) and song editor/search (L02) are implemented and refined in version 0.3.0. See [settings contracts and migration behavior](settings.md), [setup](../../README.md), and [L01 evidence](../testing/l01-verification.md). See [current editor/Zod/Effect contracts](editor-workflows.md); they supersede L02 per-slide inputs. Audience output, media and cloud behavior above remain planned.

## Toolchain baseline and evidence

At planning time the workspace was empty, without Git metadata; the machine reported arm64, Bun 1.4.0, Node 22.23.1. That was the planning baseline. L01 now has Electron-native SQLite, desktop persistence, and packaged macOS checks; performance qualification remains future work.

Candidate versions from registry metadata on 2026-09-13: Electron 44.3.0, electron-vite 5.0.0, electron-builder 26.15.3, Vite 7.3.6, @vitejs/plugin-react 5.2.0, React 19.3.0, TypeScript 7.0.2, Turbo 2.10.12, Ultracite 7.11.1, Oxlint 1.82.0, Oxfmt 0.67.0, Drizzle ORM 0.45.2, Drizzle Kit 0.31.10, better-sqlite3 13.0.3. TanStack Router 1.170.35, Query 5.102.8, Form 1.33.5.

Recheck stable versions and declared peer ranges at execution. electron-vite 5 declares Vite through major 7, so do not blindly upgrade to Vite 8. Stable Drizzle is selected instead of the release-candidate commands shown in current guides. Native SQLite must be rebuilt for the selected Electron ABI and included/unpacked correctly in the package. Future Better Auth adapter peers require a separate cloud compatibility check; do not assume the local driver's version belongs in the Worker.

Use Bun workspaces, explicit hoisted installation initially, direct workspace dependencies, committed bun.lock, and Turborepo. Root commands: bun run dev/build/typecheck/lint/format/format:check/test/package:mac. Add package:win with the first CI qualification. Only explicitly required lifecycle scripts are trusted. Configure Ultracite for Oxlint and Oxfmt, not an alternative lint engine.

## References

- [Electron utility processes](https://www.electronjs.org/docs/latest/api/utility-process)
- [Electron sandbox](https://www.electronjs.org/docs/latest/tutorial/sandbox)
- [electron-vite guide](https://electron-vite.org/guide/)
- [Electron rebuild](https://packages.electronjs.org/rebuild/v4.2.0/index.html)
- [Drizzle SQLite](https://orm.drizzle.team/docs/sqlite/get-started-sqlite)
- [Ultracite](https://www.ultracite.ai/)
- [Bun workspaces](https://bun.sh/guides/install/workspaces)
- [D1 transactional batches](https://developers.cloudflare.com/d1/worker-api/d1-database/)
- [Better Auth Electron integration](https://better-auth.com/docs/integrations/electron)
- [Better Auth D1 support](https://better-auth.com/blog/1-5)

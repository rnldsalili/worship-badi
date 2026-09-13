# E01 verification — text editor, themes and Effect

**Status:** Ready for verification. Version 0.3.0 on `feat/text-editor-themes-effect`, 2026-09-13. This is the approved refinement after L02; L03 preview/live output remains Not started.

## Environment and build

macOS 26.6.2, Apple M5 ARM64, 32 GiB RAM. Development Node 22.23.1; Electron 44.3.0 with Node 24.20.0 and native ABI 149. Bun reports 1.4.0; installation identifies its 1.4.0-canary.1 build.

Pinned integrations: Zod 4.6.4 and Effect 4.0.0-rc.115. Existing React, TanStack, Electron and SQLite dependencies were retained. No Workers/cloud or native renderer dependencies were introduced.

Packaged executable: `apps/desktop/dist/mac-arm64/Worship Badi.app/Contents/MacOS/Worship Badi`.

## Recorded verification

| Check | Observation | Result |
| --- | --- | --- |
| Frozen-lockfile install | Dependencies and Electron-native SQLite rebuild completed | Passed |
| Formatting / lint / typecheck | All configured checks passed | Passed |
| Portable tests | 25 tests covering parser/serializer, Zod contracts, autosave, Effect cleanup, request lifecycle and preferences | Passed |
| Electron-native tests | 8 tests covering persistence, rollback, schema compatibility and legacy source conversion | Passed |
| Desktop suite | 8 scenarios covering existing workflows plus theme/source/line-limit behavior | Passed |
| macOS ARM64 package | Version 0.3.0 bundle built with migration resources and native SQLite | Passed |
| Packaged desktop suite | All 8 scenarios passed outside the development server | Passed |
| Theme inspection | Light/dark at desktop and minimum 640 × 480 viewport; theme transition, field borders, focus and text checked | Passed |
| Physical networking disconnected | Automated tests use simulated offline mode; host interfaces were not changed | Not run |
| Windows execution | Workflow retained; no Windows runner executed in this session | Not run |
| Signing/notarization | Unsigned local bundle; default application icon | Not run |
| Audience display and long session | Outside E01; no live output exists yet | Not run |

Review was performed within this implementation task; no independent reviewer was dispatched. The stronger field-border tokens address the initial contrast findings. Palette changes are immediate; only borders retain a short transition. Text, muted copy, action labels and errors were checked against their backgrounds. Test screenshots are under `test-results/editor-{light,dark}.png` and `editor-{light,dark}-small.png`.

Build output includes upstream Zod comment-annotation notices from Rollup, and Playwright reports the inherited NO_COLOR/FORCE_COLOR environment warning. These did not fail checks. Stable workflow/validation code is bundled separately from the renderer entrypoint.

## Coverage details

Parser tests exercise custom/repeated headings, implicit Verse 1, manual separators, automatic splitting, blank lines, Unicode, CRLF, literal markers/backslashes, empty sections/slides, invalid names/limits, and ID preservation across reorder/insertion. Legacy round trips include unusual names, empty slides, trailing newlines and lone carriage returns.

Migration tests create schema 2 fixtures and verify source conversion with original content, IDs and revisions intact. Invalid legacy payloads roll back schema 3 entirely. The earlier settings migration/backup/newer-schema tests continue to pass.

Effect tests verify cancellation finalizers, timer disposal, serialized saves, uncertain commits, conflicts, invalid draft retention, timeout cleanup, no replacement before process exit, and graceful utility shutdown. Zod tests reject invalid/unknown fields and responses for the wrong operation.

Desktop tests verify light on a fresh profile, persisted dark mode after restart, exact source preservation, default four-line splitting, changing the limit, turning it Off, search, restart persistence, internal library identity regression, failed-write retry, navigation/close guards, preference failure without draft loss, conflict copies, and rejection of another window's settings/song IPC access.

## Reproduce manually

1. Run `bun install`, then `bun run dev -- --profile /absolute/path/to/disposable-profile`. Expect light mode even if the OS uses dark appearance.
2. Click New song and enter a title. Paste:

   ```text
   [Verse 1]
   One
   Two
   Three
   Four
   Five
   --
   Six
   [Chorus]
   Chorus line one
   Chorus line two
   ```

3. With the default four-line limit, expect Verse 1 slides One–Four, Five, and Six, plus one Chorus slide. The textbox must remain unchanged.
4. Set Lines per slide to 2. Expect five total slides. Disable Automatically split slides; expect three. Blank lines count and explicit -- boundaries stay in place.
5. Use `\--` or `\[Chorus]` on a lyric line to include a literal marker. Inspect the breakdown, then wait for Saved.
6. Switch to dark mode, quit, reopen the same profile and open the song. Expect the saved theme, source and splitting option.
7. Enter `[]` as a heading. Expect an error and retained source; switching routes or closing must not discard it. Correct the heading and retry.
8. Follow the README storage-fault harness on the disposable profile. Failed saves must keep the draft open; recovery and Retry must save it.
9. Package with `bun run package:mac`, launch the executable above with a disposable profile, and repeat. To run automation against it, set BADI_EXECUTABLE to its absolute path and run `bunx playwright test`.

## Compatibility and limits

Existing songs migrate with auto-splitting Off. Backups precede migration; do not bypass newer-schema refusal to downgrade. Appearance lives separately in profile preferences. Source edits can rearrange or remove sections/slides directly; whole-song deletion and import remain unimplemented. Force Quit can lose an unacknowledged draft. Effect remains deliberately pinned to the requested release candidate. This is not a production-readiness claim.

## Single-library follow-up

Removed the library-name screen, /settings route and renderer rename API. Replaced obsolete rename UI tests with checks for absent rename controls, preserved internal library identity, profile isolation, and song flushing on normal close. Native compatibility tests retain coverage of historical library metadata. Song switching and failure/retry remain covered.

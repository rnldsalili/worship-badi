# Compact desktop workspace verification

Implemented as a UI refinement after E01. No schema, IPC, dependency, parsing or save-behavior changes were introduced.

## Delivered layout

- A 44px header with wordmark and icon-only theme toggle; duplicate Songs navigation removed.
- A 224px sidebar, narrowing to 196px below 760px, with 36px single-line song rows and full-title tooltips.
- Compact title/status row, 28–30px controls, 12px panel padding and 14px lyrics at 1.5 line height.
- Lyrics fill the remaining editor height with a 220px minimum.
- At 1100px and above, the 240px breakdown pane scrolls beside lyrics. Below that width, a collapsed disclosure shows section/slide counts in its summary.
- Formatting help is collapsed with the splitting controls. Errors and Retry remain visible. Promotional captions, oversized headings, duplicate autosave copy and obsolete settings/per-slide styles were removed.

## Verification

Environment: macOS 26.6.2, Apple M5 ARM64, Electron 44.3.0. Existing development/runtime versions remain unchanged.

| Check | Result |
| --- | --- |
| Formatting, lint, typecheck and build | Passed |
| Full suite: 25 portable + 8 native + 9 desktop tests | Passed |
| macOS ARM64 packaging | Passed |
| Packaged desktop suite | Passed |
| Layout detector on consolidated styles | No findings |
| Light/dark at 640 × 480, 960 × 680 and 1280 × 800 | Passed |
| Header height, horizontal overflow, minimum textarea height, pane fit | Passed |
| Wide breakdown versus narrow disclosure; expand/collapse and counts | Passed |
| Long title tooltip, long lyrics, empty state and keyboard tab order | Passed |
| Save failure, Retry, song switching, normal close, restart and theme persistence | Passed |
| Windows execution | Not run |
| Signing/notarization and physical presentation displays | Not run |

Checks used real Electron windows. The first inspection exposed a wide-pane sizing issue; constraining the wide grid row fixed parent overflow while retaining independent scrolling. Review was performed in this task without an independent reviewer.

Screenshots are regenerated as `test-results/compact-{light,dark}-{640,960,1280}.png`, plus `compact-empty.png`. The native database/persistence tests remain unchanged. Existing Rollup annotation notices and Playwright environment warnings remain informational.

## Manual reproduction

1. Run `bun run dev -- --profile /absolute/path/to/disposable-profile`. Expect a compact header and a clear empty song list.
2. Create a song with a long title and several sections. Verify the title truncates only in the library list and its tooltip shows the full text.
3. At 960 × 680, type and scroll lyrics; expand the breakdown below, then collapse it. Counts remain visible.
4. Widen to 1280 × 800. Verify the breakdown appears on the right, scrolls independently, and the textbox uses the available height.
5. Reduce to 640 × 480. Verify no horizontal scrolling, accessible controls and a usable textbox. Expand formatting help and verify the editor can scroll when necessary.
6. Repeat in dark mode. Tab from title through the splitting checkbox, line input, formatting help and lyrics.
7. Make an invalid title or use the existing storage-fault harness. Verify Not saved and Retry, with no discarded draft when changing songs or closing.
8. Run `bun run package:mac` and repeat using the packaged app outside the dev server.

Compact density is the default, not an additional preference. Light/dark choices and all saved songs remain intact.

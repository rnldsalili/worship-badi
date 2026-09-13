# L02 verification record

Historical version 0.2.0 evidence. The per-slide UI was replaced in [E01](editor-refinement-verification.md).

**Status:** Ready for verification. Application version 0.2.0 on `feat/l02-song-editor`, 2026-09-13. L03 and later milestones remain Not started.

## Environment and deliverable

The same macOS ARM64 environment as [L01](l01-verification.md): macOS 26.6.2, Apple M5, 32 GiB RAM, Electron 44.3.0 / bundled Node 24.20.0 / native ABI 149. No dependencies were added or upgraded.

The packaged executable is `apps/desktop/dist/mac-arm64/Worship Badi.app/Contents/MacOS/Worship Badi`. The app now opens on Songs; Library settings is available in the header. Existing L01 profiles migrate automatically with a SQLite-aware backup. The old L01 app refuses the newer schema.

## Recorded checks

| Check | Observed | Result |
| --- | --- | --- |
| `bun run format:check` | All matched files formatted | Passed |
| `bun run lint` | No diagnostics | Passed |
| `bun run typecheck` | Workspace and tool configuration types checked | Passed |
| `bun run test` | 15 portable tests, 6 Electron-native database tests, 7 desktop scenarios | Passed |
| `bun run build` | Main, utility, preload and renderer bundles produced | Passed |
| `bun run package:mac` | Version 0.2.0 ARM64 bundle with migrations/native SQLite produced | Passed |
| Packaged desktop suite | All 7 desktop scenarios passed outside the dev server | Passed |
| UI inspection | Confirmed split layout at 960 × 648 and 640 × 480 content viewports, independent scrolling, labelled fields and ordering controls | Passed |
| L01 profile upgrade | Original library name/ID preserved, empty song list, backup created | Passed |
| Simulated offline song workflow | Create/edit, search, save and restart succeeded with Playwright context networking disabled | Passed |
| Physical networking disconnected | Host network interfaces were not changed | Not run |
| Windows workflow | Updated to run all tests and packaged scenarios; no Windows runner executed here | Not run |
| Signing/notarization | Local unsigned bundle only | Not run |
| Physical displays, video, two-hour session | No audience/media implementation in L02 | Not run |

Review was performed within the implementation task; no independent reviewer was dispatched. Playwright's NO_COLOR/FORCE_COLOR warning and packaging's default-icon/signing notices remain informational.

## Automated behavior covered

- Title and lyric Unicode preservation, trimming of titles/section names, literal substring search, ordered sections/slides, persistence after reopening.
- Empty/invalid titles, malformed structures, duplicate IDs, mismatched revisions and wrong-library saves are rejected.
- A failing SQL trigger rolls back a song update; committed data remains unchanged.
- Rapid saves use the previous committed revision, preserve newer drafts, and recover from a lost acknowledgement without duplicating a committed change.
- A conflict remains unsaved even if the user reverts to the formerly acknowledged title. Content identity ignores property insertion order.
- The real app creates Manual Song with Verse 1 slides Beta/Alpha and Chorus slide Gamma 敬拜, searches lyrics, clears search, restarts, and restores content.
- Route navigation flushes a recent edit before its debounce. Write failures block route changes and normal close while preserving the draft; Retry recovers.
- Saving a conflicted local draft as a new song preserves both versions.
- A second real window cannot read/update settings or list/get/save songs through the application preload.
- All L01 persistence, invalid-input, sender, migration and failure scenarios continue to pass.

## Reproduce manually

1. Run `bun install`, then `bun run dev -- --profile /absolute/path/to/disposable-profile`. Expect Songs with an empty list, no login.
2. Click **New song**. Set the title to **Manual Song**. In Verse 1 slide 1 enter **Alpha**. Add a slide and enter **Beta**.
3. Move slide 2 up. Expect Beta before Alpha. Add a section, rename it **Chorus**, and enter **Gamma 敬拜** in its first slide. Wait for Saved.
4. Search **Manual**, then **Gamma**, then **敬拜**. Expect Manual Song each time. Search an absent phrase; expect No matching songs. Clear the field; expect the library list.
5. Quit and reopen the same profile. Open Manual Song and confirm title, section names, slide text and order.
6. Change the title and immediately open Library settings. Return to Songs; expect the newest title. Rename the library and switch back; expect settings autosave to remain functional.
7. With a saved song open, run `bun run scripts/storage-fault.mjs /absolute/path/to/disposable-profile fail`. Edit the title or lyrics and try switching routes or closing. Expect Not saved, retained text and the editor to remain open.
8. Run the same command with `recover`, then click Retry. Expect Saved. A blank title must likewise block navigation until corrected.
9. Run `bun run package:mac` and launch the packaged executable with a disposable profile. Repeat steps 2–8. Test actual network disconnection separately if available.

The failure harness affects both settings and song inserts/updates and is not shipped inside the app. It uses Electron's native SQLite runtime. Automated screenshots are regenerated in `test-results/songs-desktop.png` and `test-results/songs-small.png`; traces are retained on failures.

## Remaining limitations

No preview, live output, song deletion, section/slide removal, import, media, sync or durable draft journal is implemented. Force Quit can lose an unacknowledged draft. Search uses a normalized substring scan; very large libraries have not been performance-qualified. See [song contracts](../architecture/songs.md) for payload bounds and conflict behavior.

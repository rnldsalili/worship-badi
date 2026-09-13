# L01 verification record

Historical version 0.1.0 evidence. See [L02 verification](l02-verification.md) for the current song-enabled app.

**Status:** Ready for verification. Implemented in application version 0.1.0 on branch `feat/l01-persistent-settings`, 2026-09-13. Later tasks remain Not started.

## Environment and deliverable

- macOS 26.6.2, build 25G83; Apple M5, ARM64; 32 GiB RAM.
- Node development runtime 22.23.1. Bun reports 1.4.0; install output identifies 1.4.0-canary.1 (862a2851b).
- Electron 44.3.0; bundled Node 24.20.0; Chromium 152.0.7977.78; native module ABI 149; better-sqlite3 13.0.3.
- Packaged executable: `apps/desktop/dist/mac-arm64/Worship Badi.app/Contents/MacOS/Worship Badi`.
- Desktop capture: 960 × 648 CSS content pixels at device scale 2; smaller viewport: 640 × 480. Physical display resolution/refresh rate was not recorded.
- Review performed in the implementation task; no independent reviewer was dispatched.

## Recorded checks

| Check | Observed | Result |
| --- | --- | --- |
| `bun install --frozen-lockfile` | No lockfile changes; Electron native rebuild completed | Passed |
| `bun run format:check` | All matched files formatted | Passed |
| `bun run lint` | No lint diagnostics | Passed |
| `bun run typecheck` | Four workspaces and root tool configurations checked | Passed |
| `bun run test` | 8 portable tests, 4 Electron-native database tests, 4 desktop scenarios | Passed |
| `bun run build` | Main, utility, sandboxed preload and renderer bundles produced | Passed |
| `bun run package:mac` | macOS ARM64 app bundle produced with native SQLite and migration resources | Passed |
| Packaged Playwright suite | All 4 desktop scenarios passed using the packaged executable, with no dev server | Passed |
| Development launch and keyboard editing | Ran the documented dev command with an absolute profile; entered Manual Test Library, quit, reopened, and observed that exact name | Passed |
| Simulated offline operation | Playwright disabled network access for the app context; name edit and restart persistence succeeded | Passed |
| Actual OS networking disconnected | Network interfaces were not changed on the user's machine | Not run |
| Desktop, small-window and error-state inspection | Labels, save status, input focus, retained failed draft, Retry and normal scrolling inspected | Passed |
| Windows CI packaging and native SQLite | Workflow added; no Windows runner was executed in this session | Not run |
| Physical displays, video and two-hour session | L01 has no audience/media features; hardware qualification remains later | Not run |
| Signing/notarization | Local unsigned bundle only | Not run |

The tests cover whitespace and Unicode names, malformed payloads, exact operator/top-frame authorization, write serialization, delayed acknowledgements, uncertain writes, failed-write retention/retry, close flushing, isolated profiles, restart persistence, rollback with a WAL-aware backup, and refusal of newer schemas without modifying their bytes.

The desktop failure scenario installs a real SQLite trigger that rejects writes. It verifies that the UI retains the draft, Close stays open, and the committed name remains unchanged. Removing the trigger and clicking Retry persists the draft. A second real window loading the application preload receives UNAUTHORIZED for reads and updates.

Test-run diagnostics included Playwright's NO_COLOR/FORCE_COLOR environment warning. Packaging reports the default Electron icon and intentionally skipped signing. These are not test failures.

## Reproduce manually

1. Install prerequisites from the [setup README](../../README.md). Run `bun install`, then `bun run dev -- --profile /absolute/path/to/disposable-profile`. Expect a settings window without login.
2. Set Library name to **Manual Test Library**. Expect Saving, then Saved. Quit and reopen with the same profile; expect the exact name.
3. Change the name and immediately close the window. Reopen; expect the latest name. Enter only spaces and close; expect the window to remain open with the draft and a clear error. Enter a valid name to recover.
4. Use the README's `storage-fault.mjs` commands on that disposable profile. Expect Not saved, retained text, and blocked close during the fault; expect Saved after recovery and Retry.
5. Run `bun run package:mac` and launch the executable above with a new disposable profile, outside the dev server. Repeat steps 2–4. Expect no native-module or utility-entrypoint failures.
6. Disconnect networking if you choose to test the physical condition, then repeat edit/restart. Record that observation separately from the automated simulated-offline result.
7. On Windows x64, follow `package:win` and the packaged launch commands. Attach the CI URL or record Not run until a runner executes.

Automated screenshots are regenerated under `test-results/settings-desktop.png`, `settings-small.png`, and `settings-error.png`. The storage tests create and remove their own temporary fixtures. The manual development profile used in this session was `/tmp/badi-l01-dev-check`.

## Remaining limitations

No songs, audience output, Bible import, synchronization, draft journal, installer, custom application icon, or distribution signing is implemented. Forced termination can lose changes that were not acknowledged as Saved. The app is an L01 development increment, not a production-readiness claim.

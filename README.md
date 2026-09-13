# Worship Badi

An offline worship preparation and presentation desktop app. **L01 and L02 are implemented:** persistent library settings plus a text-based song editor, title/lyric search, automatic/manual slide splitting, autosave and restart persistence. Preview and audience presentation are next.

## Develop

Prerequisites: Bun 1.4.0, Node.js 22.23.1 (see `.nvmrc`), and macOS ARM64 or Windows x64. Native dependency rebuilds may require Xcode Command Line Tools on macOS or Visual Studio C++ build tools on Windows. Installation needs networking; using the installed app does not.

```sh
bun install
bun run dev -- --profile /absolute/path/to/disposable-profile
```

Use an absolute profile path. Omitting `--profile` uses Electron's application user-data directory. The override works in development and packaged builds and keeps tests away from your normal library. One app instance may own a profile at a time.

Bun installs dependencies and runs scripts; Electron's bundled Node.js executes the app. The postinstall step rebuilds better-sqlite3 for Electron. Only Electron and esbuild dependency lifecycle scripts are trusted. better-sqlite3 is explicitly rebuilt by electron-builder; do not rebuild it for ordinary Node or Bun.

## Check

```sh
bun run typecheck
bun run lint
bun run format:check
bun run test
bun run build
```

`bun run format` applies formatting. `test` runs portable unit tests, native SQLite tests using Electron's Node runtime, and Playwright tests of the real desktop app. The desktop tests require a graphical session. Test profiles are temporary; traces and screenshots are under `test-results/`.

## Package and launch

On macOS ARM64:

```sh
bun run package:mac
"apps/desktop/dist/mac-arm64/Worship Badi.app/Contents/MacOS/Worship Badi" --profile /absolute/path/to/disposable-profile
```

The bundle is unsigned for local verification. Signing, notarization, custom distribution artwork, and installers remain later work.

On Windows x64:

```powershell
bun run package:win
& "apps/desktop/dist/win-unpacked/Worship Badi.exe" --profile "C:\Temp\worship-badi-l01"
```

To exercise the packaged app with the same tests, set `BADI_EXECUTABLE` to its absolute executable path, then run `bunx playwright test`. Windows CI does this after packaging and also runs the Electron-native database tests. Automatic triggers are temporarily disabled; run **Desktop checks** manually from GitHub Actions using **Run workflow**. A configured workflow is not proof that Windows checks ran.

## Create and edit songs

The app opens in **light mode** on **Songs**. Use the header's **Dark mode / Light mode** toggle to change appearance; your choice is saved per profile.

Click **New song**, enter its title, and write the whole song in **Lyrics**:

```text
[Verse 1]
First line
Second line
--
Third line
Fourth line
[Chorus]
Chorus line one
Chorus line two
```

Each [Section name] starts a section; repeated names and custom names are supported. A standalone -- forces a slide break. New songs automatically split at four entered lines per slide. Change **Lines per slide** (1–20), or turn automatic splitting Off. Blank lines count; visual wrapping does not. The read-only **Slide breakdown** shows the result.

Prefix literal marker lines with a backslash: `\--` or `\[Chorus]`. Double a leading backslash. Empty sections/slides are supported. A final newline represents an entered blank line.

Raw textbox content is preserved on save. Existing songs are converted automatically with their original boundaries and automatic splitting Off. The migration backs up the database first; older app versions refuse the newer schema.

Wait for **Saved**, or use **Save now**. Opening another song, opening settings, and normal Close/Quit flush the draft first. A failed save keeps the editor open with your text and **Retry**. If another version was committed, **Save as new song** preserves your draft as a separate song.

Select **Library settings** in the header to rename the local library. Preview and live output are not implemented yet. See [editor syntax and workflow contracts](docs/architecture/editor-workflows.md).

## Settings and recovery

The app creates **My Library** on first launch. Names retain Unicode and internal spaces, with surrounding whitespace trimmed. Blank names remain visible as an unsaved draft. Autosave waits 300 ms; **Saved** appears only after a committed result. **Save now** flushes immediately.

Normal Close/Quit flushes pending changes and stays open if a save fails. A failed save retains the draft and exposes **Retry**. Force Quit, process crashes, or power loss can lose an unacknowledged draft; no durable draft journal exists yet.

Storage is `<profile>/library.sqlite`, with SQLite WAL sidecars. Migrations create SQLite-aware `.bak` files alongside existing databases before applying transactional changes. Newer schemas are refused, and failed migrations preserve the original data. Do not delete or replace a real library to resolve an error. Preserve the profile and backups before troubleshooting.

For reproducible failed-write checks **on a disposable profile only**, open the app once, then run:

```sh
bun run scripts/storage-fault.mjs /absolute/path/to/disposable-profile fail
# Edit the name. Expect Not saved; closing stays open and preserves the draft.
bun run scripts/storage-fault.mjs /absolute/path/to/disposable-profile recover
# Click Retry. Expect Saved.
```

The harness installs/removes SQLite triggers for settings and song inserts/updates using Electron's runtime. It is not part of the packaged app and does not delete data.

See [documentation](docs/README.md), [settings contracts](docs/architecture/settings.md), and [L01 evidence](docs/testing/l01-verification.md), and [current editor verification and manual checks](docs/testing/editor-refinement-verification.md).

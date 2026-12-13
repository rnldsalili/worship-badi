# Platform

Read when: code that calls the operating system (dates, times, locale, window tweaks, PDF pages, relaunch, OS version), `cfg(target_os)`, the Windows port, adding an OS. Related: [architecture.md](architecture.md), [development.md](development.md#windows-cross-check), [i18n.md](i18n.md#choosing-the-language).

## State

| OS | State |
|---|---|
| macOS | Shipping; every feature |
| Windows x86_64 | In progress: compiles (cross-checked from a Mac, see [development](development.md#windows-cross-check)), never run yet. Video, PDF slides and print are off until their backends land |
| Linux | Planned: lands as `src/platform/linux.rs` ([checklist](#add-an-os)) |

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| Picking the OS | [platform/mod.rs](../../src/platform/mod.rs) | `cfg` picks one file and re-exports its names; shared `DateStyle` and `now()`; the guard test |
| macOS | [platform/macos.rs](../../src/platform/macos.rs) | Foundation dates and locale, AppKit window tweaks, Core Graphics PDF pages, `sw_vers`, the `/bin/sh` relaunch, Preview, the speech bundle check. The reference for every function's contract |
| Windows | [platform/windows.rs](../../src/platform/windows.rs) | Win32 locale and time zone APIs (`GetDateFormatEx`, `GetTimeFormatEx`, `GetLocaleInfoEx`…), `RtlGetVersion`, GPUI's `cx.restart()`; window tweaks are no-ops; PDF pages error |
| Every other OS | [platform/other.rs](../../src/platform/other.rs) | Portable fallbacks: SQLite `strftime(…, 'localtime')` for the time zone, fixed ISO formats, `LANG` for the language; every feature off |
| Video backend | [video.rs](../../src/video.rs) (macOS), [video_none.rs](../../src/video_none.rs) (draws black, plays nothing) | Picked by the `cfg_attr(… path = …)` on `mod video` in [main.rs](../../src/main.rs) |
| Print's PDF writer | [print/pdf.rs](../../src/operator/print/pdf.rs) (Core Text), [print/pdf_none.rs](../../src/operator/print/pdf_none.rs) (errors) | Picked the same way on `mod pdf` in [print/mod.rs](../../src/operator/print/mod.rs) |

## Current contracts

- **Only `src/platform/` and the backend siblings touch the OS.** Shared code calls `crate::platform::…` and reads feature consts instead of using `cfg`.
- **Plain data at the boundary:** Unix seconds (`f64`), locale tags as `&str`, `String`, paths, GPUI `&Window`/`&App`, `image::RgbaImage`. Never `NSDate`, `NSLocale`, `Retained<_>` or `windows` types in a signature.
- **Locale argument:** `None` = the system's own locale with the user's preferences (24-hour clock); `Some(tag)` comes from `i18n::formatter_locale()` ([i18n](i18n.md#choosing-the-language)). The stage and listener clocks pass `None`. Windows falls back to the user's default locale when a tag is unknown to it.
- **Feature consts** in each OS file: `SPEECH`, `VIDEO`, `PDF_SLIDES`, `PRINT`. macOS: all true. Windows and other: all false. `SPEECH` stays false on Windows for good: its recognizer needs online mode and the app sends nothing anywhere.
- Where they are read: `SPEECH` hides every Sermon Listener entry point and captions ([listener](../features/listener.md#recognition)); `MediaKind::available` (the media bin refuses PDFs, videos and audio it can't show or play); `VIDEO` greys out the theme editor's Video background tab with a tooltip; `PRINT` drops *Print…* from the palette, the services menu and the shortcuts sheet, and ⌘P's `open_print` answers with a notice. Read the const, never the OS. Not yet gated: media from a service package draws black or stays silent; the media bin's empty state still names videos and PDFs.
- **`MAC_CONVENTIONS`** (macOS true, else false): Mac key labels (⌘⇧O) and Mac words (this Mac, the Mac's language, Preview) versus Ctrl+Shift+O and neutral words ([ui](ui.md#key-bindings), [i18n](i18n.md#writing-strings-in-code)); also binds ⌘Q only on the Mac.
- **Windows-only choices:** the library lives in `dirs::data_local_dir()` (Local AppData, not Roaming; the same folder as before on macOS); the C runtime links statically ([.cargo/config.toml](../../.cargo/config.toml)); relaunch is `cx.restart()`, which waits for the old process and keeps the environment (`WORSHIP_BADI_DB`).
- Unverified on Windows: every window tweak (`cover_screen`, `keep_aspect`, `keep_drawing`, `borderless`) is a no-op whose `shortcut:` comment says what to check in a Windows VM.

## Change safely

- **Guard test** `platform::tests::os_code_stays_behind_the_seam` scans `src/` for `objc2`, `windows::`, `target_os`, `cfg(windows`, `cfg(unix` outside the allowlist written in the test (this folder, the backend siblings, the lines that pick them, print layout's dead-code allow, `#[cfg(unix)]` below a file's `#[cfg(test)]`). Keep the allowlist short; move the code instead.
- **A new OS call:** add the function with the same signature to `macos.rs`, `windows.rs` and `other.rs`. Trap: on macOS and Windows `other.rs` builds only in tests and nothing calls it, so a function missing there fails only the Linux build.
- `other.rs` stays dependency-free portable Rust (it compiles in tests on every OS, `allow(dead_code)` there). Its test checks the fixed formats.
- A backend file (`video*.rs`, `pdf*.rs`) keeps the public API of its sibling. `video.rs` must not use `crate::` paths ([AGENTS.md](../../AGENTS.md#stack-and-implementation-rules)); `tests/video.rs` and `examples/video_demo.rs` build only on macOS (an empty `main` elsewhere).
- New user-visible text about a missing feature says "on this system", never an OS name ([i18n](i18n.md)).

## Add an OS

1. Copy `other.rs` to `<os>.rs`; in `mod.rs` add its `cfg(target_os = …)` pair and leave it out of `other`'s `cfg`.
2. Set its feature consts to what really works, then replace fallbacks with real calls (Linux can reuse macOS's `/bin/sh` relaunch loop).
3. A real video or PDF backend: change the `cfg_attr` on its `mod` line and the matching line in the guard test's allowlist.
4. OS crates go in a `[target.'cfg(target_os = …)'.dependencies]` section of `Cargo.toml`, preferring versions already in `Cargo.lock`; add a CI job beside the Windows one in [ci.yml](../../.github/workflows/ci.yml).
5. Update the state table above and the `AGENTS.md` stack line.

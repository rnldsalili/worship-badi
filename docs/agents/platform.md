# Platform

Read when: code that calls the operating system (dates, times, locale, window tweaks, PDF pages, print fonts, relaunch, OS version, one running copy), `cfg(target_os)`, the Windows port, adding an OS. Related: [architecture.md](architecture.md), [development.md](development.md#windows-cross-check), [i18n.md](i18n.md#choosing-the-language).

## State

| OS | State |
|---|---|
| macOS | Shipping; every feature |
| Windows x86_64 | In progress: compiles (cross-checked from a Mac, see [development](development.md#windows-cross-check)), CI runs its tests, never run by hand yet. PDF slides, print, video and audio (Media Foundation) are on, unverified in a VM |
| Linux | Planned: lands as `src/platform/linux.rs` ([checklist](#add-an-os)); print already works through `other.rs` |

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| Picking the OS | [platform/mod.rs](../../src/platform/mod.rs) | `cfg` picks one file and re-exports its names; shared `DateStyle` and `now()`; the guard test |
| macOS | [platform/macos.rs](../../src/platform/macos.rs) | Foundation dates and locale, AppKit window tweaks, Core Graphics PDF pages, `sw_vers`, the `/bin/sh` relaunch, Preview, the speech bundle check. The reference for every function's contract |
| Windows | [platform/windows.rs](../../src/platform/windows.rs) | Win32 locale and time zone APIs (`GetDateFormatEx`, `GetTimeFormatEx`, `GetLocaleInfoEx`…), `RtlGetVersion`, GPUI's `cx.restart()`, the named pipe behind `claim_instance`, PDF pages through WinRT `Windows.Data.Pdf`; window tweaks are no-ops |
| One running copy, OS-free half | [platform/instance.rs](../../src/platform/instance.rs) | `instance_name` (per user and library, FNV-1a so every build agrees), `encode_message`/`decode_message` (URL lines, 64 KiB cap); unit-tested on every OS |
| Every other OS | [platform/other.rs](../../src/platform/other.rs) | Portable fallbacks: SQLite `strftime(…, 'localtime')` for the time zone, fixed ISO formats, `LANG` for the language; print on, every other feature off |
| Video backend | [video.rs](../../src/video.rs) (macOS), [video_windows.rs](../../src/video_windows.rs) (Media Foundation, [rendering](rendering.md#windows-backend)), [video_none.rs](../../src/video_none.rs) (draws black, plays nothing) | Picked by the `cfg_attr(… path = …)` lines on `mod video` in [main.rs](../../src/main.rs) |
| Print's PDF writer | [print/pdf.rs](../../src/operator/print/pdf.rs) (Core Text), [print/pdf_portable.rs](../../src/operator/print/pdf_portable.rs) (cosmic-text + krilla, every other OS; no OS calls) | Picked the same way on `mod pdf` in [print/mod.rs](../../src/operator/print/mod.rs); macOS tests build the portable one too ([print](../features/print.md)) |

## Current contracts

- **Only `src/platform/` and the backend siblings touch the OS.** Shared code calls `crate::platform::…` and reads feature consts instead of using `cfg`.
- **Plain data at the boundary:** Unix seconds (`f64`), locale tags as `&str`, `String`, paths, GPUI `&Window`/`&App`, `image::RgbaImage`. Never `NSDate`, `NSLocale`, `Retained<_>` or `windows` types in a signature.
- **Locale argument:** `None` = the system's own locale with the user's preferences (24-hour clock); `Some(tag)` comes from `i18n::formatter_locale()` ([i18n](i18n.md#choosing-the-language)). The stage and listener clocks pass `None`. Windows falls back to the user's default locale when a tag is unknown to it.
- **Feature consts** in each OS file: `SPEECH`, `VIDEO`, `PDF_SLIDES`, `PRINT`. macOS: all true. Windows: `VIDEO`, `PDF_SLIDES` and `PRINT`. Other: `PRINT`. `SPEECH` stays false on Windows for good: its recognizer needs online mode and the app sends nothing anywhere.
- `UI_FONT_FAMILY`: the family hand-outs print in where Core Text doesn't (Windows: Segoe UI; other: Noto Sans; macOS: test builds only).
- Where they are read: `SPEECH` hides every Sermon Listener entry point and captions ([listener](../features/listener.md#recognition)); `MediaKind::available` (the media bin refuses PDFs, videos and audio it can't show or play); `VIDEO` greys out the theme editor's Video background tab with a tooltip; `PRINT` drops *Print…* from the palette, the services menu and the shortcuts sheet, and ⌘P's `open_print` answers with a notice. Read the const, never the OS. Not yet gated: media from a service package draws black or stays silent (on Linux, and on Windows N editions without Media Foundation); the media bin's empty state still names videos and PDFs.
- **`MAC_CONVENTIONS`** (macOS true, else false): Mac key labels (⌘⇧O) and Mac words (this Mac, the Mac's language, Preview) versus Ctrl+Shift+O and neutral words ([ui](ui.md#key-bindings), [i18n](i18n.md#writing-strings-in-code)); also binds ⌘Q only on the Mac.
- **Windows-only choices:** the library lives in `dirs::data_local_dir()` (Local AppData, not Roaming; the same folder as before on macOS); the C runtime links statically ([.cargo/config.toml](../../.cargo/config.toml)); relaunch is `cx.restart()`, which waits for the old process and keeps the environment (`WORSHIP_BADI_DB`).
- **One running copy per library:** `claim_instance(library, urls, later)` runs in `main` after `diag::init` and **before** the staged restore and `Db::open` ([architecture](architecture.md#flow--state)). True: this process is the copy, and later launches' URLs arrive on `later` (an empty list, from a launch with no link, = bring the window to the front; a link never takes the focus). False: the running copy has the URLs; `main` exits without touching the library. macOS: always true (the OS keeps one copy and delivers links through GPUI's `on_open_urls`). Windows: the pipe below. `other.rs`: always true, sends nothing (a `shortcut:`).
- **Windows pipe:** `\\.\pipe\worship-badi-<hash>` of `USERNAME` and the lowercased absolute library path, so a `WORSHIP_BADI_DB` scratch library runs beside the real one. One instance (`FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`, default DACL: other users can't write). The loser of a race connects, checks the server is in its own session, calls `AllowSetForegroundWindow`, writes, and waits in `FlushFileBuffers` until it is read. A crashed copy leaves no stale pipe (the name dies with its last handle); a hung one still accepts on its pipe thread. GPUI never calls `on_open_urls` or brings a window forward on its own on Windows (`activate` is a no-op).
- **Windows executable:** release builds use the `windows` subsystem (no console; debug keeps it for logs). [build.rs](../../build.rs) embeds the icon and version info; GPUI already links the manifest (per-monitor-v2 DPI, common controls 6, `asInvoker`), and an `.exe` takes only one ([release](../release.md#windows)).
- **Trap: never link `mfplat.dll`** (or another Media Foundation DLL). Windows N editions lack it and a static import stops the app from starting; `video_windows.rs` loads it with `LoadLibraryExW` and calls only the functions it found. Check with `llvm-readobj --coff-imports` on a cross-built exe after adding a Media Foundation call.
- **WinRT threads:** `Windows.Data.Pdf` calls block on `join`, allowed only in the multithreaded apartment. GPUI's background threads join it on their own; the UI thread is an STA (OLE), so `pdf_pages` runs on a thread of its own (package import probes on the UI thread) and `render_pdf` must stay on a background thread. The model is written above the functions.
- Unverified on Windows: every window tweak (`cover_screen`, `keep_aspect`, `keep_drawing`, `borderless`) is a no-op whose `shortcut:` comment says what to check in a Windows VM; the PDF backend's password error, crop box and rotation handling (listed in a comment there).

## Change safely

- **Guard test** `platform::tests::os_code_stays_behind_the_seam` scans `src/` for `objc2`, `windows::`, `target_os`, `cfg(windows`, `cfg(unix` outside the allowlist written in the test (this folder, the OS backend files, the lines that pick them, the line that builds the portable PDF writer in macOS tests, `main.rs`'s `windows_subsystem` line, `#[cfg(unix)]` below a file's `#[cfg(test)]`). Keep the allowlist short; move the code instead.
- **A new OS call:** add the function with the same signature to `macos.rs`, `windows.rs` and `other.rs`. Trap: on macOS and Windows `other.rs` builds only in tests and nothing calls it, so a function missing there fails only the Linux build.
- `other.rs` stays dependency-free portable Rust (it compiles in tests on every OS, `allow(dead_code)` there). Its test checks the fixed formats.
- A backend file (`video*.rs`, `pdf*.rs`) keeps the public API of its sibling. The video files must not use `crate::` paths ([AGENTS.md](../../AGENTS.md#stack-and-implementation-rules)); `tests/video.rs` and `examples/video_demo.rs` build on macOS and Windows (an empty `main` elsewhere).
- New user-visible text about a missing feature says "on this system", never an OS name ([i18n](i18n.md)).

## Add an OS

1. Copy `other.rs` to `<os>.rs`; in `mod.rs` add its `cfg(target_os = …)` pair and leave it out of `other`'s `cfg`.
2. Set its feature consts to what really works, then replace fallbacks with real calls (Linux can reuse macOS's `/bin/sh` relaunch loop).
3. A real video or PDF backend: change the `cfg_attr` on its `mod` line and the matching line in the guard test's allowlist.
4. OS crates go in a `[target.'cfg(target_os = …)'.dependencies]` section of `Cargo.toml`, preferring versions already in `Cargo.lock`; add a CI job beside the Windows one in [ci.yml](../../.github/workflows/ci.yml). Print's tests need the family in `UI_FONT_FAMILY` and a Hangul font installed (Linux: `fonts-noto-core`, `fonts-noto-cjk`).
5. Update the state table above and the `AGENTS.md` stack line.

**Linux will need:** a `claim_instance` on a Unix socket in `$XDG_RUNTIME_DIR` (per user, mode 0700) named by `instance_name` with the same message framing, replacing `other.rs`'s claim-always (library paths are case-sensitive there, so don't lowercase); a `.desktop` file with `MimeType=x-scheme-handler/worshipbadi;` and `Exec=worship-badi %u` registered through `xdg-mime`; `main` already takes a link from the arguments.

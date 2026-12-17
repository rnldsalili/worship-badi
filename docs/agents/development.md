# Development

Read when: building, running, testing, linting, formatting, the quality gates, benchmarks and end-to-end tests, a scratch library, the video test, the Windows cross-check and CI, the Linux check in Docker, building on a Windows PC or on Linux, adding a project skill, the landing page in `site/`. Related: [AGENTS.md](../../AGENTS.md).

## Commands

```bash
cargo run --release                          # the app
WORSHIP_BADI_DB=/tmp/wb/library.db cargo run # a scratch library (logs and media/ go beside it)
cargo test                                   # unit tests + the video integration test
cargo clippy --all-targets -- -D warnings    # zero warnings, as CI runs it
cargo run --release --example video_demo -- clip.mp4
python3 -I .agents/skills/quality/qa.py check  # every gate: tests, clippy, docs check, no network crates
python3 -I .agents/skills/quality/qa.py e2e    # scenarios in the real app; `bench`: timings, memory, size
```

- `qa.py`'s commands, verdicts, records and regressions: the [quality skill](../../.agents/skills/quality/SKILL.md). It prints a few lines ending in one verdict; full logs go to `target/qa/`.
- The toolchain in `rust-toolchain.toml` is installed by rustup on first build.
- Use `WORSHIP_BADI_DB` whenever you need to try something in the app without touching the real library.
- The Sermon Listener needs speech and microphone permission, which macOS grants only to the bundled app: try it from `scripts/bundle.sh`'s `target/bundle/Worship Badi.app`; under `cargo run` it refuses with a notice ([listener](../features/listener.md#recognition)). gpui-kit's `speech` feature brings `cpal` (also a direct dependency, same version, for the app's own `Microphone`), `objc2-speech` and `objc2-avf-audio`; no test opens the microphone.
- Release builds (`.app`, `.dmg`, signing, notarizing, the app icon, the release profile): [release runbook](../release.md). Fat LTO makes a `--release` rebuild after any app change take minutes; use a debug build to try a change quickly.

## Windows cross-check

A Mac can check, lint and build the Windows target but never run it ([platform](platform.md)). Needs `rustup target add x86_64-pc-windows-msvc`, `cargo install cargo-xwin` and Homebrew `llvm` + `lld`:

```bash
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cargo xwin check --target x86_64-pc-windows-msvc                   # zero errors, zero warnings
cargo xwin clippy --target x86_64-pc-windows-msvc --all-targets
```

- Debug profile only: GPUI's Windows release build needs `fxc.exe`, which only Windows has. The installer is built on GitHub ([release](../release.md#windows)).
- `build.rs` embeds the `.exe`'s icon with Homebrew's `llvm-rc` (on the `PATH` above); without it a debug build warns and goes on.
- [CI](../../.github/workflows/ci.yml) runs `cargo test` and `cargo clippy --all-targets -- -D warnings` on `windows-latest` (x86_64) and `ubuntu-24.04` (x86_64) for pushes to `main` and `release/**` (hotfixes) and pull requests; macOS is gated locally (`qa.py check`). A test that needs Unix (symlinks, permissions) must carry `#[cfg(unix)]`, which the seam's guard test allows.

## Linux check in Docker

A Mac (or any machine with Docker) compiles, lints and unit-tests the Linux build in an Ubuntu 24.04 container of its own architecture, with CI's packages ([check.sh](../../scripts/linux/check.sh); first run about 20 min, then incremental):

```bash
scripts/linux/check.sh                                   # clippy --all-targets -D warnings, then cargo test --no-run
scripts/linux/check.sh cargo test                        # what CI runs: unit tests, and tests/video.rs through GStreamer
```

- Needs Docker running (`open -ga Docker`). The build lives in named volumes (`worship-badi-linux-*`), never in `target/`; it links with `lld` and no debug info, or Docker Desktop's default 4 GB runs out.
- **Trap: the volumes are shared by every worktree**, each mounted at `/src`, and cargo compares file times: after a check from another worktree with newer files, yours ends in a second having compiled nothing. Seen 2026-12-16. Use a build folder of your own, and delete it afterwards: `scripts/linux/check.sh sh -c 'CARGO_TARGET_DIR=/target/<name> cargo clippy --all-targets -- -D warnings'`.
- No display or sound device: the tests pass there (2026-12-15), the video test into GStreamer's silent sink, but the app never runs, so what needs a window (views, the video ticker, outputs) is compiled only. Say so in a handoff.

## Building on Windows

The commands above work unchanged on a Windows PC (first done on Windows 11 x64, 2026-12; on Windows 11 ARM64 as a native `aarch64-pc-windows-msvc` build in a VM, with the quality framework, 2026-12-14).

- **Needs:** rustup; the Visual Studio 2022 Build Tools with the *Desktop development with C++* workload (the MSVC linker, and the Windows SDK's `rc.exe` for `build.rs` and `fxc.exe` for GPUI's release shaders); `ffmpeg` on the `PATH` for the video test; Python 3 for the docs check and the quality tools (`python -I …`: Windows has no `python3` command). An ARM64 PC also needs the Build Tools' *MSVC ARM64 build tools* component. winget has all four: `Rustlang.Rustup`, `Microsoft.VisualStudio.2022.BuildTools`, `Gyan.FFmpeg`, `Python.Python.3.13`.
- **Trap: Smart App Control** (Windows 11) stops every build script and test binary with `An Application Control policy has blocked this file (os error 4551)`. It has no per-folder exception: it must be off on a build PC (in its evaluation mode it blocked nothing).
- **Trap: a running `worship-badi.exe` is locked**, so the next build fails to link until it quits. To try the app while building, run a copy of `target\debug\worship-badi.exe`.
- **Debug builds and Direct3D's debug layer:** GPUI's debug build asks for it at every launch; where Windows' optional feature *Graphics Tools* is not installed it reports `0x887A002D` and draws without it. [diag.rs](../../src/diag.rs) keeps that one report out of `errors.log` ([architecture](architecture.md#diagnostics)).
- **A VM without a GPU** (the basic display driver) composes about 4 frames a second, and the app draws at that rate: fine for tests and the e2e scenarios, useless for judging a fade.
- **What only a real PC shows:** CI's runner has one display at 100% scale and no sound device. Run `cargo test` on a PC with a scaled display (the PDF test) and speakers (the video test's sound steps), and look at an output on a second display of another scale ([platform](platform.md)).
- Git checks out the `.claude/skills/` symlinks as one-line text files unless symlinks are enabled (Developer Mode and `core.symlinks=true` before cloning); read the `.agents/skills/` copy.

## Building on Linux

The commands above work unchanged (first done on an aarch64 Arch Linux VM under Hyprland, 2026-12). Linux has the platform core, video and PDF slides ([platform](platform.md)); its packages: [release](../release.md#linux).

- **To build** (Debian/Ubuntu names, as CI installs them): `libasound2-dev libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev`, plus a C compiler and `pkg-config`. Arch has them in `alsa-lib fontconfig freetype2 wayland libxkbcommon libxkbcommon-x11 libxcb`. GStreamer is not needed to build (it is loaded at run time); the video test needs it and `ffmpeg`.
- **To run:** the same libraries' runtime packages, a Vulkan driver (`mesa-vulkan-drivers`, Arch `vulkan-*`) or EGL/GLES, and fonts; print's tests need Noto Sans and a Hangul font (`fonts-noto-core fonts-noto-cjk`).
- **Video and audio** (GStreamer 1.20 or later assumed; checked with 1.28). Without these the app still runs: videos and audio are refused or draw black, and the log says why. Debian/Ubuntu · Arch:
  - Needed for any: `gstreamer1.0-plugins-base` (pulls `libgstreamer1.0-0`, `libgstreamer-plugins-base1.0-0`: playbin, appsink, discoverer) · `gstreamer gst-plugins-base-libs`; `gstreamer1.0-plugins-good` · `gst-plugins-good` (the sound sink chooser, MP4/MOV, MP3, WAV, ADTS).
  - Needed for H.264, HEVC and ProRes video and AAC sound (most `.mp4`, `.mov`, `.m4v`, `.m4a`, `.aac`): `gstreamer1.0-libav` · `gst-libav`. Without it only MP3 and WAV play.
  - Needed for `.aif`/`.aiff`: `gstreamer1.0-plugins-bad` · `gst-plugins-bad-libs`.
  - Recommended, for sound on a desktop: `gstreamer1.0-pulseaudio` (PulseAudio and PipeWire's Pulse server; Arch's is in `gst-plugins-good`) or `gstreamer1.0-pipewire` · `gst-plugin-pipewire`, and `gstreamer1.0-alsa` · `gst-plugins-base`. Without a working one, sound goes to a silent sink. Hardware decoding (`gstreamer1.0-vaapi`, VA in plugins-bad) is untested.
  - Simulate a system without plugins: `GST_PLUGIN_SYSTEM_PATH_1_0=<empty dir> GST_REGISTRY_1_0=<temp file>`; hide one decoder: `GST_PLUGIN_FEATURE_RANK=avdec_h265:NONE`.
- **PDF slides:** needed for them, recommended to install: Poppler's command-line tools, `poppler-utils` · `poppler` (Arch's library package carries them). Not needed to build or start; without them the media bin refuses PDFs and says what to install. Uses only `pdfinfo -box -f -l` and `pdftoppm -cropbox -r -f -l` to stdout, options far older than any supported distribution (Ubuntu 22.04 has 22.02); checked with 26.12 only. Hide them for a test with a `PATH` that lacks them.
- **Trap: a VM without a Vulkan driver draws nothing.** GPUI picks the virgl GL adapter there and the window stays black (or white). Mesa's lavapipe works without installing anything: extract Arch's `vulkan-swrast` package somewhere, point `VK_ICD_FILENAMES` at its `lvp_icd.json` (with an absolute `library_path`) and hide the GL adapter with `__EGL_VENDOR_LIBRARY_FILENAMES=/nonexistent.json`.
- **Second displays under Hyprland:** `hyprctl output create headless [NAME]` adds one (`hyprctl output remove NAME` unplugs it; the same name brings back the same display UUID); `grim -o NAME shot.png` looks at it; `hyprctl layers` lists the outputs' layer surfaces (`worship-badi-output`, `worship-badi-badge`).
- `diag.rs` logs errors only; GPUI's adapter choice and other info lines need its level raised in a local build.

## Tests

| Layer | Where | Notes |
|---|---|---|
| Unit | `#[cfg(test)] mod tests` at the bottom of each module | Parsers, queries, migrations, font fitting, theme picking |
| Database | `Db::open_in_memory()` in [db.rs](../../src/db.rs) tests | Its media temp dir (process id and a counter) is emptied first and removed when the `Db` drops (a test-only `Drop`, matched by that name) |
| Translations | `i18n::tests` in [i18n.rs](../../src/i18n.rs) | Every `t!` key in every language, placeholders, no duplicates or unused keys ([i18n](i18n.md#change-safely)) |
| Video | [tests/video.rs](../../tests/video.rs) | `harness = false` in `Cargo.toml`: the players live on the main thread (AVFoundation's run loop; on Windows a COM STA pumping messages, like GPUI's; on Linux it only polls) |
| Benchmarks | [perf.rs](../../src/perf.rs) (`#[cfg(test)] mod perf`) | `#[ignore]` `perf_` tests on generated data, never run by a plain `cargo test`; `qa.py bench` runs them in release and compares with this machine's records. Renaming a metric or changing a generator starts its history over |
| End to end | [app.py](../../.agents/skills/quality/app.py) over the QA channel ([qa.rs](../../src/qa.rs)) | `qa.py e2e`: scripted scenarios in the real app on scratch libraries, asserting on its `state.json` ([E2E.md](../../.agents/skills/quality/E2E.md)) |

- A test's own temp folder is a `package::TempDir` ([package.rs](../../src/package.rs)): a folder an earlier run left under the same name is deleted first, and it goes when the test ends, failed or not. A folder named by process id alone collides with leftovers once ids are reused.
- The video test makes a clip with `ffmpeg`. Without it the test prints `video: skipped` and passes; say so when reporting.
- On Windows it drives Media Foundation: first frame, copied pixels (opaque, not black), looping, play once, pause, seek, end, replay, lengths, failing on garbage and missing files. It also prints `video: skipped` when Media Foundation or a video-capable Direct3D device is missing (Windows Server, N editions, some VMs), and plays sound only where a sound device exists (CI runners have none: `video: audio not played here`). There it plays an audio file once (waiting for it to load first: opening the device takes up to 2 s), replays, pauses and seeks it, plays a video with sound to its end, loops audio and drops it mid-play; the tones are short and quiet, but whoever runs it hears them. Check CI's log for which ran.
- On Linux it drives GStreamer through the same steps (copies at three sizes), always with sound (into a silent sink where there is no device), plus a looping video with sound, an HLS playlist that must connect nowhere, and two reruns of itself with fewer plugins (base and MP4 only: no decoder; none: no GStreamer). It prints `video: skipped` without GStreamer's base plugins. It takes about 25 s.
- No test asserts pixels. For UI or output changes, drive the app (`app.py start`, `send`, `state`, `shot`: [E2E.md](../../.agents/skills/quality/E2E.md)) and read what is live, take a screenshot only for layout or looks, and say in the handoff whether you did.
- `WORSHIP_BADI_QA=<folder>` turns the QA channel on ([qa.rs](../../src/qa.rs)'s module comment is the protocol); `app.py` sets it with a scratch library. The framework (`qa.py`, `app.py`, the channel) is verified on macOS, Windows 11 ARM64 and Linux ARM64 under Hyprland (`selftest`, `check`, `e2e`, `bench`, the driver's commands by hand); [E2E.md](../../.agents/skills/quality/E2E.md#os-verification) says what was and was not checked on each.

## Formatting and lint

- **Do not run `cargo fmt`.** There is no rustfmt config and the code is hand-formatted at about 120 columns; rustfmt would rewrite nearly every file. Format only the lines you touch, like the code around them.
- Clippy with default lints must stay at zero warnings, tests and examples included (`--all-targets`). Run it with `-- -D warnings`: without it clippy exits 0 on warnings, and only CI failed on them.

## Logs while debugging

`crash.log` and `errors.log` sit beside the library file in use ([architecture.md](architecture.md#diagnostics)). Errors are also printed to stderr.

## Project skills

Rule in [AGENTS.md](../../AGENTS.md#project-skills). Current skills live in `.agents/skills/`; `.claude/skills/` holds symlinks to them. `quality` keeps its records (`records/<machine-id>.jsonl`, one per machine) in git and its scratch output in `target/qa/`.

## Landing page

`site/` is the project's web page: one HTML file with its CSS and script inline, fonts and images in `site/public/`, with no build step and no dependencies. It is outside the crate, so the Rust gates do not cover it.

- **Cache rules need content names.** `site/public/_headers` serves `fonts/` and `img/` as immutable for a year and the page as revalidated each visit, so every file there carries the first 8 hex digits of its SHA-256 in its name. After adding or changing a font, an image or the inline CSS or script, run `python3 -I site/assets.py`: it renames the files, rewrites their references in `index.html` and the root `README.md`, and refreshes the CSP hashes (`default-src 'self'` blocks inline code without them). `--check` reports a stale name or hash and changes nothing.
- **Fonts are subsets.** `site/fonts/` keeps the full Google Fonts latin files (not deployed); `python3 -I site/assets.py --fonts` (macOS, with Homebrew's `harfbuzz` and `brotli`) cuts them to ASCII, a few typographic marks and any other character the page holds, then names them. Page text with a new non-ASCII character needs `--fonts` again, or that character falls back to a system font.
- **Its claims must stay true.** The page states the systems it runs on (Mac, Windows and Linux) with their minimum versions, the install steps for an unsigned app on each, which features need a Mac (Sermon Listener, live captions), the languages, the import formats and the privacy promise. When the app changes one of these, change `site/public/index.html` in the same change.
- **No third-party requests.** Fonts and images are self-hosted and the page's CSP is `default-src 'self'`: no analytics, embeds or CDN links.
- Screenshots in `site/public/img/` come from the real app on a scratch library holding public-domain content only.
- **The link preview repeats the page.** `site/public/img/social-banner.<hash>.png` (1200×630, the `og:image`) is exported from the Penpot file `worship-badi`, page *Social banner options*, board *Banner 1 — Hero sheet (chosen)*. It carries the headline, the logo, a "Download free" button and "For Mac, Windows and Linux", so redraw and re-export it when one of those changes. The `og:*` tags in `index.html` repeat the title, carry a shorter description (previews cut it near 125 characters) and must use absolute URLs. The Penpot board still says "For Mac and Windows": on 2026-12-17 only that line was redrawn, on the PNG itself (Kalam 700 at 23px); fix the board before the next export.
- **Reporting a problem** is told in three places that must agree: the page's *Something went wrong?* section, the root `README.md`'s *Report a problem*, and the GitHub form both link to, [problem.yml](../../.github/ISSUE_TEMPLATE/problem.yml) (found by its file name in the link, and only once it is on `main`). The form and the README name the [log files](architecture.md#diagnostics) and their folder on each system.
- Design context: `PRODUCT.md` (audience, voice, what never to claim), `DESIGN.md` (the look) and `.impeccable/surfaces/` (the direction the page was built to). Design work goes through the `impeccable` skill, which is installed per machine (`npx impeccable install`) and is not committed.
- Preview with `python3 -I -m http.server --directory site/public`; the font preload fails on `file://`.
- Deploy is `npx wrangler deploy` from `site/` (Cloudflare static assets, `site/wrangler.jsonc`). It is live at `worship.tellbadi.com`, a custom domain on the `worship-badi` Worker. Deploys are by hand, never from a push; deploy only when the user asks.

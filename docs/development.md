# Development

## Commands

```bash
cargo run --release                          # the app
WORSHIP_BADI_DB=/tmp/wb/library.db cargo run # a scratch library (logs and media/ go beside it)
cargo test                                   # unit tests, then tests/video.rs (needs ffmpeg)
cargo clippy --all-targets -- -D warnings    # without -D warnings clippy exits 0 on warnings; CI fails on them
cargo run --release --example video_demo -- clip.mp4
python3 -I .agents/skills/quality/qa.py check  # tests, clippy and the no-network check (--full: the video test too); e2e and bench too
```

- Reading `qa.py`'s results (`video SKIP` is not a pass): the [quality skill](../.agents/skills/quality/SKILL.md).
- Never run `cargo fmt`: the tree is hand-formatted at about 120 columns.
- Fat LTO makes every `--release` rebuild take minutes: try changes in a debug build.
- macOS grants speech and microphone permission only to the bundled app, so the Sermon Listener works from `scripts/bundle.sh`'s `target/bundle/Worship Badi.app`, never under `cargo run`.
- `crash.log` and `errors.log` sit beside the library file in use; errors also go to stderr. Only errors are logged: raise the level in `src/diag.rs` locally to see GPUI's other lines.
- Release builds, signing and packages: [release.md](release.md).

## Windows cross-check from a Mac

A Mac can check, lint and build the Windows target, never run it. Needs `rustup target add x86_64-pc-windows-msvc`, `cargo install cargo-xwin` and Homebrew `llvm` and `lld`:

```bash
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cargo xwin check --target x86_64-pc-windows-msvc
cargo xwin clippy --target x86_64-pc-windows-msvc --all-targets
```

- Debug profile only: GPUI's Windows release build needs `fxc.exe`, which only Windows has. The installer is built on GitHub.
- `build.rs` embeds the `.exe`'s icon with Homebrew's `llvm-rc` (on the `PATH` above); without it a debug build warns and goes on.
- CI runs `cargo test` and clippy on Windows and Linux; macOS is gated locally with `qa.py check --full`. A test that needs Unix (symlinks, permissions) must carry `#[cfg(unix)]`.

## Linux check in Docker

Compiles, lints and unit-tests the Linux build in an Ubuntu 24.04 container with CI's packages. Needs Docker running (`open -ga Docker`); the first run takes about 20 minutes.

```bash
scripts/linux/check.sh              # clippy --all-targets -D warnings, then cargo test --no-run
scripts/linux/check.sh cargo test   # what CI runs, video test included
```

- **The build volumes (`worship-badi-linux-*`) are shared by every worktree** and cargo compares file times: after a check from a worktree with newer files, yours finishes in a second having compiled nothing. Use a build folder of your own and delete it afterwards: `scripts/linux/check.sh sh -c 'CARGO_TARGET_DIR=/target/<name> cargo clippy --all-targets -- -D warnings'`.
- If it hangs, restart Docker.
- There is no display or sound device: the app never runs there, so anything that needs a window is only compiled.

## Building on Windows

The commands above work unchanged (`python -I …`: Windows has no `python3`).

- **Needs** (winget ids): `Rustlang.Rustup`; `Microsoft.VisualStudio.2022.BuildTools` with the *Desktop development with C++* workload (the linker, `rc.exe` for `build.rs`, `fxc.exe` for release shaders), plus *MSVC ARM64 build tools* on an ARM64 PC; `Gyan.FFmpeg` for the video test; `Python.Python.3.13` for the quality tools.
- **Smart App Control** (Windows 11) blocks every build script and test binary with `os error 4551`. It has no per-folder exception: turn it off on a build PC.
- **A running `worship-badi.exe` is locked**, so the next build fails to link. To try the app while building, run a copy of `target\debug\worship-badi.exe`.
- A debug build asks for Direct3D's debug layer; without the optional feature *Graphics Tools* it logs `0x887A002D` and draws anyway.
- A VM without a GPU draws about 4 frames a second: fine for tests, useless for judging a fade.
- CI's runner has one display at 100% and no sound device: run `cargo test` on a PC with a scaled display and speakers too (the video test plays short, quiet tones).
- Git checks out the `.claude/skills/` symlinks as text files unless symlinks are on (Developer Mode and `core.symlinks=true` before cloning); read the `.agents/skills/` copy.

## Building on Linux

The commands above work unchanged. Debian/Ubuntu names first, then Arch.

- **To build:** `libasound2-dev libfontconfig-dev libfreetype-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libx11-xcb-dev libxcb1-dev`, a C compiler and `pkg-config` · `alsa-lib fontconfig freetype2 wayland libxkbcommon libxkbcommon-x11 libxcb`. GStreamer is loaded at run time, so it isn't needed to build.
- **To run:** the same libraries' runtime packages, a Vulkan driver (`mesa-vulkan-drivers` · `vulkan-*`) or EGL/GLES, and fonts. Print's tests need `fonts-noto-core fonts-noto-cjk`.
- **Video and audio** (GStreamer 1.20 or later). Without them the app runs, refuses the files and logs why.
  - Any video or audio: `gstreamer1.0-plugins-base gstreamer1.0-plugins-good` · `gstreamer gst-plugins-base-libs gst-plugins-good`.
  - H.264, HEVC, ProRes and AAC (most `.mp4`, `.mov`, `.m4a`): `gstreamer1.0-libav` · `gst-libav`. Without it only MP3 and WAV play.
  - `.aif`/`.aiff`: `gstreamer1.0-plugins-bad` · `gst-plugins-bad-libs`.
  - Sound on a desktop: `gstreamer1.0-pulseaudio` or `gstreamer1.0-pipewire` · `gst-plugin-pipewire`, and `gstreamer1.0-alsa`. Without one, sound goes to a silent sink.
  - The video test also needs `ffmpeg`. To test a system without plugins: `GST_PLUGIN_SYSTEM_PATH_1_0=<empty dir> GST_REGISTRY_1_0=<temp file>`; to hide one decoder: `GST_PLUGIN_FEATURE_RANK=avdec_h265:NONE`.
- **PDF slides:** `poppler-utils` · `poppler`. Not needed to build or start; to test without them, use a `PATH` that lacks them.
- **A VM without a Vulkan driver draws nothing** (GPUI picks the virgl GL adapter and the window stays blank). Mesa's lavapipe works without installing: extract Arch's `vulkan-swrast` package, point `VK_ICD_FILENAMES` at its `lvp_icd.json` (with an absolute `library_path`) and hide the GL adapter with `__EGL_VENDOR_LIBRARY_FILENAMES=/nonexistent.json`.
- **Second displays under Hyprland:** `hyprctl output create headless NAME` adds one and `hyprctl output remove NAME` unplugs it (the same name brings back the same display); `grim -o NAME shot.png` looks at it.

## Landing page

`site/public/` holds the pages, each one HTML file with inline CSS and script, and their fonts and images. The home page, `index.html`, is written by hand; a script makes the others. The look is in [DESIGN.md](../DESIGN.md), what the page says and to whom in [PRODUCT.md](../PRODUCT.md). The Rust gates don't cover them.

- **The features page is made from `README.md`:** its *User guide*, *Keys* and *Command URLs*, grouped by `site/features.toml` (which also has each feature's one line and picture), inside `site/features.html`, with the home page's header, footer and shared style (`SHARED` in the script names the rules), and `site/inner.css` for what every page but the home page shares. *Getting started* (`/start/`) is `site/start.html`, made the same way, and so is the download page (`/download/`), `site/download.html`: its buttons go straight to the files of the version in `Cargo.toml`, so deploy it only once that release is published. The pages that compare other apps are `site/compare.toml` and `site/compare/`, inside `site/compare.html`; their prices and versions carry the day they were read. Never edit these pages in `site/public/`. After changing any of those, or the home page, run `python3 -I site/features.py`; `--check` exits 1 when a page is stale. A new guide heading must be named in `features.toml`, and Markdown the script can't read stops it with a message.

- **Files carry their content hash in their name**, because `site/public/_headers` caches `fonts/` and `img/` for a year. After changing a font, an image or the inline CSS or script, run `python3 -I site/assets.py`: it renames the files, rewrites their references in the pages, `start.html`, `banner.html` and `README.md`, and refreshes the CSP hashes (without them `default-src 'self'` blocks the inline code). `--check` reports what is stale and changes nothing.
- **Fonts are subsets.** `site/fonts/` keeps the full files (not deployed), and headings use the app's own font from `assets/font/`; `python3 -I site/assets.py --fonts` (macOS, Homebrew's `harfbuzz` and `brotli`) cuts them to the characters the pages use. New page or guide text with a new non-ASCII character needs `--fonts` again. Arrows, ⌘ ⌥ ⇧ and Korean aren't in the full files: they come from the reader's system.
- The promo video (`img/promo.*.mp4`, with its poster and captions) is made outside this repository. Keep it under 25 MB, the most Cloudflare takes for one file.
- **Clips** on the home page are `img/clip-*.mp4`, each with a picture of the same name under it that shows until it plays. `site/worker.js` answers Safari's requests for parts of them and of the promo video; `npx wrangler dev` from `site/` runs it here.
- **Search engines** read `robots.txt` (Cloudflare puts its own rules before ours) and `sitemap.xml`: a new page goes in the sitemap, and a page whose text really changed gets that day as its `lastmod` (Google ignores the dates once they prove wrong). `4c7be51267f44637647cb96e746cf596.txt` proves to IndexNow (Bing, DuckDuckGo, Yandex) that the site is ours; after a deploy that changed a page, tell it with `curl "https://api.indexnow.org/indexnow?url=https://worship.tellbadi.com/&key=4c7be51267f44637647cb96e746cf596"`.
- **One third-party request:** Cloudflare Web Analytics, whose script tag is in `index.html` and copied to the other pages; `site/assets.py` allows it in the CSP. Fonts and images are self-hosted; no other embeds or CDN links. Cloudflare must stay on *Enable with JS Snippet installation*: automatic setup would add the script to every `tellbadi.com` site.
- Screenshots come from the real app on a scratch library with public-domain content only. The home page's live demo is drawn in HTML: when the output, the stage display, the phone remote or the lower third change their look, change it too.
- The link preview `site/public/img/social-banner.<hash>.png` (1200×630) is a picture of `site/banner.html`, which is not deployed. After changing it, or the window picture in it, run this from the repository root, then `site/assets.py` again. The `og:*` tags need absolute URLs.

  ```sh
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --headless=new --hide-scrollbars --allow-file-access-from-files \
    --window-size=1200,630 --virtual-time-budget=3000 --screenshot="$(ls "$PWD"/site/public/img/social-banner.*.png)" "file://$PWD/site/banner.html"
  ```
- `#problems` on `/start/`, *Report a problem* in `README.md` and `.github/ISSUE_TEMPLATE/problem.yml` must agree.
- Preview with `python3 -I -m http.server --directory site/public` (the font preload fails on `file://`).
- Deploy with `npx wrangler deploy` from `site/`, by hand and only when the user asks; a push never deploys.

# Development

Read when: building, running, testing, linting, formatting, a scratch library, the video test, the Windows cross-check and CI, adding a project skill, the landing page in `site/`. Related: [AGENTS.md](../../AGENTS.md).

## Commands

```bash
cargo run --release                          # the app
WORSHIP_BADI_DB=/tmp/wb/library.db cargo run # a scratch library (logs and media/ go beside it)
cargo test                                   # unit tests + the video integration test
cargo clippy --all-targets                   # must report zero warnings
cargo run --release --example video_demo -- clip.mp4
```

- The toolchain in `rust-toolchain.toml` is installed by rustup on first build.
- Use `WORSHIP_BADI_DB` whenever you need to try something in the app without touching the real library.
- The Sermon Listener needs speech and microphone permission, which macOS grants only to the bundled app: try it from `scripts/bundle.sh`'s `target/bundle/Worship Badi.app`; under `cargo run` it refuses with a notice ([listener](../features/listener.md#recognition)). gpui-kit's `speech` feature brings `cpal`, `objc2-speech` and `objc2-avf-audio`; no test opens the microphone.
- Release builds (`.app`, `.dmg`, signing, notarizing, the app icon): [release runbook](../release.md).

## Windows cross-check

A Mac can check, lint and build the Windows target but never run it ([platform](platform.md)). Needs `rustup target add x86_64-pc-windows-msvc`, `cargo install cargo-xwin` and Homebrew `llvm` + `lld`:

```bash
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cargo xwin check --target x86_64-pc-windows-msvc                   # zero errors, zero warnings
cargo xwin clippy --target x86_64-pc-windows-msvc --all-targets
```

- Debug profile only: GPUI's Windows release build needs `fxc.exe`, which only Windows has. The installer is built on GitHub ([release](../release.md#windows)).
- `build.rs` embeds the `.exe`'s icon with Homebrew's `llvm-rc` (on the `PATH` above); without it a debug build warns and goes on.
- [CI](../../.github/workflows/ci.yml) runs `cargo test` and `cargo clippy --all-targets -- -D warnings` on `windows-latest` (x86_64) for pushes to `main` and pull requests; macOS is gated locally. A test that needs Unix (symlinks, permissions) must carry `#[cfg(unix)]`, which the seam's guard test allows.

## Tests

| Layer | Where | Notes |
|---|---|---|
| Unit | `#[cfg(test)] mod tests` at the bottom of each module | Parsers, queries, migrations, font fitting, theme picking |
| Database | `Db::open_in_memory()` in [db.rs](../../src/db.rs) tests | Each test gets its own media temp dir |
| Translations | `i18n::tests` in [i18n.rs](../../src/i18n.rs) | Every `t!` key in every language, placeholders, no duplicates or unused keys ([i18n](i18n.md#change-safely)) |
| Video | [tests/video.rs](../../tests/video.rs) | `harness = false` in `Cargo.toml`: the players live on the main thread (AVFoundation's run loop; on Windows a COM STA pumping messages, like GPUI's) |

- The video test makes a clip with `ffmpeg`. Without it the test prints `video: skipped` and passes; say so when reporting.
- On Windows it drives Media Foundation: first frame, copied pixels (opaque, not black), looping, play once, pause, seek, end, replay, lengths, failing on garbage and missing files. It also prints `video: skipped` when Media Foundation or a video-capable Direct3D device is missing (Windows Server, N editions, some VMs), and plays the audio file only where a sound device exists (CI runners have none). Check CI's log for which ran.
- Nothing tests drawing. For UI or output changes, run the app and look, and say in the handoff whether you did.

## Formatting and lint

- **Do not run `cargo fmt`.** There is no rustfmt config and the code is hand-formatted at about 120 columns; rustfmt would rewrite nearly every file. Format only the lines you touch, like the code around them.
- Clippy with default lints must stay at zero warnings, tests and examples included (`--all-targets`).

## Logs while debugging

`crash.log` and `errors.log` sit beside the library file in use ([architecture.md](architecture.md#diagnostics)). Errors are also printed to stderr.

## Project skills

Rule in [AGENTS.md](../../AGENTS.md#project-skills). Current skills live in `.agents/skills/`; `.claude/skills/` holds symlinks to them.

## Landing page

`site/` is the project's web page: static HTML, CSS and one script in `site/public/`, with no build step and no dependencies. It is outside the crate, so the Rust gates do not cover it.

- **Its claims must stay true.** The page states the systems it runs on (Mac and Windows, Linux as coming soon) with their minimum versions, the install steps for an unsigned app on each, which features need a Mac (Sermon Listener, live captions), the languages, the import formats and the privacy promise. When the app changes one of these, change `site/public/index.html` in the same change.
- **No third-party requests.** Fonts and images are self-hosted and the page's CSP is `default-src 'self'`: no analytics, embeds or CDN links.
- Screenshots in `site/public/img/` come from the real app on a scratch library holding public-domain content only.
- Design context: `PRODUCT.md` (audience, voice, what never to claim), `DESIGN.md` (the look) and `.impeccable/surfaces/` (the direction the page was built to). Design work goes through the `impeccable` skill, which is installed per machine (`npx impeccable install`) and is not committed.
- Preview with `python3 -I -m http.server --directory site/public`; the font preload fails on `file://`.
- Deploy is `npx wrangler deploy` from `site/` (Cloudflare static assets, `site/wrangler.jsonc`). It is live at `worship.tellbadi.com`, a custom domain on the `worship-badi` Worker. Deploys are by hand, never from a push; deploy only when the user asks.

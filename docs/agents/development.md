# Development

Read when: building, running, testing, linting, formatting, a scratch library, the video test, the Windows cross-check and CI, adding a project skill. Related: [AGENTS.md](../../AGENTS.md).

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

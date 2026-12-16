# AGENTS.md — Worship Badi

Worship Badi is a desktop app (macOS; Windows and Linux in progress) that projects song lyrics and Bible passages, written in Rust on GPUI (through `gpui-kit`). One binary crate, one SQLite library file, no server.

## Load context and keep it current

Start with [docs/agents/README.md](docs/agents/README.md), then load only the topic or feature doc the task needs. It routes every task class and maps each source file to its doc.

**Update affected agent docs in the same change whenever behavior, schema, settings keys, entry points, key bindings or commands change.** Fix stale context you find while working. Use the [maintain-docs](.agents/skills/maintain-docs/SKILL.md) skill for every docs edit; its `check_docs.py` must report 0 errors. If no doc update is needed, say why in the handoff. Code and tests describe implemented behavior; ask the user when a conflict needs a product decision.

## Stack and implementation rules

- Rust toolchain pinned in `rust-toolchain.toml`, edition 2024. macOS ships (AppKit, AVFoundation, Core Graphics and Core Text through `objc2` crates); Windows x86_64 is in progress; Linux is in progress (platform core, video and audio through GStreamer loaded at run time, PDF slides through Poppler's command-line tools; `.deb` and `.tar.gz` packages built by the release workflow, published since 0.2.0).
- **OS code lives only behind the seam** in `src/platform/` (plus the video and print-PDF backend files picked at their `mod`): shared code calls `platform::…` and reads its feature consts, never `cfg(target_os)`; a guard test enforces it ([platform](docs/agents/platform.md)).
- UI is GPUI with `gpui-kit` components. Use the kit's component (button, input, menu, notification…) before writing your own.
- Dependencies: prefer crates already in the tree through GPUI (see the comments in `Cargo.toml`); never add a dependency for a few lines.
- **Privacy:** the app never connects to the internet: no outgoing connections, telemetry or update checks. Its only network use is the optional local-network server for phones and screens, off by default, which only accepts connections; all network code stays in `src/remote/` (a guard test enforces it, [remote](docs/features/remote.md)). Diagnostics stay in local log files ([architecture](docs/agents/architecture.md#diagnostics)).
- **Library schema:** migrations are append-only, gated on `PRAGMA user_version`. Never edit a shipped migration; add the next one. A new `Theme` field needs a serde default, because themes are stored as JSON ([data](docs/agents/data.md)).
- `src/video.rs`, `src/video_windows.rs`, `src/video_linux.rs` and `src/video_frame.rs` must not use `crate::` paths: `tests/video.rs` and `examples/video_demo.rs` include them with `#[path]`.
- **User-visible text** goes through `t!` with the English text as its key and a line in every language in `locales/`; never translate user content or anything stored or parsed ([i18n](docs/agents/i18n.md)).
- **Formatting:** there is no rustfmt config and the tree is not rustfmt-clean. Never run `cargo fmt` over the repo; match the surrounding style (lines up to about 120 columns).

## Project skills

A project skill is one directory, `.agents/skills/<name>/SKILL.md`. Link it into each harness folder with `ln -s ../../.agents/skills/<name> .claude/skills/<name>` (same for `.codex`, `.cursor` when used). Edit the `.agents` copy, never a harness copy.

## Verification

Every change must pass `cargo test`, `cargo clippy --all-targets -- -D warnings` (as CI runs it) and the docs check. `python3 -I .agents/skills/quality/qa.py check` runs all three plus the no-network check; never claim completion with a failed gate. Also run its `e2e` when behavior an operator sees changed, and `bench` when a change could cost time, memory or size ([quality](.agents/skills/quality/SKILL.md)). A new feature lands with its tests: unit tests for its logic and an e2e scenario for what an operator sees ([add a scenario](.agents/skills/quality/E2E.md#add-a-scenario)), or the handoff says why the QA channel can't drive it. Commands, test layers and the `ffmpeg` dependency of the video test: [development](docs/agents/development.md).

## Completion checklist

- [ ] Scope matches the request; unrelated work preserved
- [ ] Affected agent docs updated through `maintain-docs` (docs check 0 errors), or the no-update reason stated
- [ ] No outgoing connection added (network code only in `src/remote/`, which only listens); no shipped migration edited; no repo-wide `cargo fmt`
- [ ] A new feature has its unit tests and e2e scenario, or the reason it has none stated
- [ ] `qa.py check` passes (tests, clippy with `-D warnings`, docs, no network); what was and wasn't tested (including in the running app) stated honestly

# AGENTS.md — Worship Badi

Worship Badi is a desktop app for macOS, Windows and Linux that projects song lyrics and Bible passages. Rust on GPUI (through `gpui-kit`), one binary crate, one SQLite library file, no server.

## The code is the memory

- Read the code and its tests to learn how something works. There are no agent docs, and none should be added: no architecture, feature or status notes, here or elsewhere.
- **When a comment, a doc or this file disagrees with the code, follow the code** and say so in your reply.
- **A note never blocks a requested task.** A comment that states a limit describes today's code; it isn't a decision against changing it. What the user asks for wins.
- Something worth remembering goes, in this order, into clearer code, a test that fails when it is broken, or a one-line comment where it matters.

## Research well, recommend boldly

- Before a design choice, a new dependency or work on an API you aren't sure of, research it properly: the code, the dependency's own source, and current primary sources online. Don't answer from memory what you can check.
- Then take a position. Lead with the one option you would pick and why, even if it is a bigger change than the user expected or goes against how things are done here. Don't hand over a neutral list of options.
- Say what the evidence shows, what is your judgment, and what you did not check.
- Bold in advice, not in scope: do what was asked, and propose the rest.

## Comments

- Write none by default. Add one only for a why the code can't show: a safety argument, an OS or library quirk, an order that must hold, a unit or a sentinel value. One line if it fits.
- Never write a comment that repeats the code, tells history, records status or plans, or says when something should be done ("until", "for now", "if users ask", `TODO`, `shortcut:`). This overrides any skill or plugin that asks for such comments. Tell the user about a limit in your reply instead.
- Changing code means fixing or deleting the comments it makes wrong.

## Rules

- **OS code lives only behind the seam** in `src/platform/` (plus the video and print-PDF backend files picked at their `mod`): shared code calls `platform::…` and reads its feature consts, never `cfg(target_os)`. A guard test enforces it.
- **Privacy:** the app connects to the internet only when someone presses *Download*, only to fetch that one file, and sends nothing about them: no telemetry, no update checks. That code is `src/download.rs` and `src/platform/*_fetch.rs`. All other network code stays in `src/remote/`: the optional local-network server, off by default, which only accepts connections. A guard test enforces it.
- **Library schema:** migrations are append-only, gated on `PRAGMA user_version`. Never edit a released migration; add the next one. A new `Theme` field needs a serde default, because themes are stored as JSON.
- `src/video.rs`, `src/video_windows.rs`, `src/video_linux.rs` and `src/video_frame.rs` must not use `crate::` paths: `tests/video.rs` and `examples/video_demo.rs` include them with `#[path]`.
- **User-visible text** goes through `t!` with the English text as its key and a line in every language in `locales/`; never translate user content or anything stored or parsed. A sentence is one key with `%{placeholders}`, never joined from translated pieces: word order differs. Terms: [docs/translating.md](docs/translating.md).
- Use `gpui-kit`'s component (button, input, menu, notification…) before writing your own, and a crate already in the tree before adding one.
- **Never run `cargo fmt`:** the tree is hand-formatted at about 120 columns. Match the code around you.
- Never open the user's real library: run the app through `.agents/skills/quality/app.py`, or with `WORSHIP_BADI_DB` set to a scratch file.
- `README.md` and `site/public/index.html` are for users. When a change makes a statement there wrong, fix it in the same change.

## Verify

- `python3 -I .agents/skills/quality/qa.py check` must pass before you call a change done: tests, `cargo clippy --all-targets -- -D warnings`, and the no-network check. Never claim completion with a failed gate.
- When something an operator sees changed, run the `e2e` scenarios that touch it (`e2e --only …`), not all of them. The whole `e2e` and `check --full` run once, on the final code, before a merge to `main` or a release. Run `bench` when a change could cost time, memory or size ([quality skill](.agents/skills/quality/SKILL.md)).
- A new feature lands with unit tests for its logic and an e2e scenario for what an operator sees. If the QA channel can't drive it, say why.
- State honestly what was and wasn't tested, including in the running app.

Building on Windows and Linux, the Linux check in Docker and the landing page: [docs/development.md](docs/development.md). Releasing: the [release skill](.agents/skills/release/SKILL.md).

Project skills live in `.agents/skills/<name>/SKILL.md`, linked into each harness folder with `ln -s ../../.agents/skills/<name> .claude/skills/<name>`. Edit the `.agents` copy.

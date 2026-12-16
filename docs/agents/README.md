# Agent context index

Purpose: the smallest useful context before working. It summarizes **repository behavior**; source and tests win. Checked against source on 2026-12-12; work rules: [AGENTS.md](../../AGENTS.md).

## Loading order

1. Read `AGENTS.md`, then this index.
2. Pick one or two topics from the task table; follow source links only for the flow being changed.
3. When the task names a feature in [Feature docs](#feature-docs), load that one file.
4. Verify definitions and tests before editing; update affected docs with the change ([documentation.md](documentation.md)).

Don't read every doc: search a symbol or path, then read its owning section.

## Project in six facts

- A church projection operator's app: songs and Bible passages go to a second display. macOS ships; Windows and Linux are in progress behind the OS seam ([platform](platform.md)).
- Windows: the **operator** (library, slides, previews), one or more **outputs** (a projector, or an OBS capture window), the optional **stage display** (for the band) and **Settings**.
- What is on screen is one shared `Live` value; the output and every preview draw it with the same renderer.
- One SQLite file holds songs, Bibles, themes, settings, song usage and media-bin records; background and media-bin files are copied into `media/` beside it.
- Themes (text style, layout, background) are JSON rows; a song may pick one, else the default song theme applies; Bible passages share one.
- Nothing goes online: logs stay local, speech is recognized on-device and never stored, and the opt-in [LAN server](../features/remote.md) only listens.

## Task → minimum context

| Task / keywords | Load | Main source |
|---|---|---|
| Startup, windows, globals, `Library`/`Prefs`, how a change reaches the output, logs | [architecture.md](architecture.md) | `src/main.rs`, `src/library.rs`, `src/diag.rs` |
| Table, column, migration, settings key, media folder, queries, full-text search (FTS5), CSV | [data.md](data.md) | `src/db.rs` |
| What the output shows, fades, black/clear, layer order, font fitting, previews, thumbnails, projector window, projector disconnect/reconnect, video backgrounds | [rendering.md](rendering.md) | `src/output.rs`, `src/layers.rs`, `src/video.rs` |
| Operator window, key bindings, Keyboard Shortcuts sheet (⌘/), slide list, cue/live, Settings window, notifications, appearance, accessibility | [ui.md](ui.md) | `src/operator/`, `src/settings/mod.rs` |
| User-visible text, `t!`/`tk!`, `locales/`, translations, Language setting, glossary, add a language | [i18n.md](i18n.md) | `src/i18n.rs`, `locales/` |
| Build, run, tests, clippy, formatting, scratch library, video test, Windows cross-check, Windows or Linux builds, CI, project skills | [development.md](development.md) | `Cargo.toml`, `tests/`, `examples/`, `.github/workflows/` |
| OS calls (dates, times, locale, window tweaks, PDF pages, relaunch), one running copy / single instance, feature availability per OS, `cfg(target_os)`, Windows port, Linux port (Wayland layer shell, GStreamer) | [platform.md](platform.md) | `src/platform/` |
| Release, app bundle, dmg, signing, entitlements, usage descriptions, notarization, bundle id, app icon, Windows installer (Inno Setup), Linux packages (`.deb`, `.tar.gz`, `.desktop` file), release workflow | [release.md](../release.md); cutting a version: [release skill](../../.agents/skills/release/SKILL.md) | `scripts/`, `assets/icon/`, `assets/linux/`, `.github/workflows/release.yml` |
| Quality, gates, benchmark, performance, regression, records, end-to-end / e2e, drive the app, `WORSHIP_BADI_QA` | [quality skill](../../.agents/skills/quality/SKILL.md), [development.md](development.md#tests) | `src/qa.rs`, `src/perf.rs` |
| Landing page, `site/`, `PRODUCT.md`, `DESIGN.md` | [development.md](development.md#landing-page) | `site/public/` |
| Update context, classify docs, fix stale information | [maintain-docs skill](../../.agents/skills/maintain-docs/SKILL.md), [documentation.md](documentation.md) | `docs/agents`, `docs/features` |

Cross-cutting tasks: a new setting → data + ui (+ i18n for its labels); a new theme field → [themes](../features/themes.md) + data + rendering; a new key → ui (its `SHORTCUTS` row) + the root `README.md` key table.

## Feature docs

One feature's detail across parsing, storage and UI; topics keep only its cross-cutting rules.

| Feature / keywords | Load | Usually also |
|---|---|---|
| Song lyrics, `[Section]` markers, chords (`[G]` inline, chord-only lines), transpose, arrangement/order, named arrangements, lines per slide (global and per song), section jump keys, song editor, song records, song search, tag filter, copyright footer, song usage / CCLI report | [songs.md](../features/songs.md) | [data.md](data.md) |
| Bible import (Zefania, OSIS, Beblia, OpenSong, eBible.org zip), translations, references (`jn 3:16-18`), book names, verse search, verse slides, extending a passage | [bible.md](../features/bible.md) | [data.md](data.md) |
| Bilingual / two languages: song translation, a passage's second translation, second-language lines (`SECONDARY`), translation style in themes, hiding a song item's translation, OpenLyrics `lang` | [bilingual.md](../features/bilingual.md) | [rendering.md](rendering.md), [songs.md](../features/songs.md), [bible.md](../features/bible.md) |
| Themes, presets, default song/Bible theme, theme menu, theme editor, captions, shadow/outline, image and video backgrounds, dim | [themes.md](../features/themes.md) | [rendering.md](rendering.md) |
| Song import (text, SongSelect, OpenLyrics, ChordPro, OpenSong, OpenLP, EasyWorship, ProPresenter, FreeShow, PowerPoint, Word), song export, Settings → Library, find and merge duplicate songs | [library-files.md](../features/library-files.md) | [data.md](data.md) |
| Back up, restore, automatic backups, copy before update, zips | [backups.md](../features/backups.md) | [data.md](data.md) |
| Stage display, confidence monitor, band screen, ⌘⇧M, what's next (`up_next`), clock, stage layouts, Chords layout, transpose for the band, service/sermon timers, ⌘⇧T, stage message | [stage.md](../features/stage.md) | [rendering.md](rendering.md), [ui.md](ui.md) |
| Wireless stage, LAN server, phone remote, PIN | [remote.md](../features/remote.md) | [tabs](../features/remote-tabs.md) |
| Command palette, ⌘K, drag-and-drop import, dropped files, `worshipbadi://` URL scheme, Stream Deck, Shortcuts | [operator-access.md](../features/operator-access.md) | [ui.md](ui.md), [architecture.md](architecture.md) |
| Service order / set list, Service tab, `]`/`[`, next item at the end of an item, custom slides, announcements, countdown, section headers, item notes, service dates, check service, a song item's own arrangement/theme/lines | [services.md](../features/services.md) | [ui.md](ui.md), [data.md](data.md) |
| Service from a list, sermon notes to slides, dropped Word/PowerPoint, *Duplicate service*, *Replace with…* | [service-drafts.md](../features/service-drafts.md) | [services.md](../features/services.md) |
| Several outputs, Settings → Outputs, looks (theme override, chroma key, transparent, layers), lower third for a livestream, OBS window capture, `outputs`/`looks` settings, `output_display` migration, which output plays video sound | [outputs.md](../features/outputs.md) | [rendering.md](rendering.md), [live-controls.md](../features/live-controls.md) |
| Logo screen (`l`), quick text (⌘T), output lock (⌘L), practice mode, test pattern, identify displays, transition length and style (Fade, Cut, Slide, Zoom, Rise), audience messages / alerts / ticker (⌘J), corner overlay, clear background, clear all (⇧Esc) | [live-controls.md](../features/live-controls.md) | [rendering.md](rendering.md), [ui.md](ui.md) |
| Print (⌘P), PDF, run sheet, lyric sheets, hand-outs, page setup, Preview, Core Text, CGPDFContext, cosmic-text, krilla, print fonts | [print.md](../features/print.md) | [ui.md](ui.md), [data.md](data.md) |
| Service packages (`.wbservice`), export/import, inbox folder, starter pack (`assets/starter/`) | [packages.md](../features/packages.md) | [services.md](../features/services.md), [data.md](data.md) |
| Sermon Listener, ⌘⇧L, Listen tab, speech recognition, spoken references, microphone permission, `listener_locale`, live captions on the output, ⌘⇧C, `captions` setting | [listener.md](../features/listener.md) | [ui.md](ui.md), [bible.md](../features/bible.md) |
| Media bin, Media tab, images/videos/audio/PDFs as slides, `media` table, media service items, letterbox/fill, slide show auto-advance, background audio, video sound, PDF pages | [media.md](../features/media.md) | [rendering.md](rendering.md), [services.md](../features/services.md) |

## Source map

| Source | Owner doc |
|---|---|
| `src/main.rs`, `src/library.rs`, `src/diag.rs` | [architecture.md](architecture.md) |
| `src/platform/`, `src/video_none.rs`, `.cargo/config.toml` | [platform.md](platform.md) |
| `src/db.rs` | [data.md](data.md) |
| `src/output.rs`, `src/video.rs`, `src/video_windows.rs`, `src/video_linux.rs`, `src/video_frame.rs`, `src/operator/output_window.rs`, `tests/video.rs`, `examples/video_demo.rs` | [rendering.md](rendering.md) |
| `src/outputs.rs`, `src/settings/outputs.rs` (and the outputs half of `output_window.rs`) | [outputs.md](../features/outputs.md) |
| `src/operator/{mod,place,shortcuts}.rs`, `src/settings/mod.rs` | [ui.md](ui.md) |
| `src/{song,chords,find}.rs`, `src/operator/songs.rs`, `src/settings/usage.rs` | [songs.md](../features/songs.md) |
| `src/operator/arrangements.rs` | [songs.md](../features/songs.md#named-arrangements), [services.md](../features/services.md#song-items-own-choices) |
| `src/bible.rs`, `src/operator/scripture.rs` | [bible.md](../features/bible.md) |
| `src/theme.rs`, `src/settings/themes.rs` | [themes.md](../features/themes.md) |
| `src/operator/service.rs`, `src/operator/readiness.rs` | [services.md](../features/services.md) |
| `src/operator/order.rs` | [service-drafts.md](../features/service-drafts.md) |
| `src/operator/stage.rs`, `src/operator/chord_chart.rs` | [stage.md](../features/stage.md) |
| `src/remote/`, `src/{operator,settings}/remote.rs` | [remote.md](../features/remote.md) |
| `src/operator/palette.rs`, `src/operator/commands.rs`, `src/command_url.rs` | [operator-access.md](../features/operator-access.md) |
| `src/operator/{controls,output_layers,practice}.rs`, `src/layers.rs`, `src/settings/overlay.rs` | [live-controls.md](../features/live-controls.md) |
| `src/operator/print/` | [print.md](../features/print.md) |
| `src/{package,inbox,samples}.rs`, `src/operator/{packages,samples}.rs` | [packages.md](../features/packages.md) |
| `src/listener.rs`, `src/operator/listener.rs`, `src/settings/captions.rs` | [listener.md](../features/listener.md) |
| `src/media.rs`, `src/operator/media.rs` | [media.md](../features/media.md) |
| `src/songfile.rs`, `src/songimport/`, `src/settings/library.rs`, `src/duplicates.rs`, `src/settings/duplicates.rs` | [library-files.md](../features/library-files.md) |
| `src/backup.rs` | [backups.md](../features/backups.md) |
| `src/i18n.rs`, `locales/`, `build.rs` (its Windows resources: [release.md](../release.md#windows)), `assets/lproj/` | [i18n.md](i18n.md) |
| `Cargo.toml`, `rust-toolchain.toml`, `.github/workflows/` | [development.md](development.md) |
| `src/qa.rs`, `src/perf.rs`, `.agents/skills/quality/` | [quality skill](../../.agents/skills/quality/SKILL.md) |
| `scripts/`, `assets/icon/`, `assets/linux/`, `assets/logo/`, `.github/workflows/release.yml` | [release.md](../release.md) |
| `site/`, `PRODUCT.md`, `DESIGN.md`, `.impeccable/` | [development.md](development.md#landing-page) |
| `README.md` (repo root) | Its *Keys* table and *User guide* follow behavior |

## Evidence and conflicts

- User instruction and `AGENTS.md`: required behavior and work rules. Follow the task's direction; never silently weaken policy.
- Current source + tests: what the checkout implements. A passing test is not proof the app looks right on a projector.
- `docs/agents`, `docs/features`: fast map, invariants, traps. Fix stale summaries when found.
- Root `README.md`: what users are told. Must match behavior; it is not an agent rulebook.

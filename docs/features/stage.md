# Stage display

A confidence monitor for the band and singers: the slide on screen now, the next one, item titles, the time of day and a running countdown. Cross-cutting rules: [rendering.md](../agents/rendering.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Stage window, view, display choice, display sync, clock | [operator/stage.rs](../../src/operator/stage.rs) (`stage_screen`, `choose_stage`, `sync_stage`) |
| What's next (shared with the NEXT preview) | `up_next` and pure `next_target` in [operator/mod.rs](../../src/operator/mod.rs); `first_slide`, `item_at` in [operator/service.rs](../../src/operator/service.rs) |
| Shared window plumbing with the output | `projection_window`, `screen_list`, `from_outside` in [operator/output_window.rs](../../src/operator/output_window.rs) |

## Contracts

- **Read-only.** The stage reads the `Operator` and `Live` entities and never writes `Live` or touches the output window. It holds a `WeakEntity<Operator>`: a strong one would keep the app from quitting when the operator closes.
- **One "what's next".** `up_next` feeds both the operator's NEXT preview and the stage; change it, never a copy. At the end of a service item it returns the following item's first slide via `first_slide`, which must stay in step with `build_song`, `build_chapter` and `build_custom` (theme, footer, group, the item's own translation). It reads the database only at an item's end, cached in `next_first_slide` (cleared by `refresh_service` and `restyle`).
- When the audience output is cleared or black, the stage still shows the words with a *CLEARED* or *BLACK* badge. The logo screen shows a *LOGO* badge (black wins over it, it wins over cleared).
- Text is drawn with `render_text` and a fixed high-contrast stage theme, so it gets the output's font fitting without theme backgrounds or video.
- `StageView` redraws only when its gathered state changes (the operator notifies at a video's frame rate while a video preview shows); a one-second timer drives the clock. The clock uses Foundation's `NSDateFormatter` (short style, user locale) because std has no local time zone.

## Display choice and lifecycle

- `stage_display` setting: a display UUID, empty or missing = Off. A per-window setting, not in `Prefs`. The stage reopens on it at launch.
- ⌘⇧M (`ToggleStage`, `Operator` context, so it works while typing) turns it off, or on: on a display that is neither the operator's nor the output's, else the operator's.
- `stage_screen` (pure, tested) never picks the output's display unless that is the operator's own screen, where both are plain windows. The output's display means where it covers now if open, else its chosen display, else where it would open.
- `sync_stage` runs after every `sync_output` (display changes, wake), on the stage window's own display events, and when the output opens or changes display. A lost display closes the stage at once with a notice and reopens it on return; the output moving onto its display makes it step aside.
- `StageWindow.handle` is `None` while opening, which stops a burst of display events opening two windows. Closing the stage's plain window turns it Off and saves that; closing from code or ⌘Q doesn't.

## Tests and verification

`next_target` and `stage_screen` have unit tests. Checked in the running app on one screen (normal window): slide, clock, NEXT across items, CLEARED/BLACK, countdown, ⌘⇧M, relaunch. Not verified: anything needing a second display (full-screen stage, disconnect, output clash), the toolbar menu, light appearance. On a single laptop macOS pauses drawing the stage window while it is fully covered.

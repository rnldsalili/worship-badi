# Live output controls

The logo screen, quick text, the output lock, the test pattern, identifying displays and the per-theme transition length. Output state and fades: [rendering.md](../agents/rendering.md). Keys and toolbar: [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Logo, quick text, lock, test pattern, identify, their actions and toolbar buttons | [operator/controls.rs](../../src/operator/controls.rs) |
| `Override` state, gating at each entry point, restyle with an override up | `over`, `output_locked`, `step`, `toggle_clear`, `on_key`, `restyle` in [operator/mod.rs](../../src/operator/mod.rs) |
| Test pattern drawing, `Live.test_pattern`, fade length | `render_test_pattern`, `transition`, `fraction` in [output.rs](../../src/output.rs) |
| Identify badge windows | `badge_window`, `borderless` in [output_window.rs](../../src/operator/output_window.rs) |
| Logo theme setting | `Prefs::logo` in [library.rs](../../src/library.rs); picker in [settings/mod.rs](../../src/settings/mod.rs) |
| Stage LOGO badge | `StageInfo.logo` in [operator/stage.rs](../../src/operator/stage.rs) |

## Override: logo, quick text, test pattern

- `Operator.over` holds what is on screen instead of the loaded item's slides. Each one is an ordinary `Live` put on the output (black kept), so the output, LIVE preview and fades need nothing special.
- `show` ends any override. Esc (`toggle_clear` via `leave_override`) ends it too and leaves a cleared background: the covered screen's theme for the logo, the current theme otherwise.
- **Logo** (`l`, toolbar *Logo*, `ToggleLogo`): the `logo_theme` setting's background with no text. `Override::Logo` keeps the `Live` it covers; pressing `l` again puts it back (a covered countdown ticks on). Cue, `live_ix` and `cleared` are untouched. No logo theme (unset or deleted) → warning notification pointing at Settings → General. Never records song usage (it bypasses `show`).
- **Quick text** (⌘T, `QuickText`): kit dialog with one `Input`; Enter or *Show* puts the trimmed text up at once in the default song theme, empty does nothing, Esc cancels. Sets `cleared = false`, keeps `live_ix` and the cue, so Next continues from the slide shown before. Not saved anywhere.
- **Test pattern** (display menu, `ShowTestPattern`): `Live.test_pattern`; `render_text` draws `render_test_pattern` instead of text. It is opaque, sized from the target size only, so previews match. The stage display builds its own `Live` and never shows it.
- `restyle` with an override up: the logo restyles the screen beneath and refreshes the logo theme (leaving if it is gone); quick text and the pattern stay as they are.

## Output lock

- ⌘L / toolbar *Lock* (`ToggleLock`) flips `output_locked`; not saved. While locked the toolbar button reads *Output locked* in the danger style.
- `locked_out` is the gate: called at the start of every action that changes the audience's screen (next/previous, first/last, slide clicks, section keys, `+`, Esc, logo, quick text, test pattern, identify, show/hide output, picking the output display, restarting a countdown). It shows one replaceable warning and returns true.
- Not gated: Black (`.`), unlocking, cueing, loading items, searching, editing, the stage display, a running countdown's ticks, and display loss/return (`sync_output`).
- `restyle` leaves `Live` alone while locked; unlocking calls `restyle`, so edits made meanwhile reach the output then.

## Transition length

- `Theme.transition_ms` (default 400, 0 = cut) sets the text and background crossfades in `OutputView`; the incoming slide's theme decides. The black overlay keeps its own 400 ms `FADE`. Reduce Motion still skips every fade.
- Editor: Effects tab, *Transition* slider, `Knob::Transition`, clamped 0–2000 ms.

## Identify displays

- Display menu → *Identify displays*: one `PopUp` (non-activating panel, `focus: false`) per display, centred, made borderless, showing the number and `display_name` used by the toolbar menus. All close after 3 s.

## Tests

`output.rs` (`transition_length_comes_from_the_theme`, `zero_transition_is_a_cut`, `the_test_pattern_replaces_the_text`), `library.rs` (logo theme lookup), `settings/themes.rs` (clamp covers the transition), `db.rs` (`theme_json_round_trip` with `transition_ms`). The lock gate and overrides need a window and are not unit-tested; check them in the running app.

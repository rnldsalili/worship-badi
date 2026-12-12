# Operator and Settings UI

Read when: the operator window, key bindings, slide list, cue and live, the Settings window, notifications, app appearance, accessibility. Related: [architecture.md](architecture.md), [rendering.md](rendering.md).

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| Operator window | [operator/mod.rs](../../src/operator/mod.rs) | Toolbar, library tabs, slide list/grid, preview pane, output control |
| Songs panel and editor | [operator/songs.rs](../../src/operator/songs.rs) | See [songs](../features/songs.md) |
| Bible panel | [operator/scripture.rs](../../src/operator/scripture.rs) | See [bible](../features/bible.md) |
| Stage display window, its toolbar menu (display, layout, timers, message) and timer readout | [operator/stage.rs](../../src/operator/stage.rs) | See [stage](../features/stage.md) |
| Service tab, custom slide and countdown editor | [operator/service.rs](../../src/operator/service.rs) | See [services](../features/services.md) |
| Check service dialog | [operator/readiness.rs](../../src/operator/readiness.rs) | See [services](../features/services.md#check-service) |
| ⌘K palette, dropped files, `worshipbadi://` commands | [operator/palette.rs](../../src/operator/palette.rs), [operator/commands.rs](../../src/operator/commands.rs) | See [operator-access](../features/operator-access.md) |
| Logo, quick text, output lock, test pattern, identify displays | [operator/controls.rs](../../src/operator/controls.rs) | See [live controls](../features/live-controls.md) |
| Listen tab (fourth library tab), Listen toggle / Listening pill, ⌘⇧L, captions toggle ⌘⇧C | [operator/listener.rs](../../src/operator/listener.rs) | See [listener](../features/listener.md) |
| Media tab (fifth library tab), media options menu, audio panel, slide show | [operator/media.rs](../../src/operator/media.rs) | See [media](../features/media.md) |
| Keyboard Shortcuts sheet (⌘/, Help menu) and its key table `SHORTCUTS` | [operator/shortcuts.rs](../../src/operator/shortcuts.rs) | See [Key bindings](#key-bindings) |
| Print dialog (⌘P), PDF hand-outs | [operator/print/](../../src/operator/print/mod.rs) | See [print](../features/print.md) |
| Messages dialog, Clear menu, Message pill, overlay and clear-all actions | [operator/output_layers.rs](../../src/operator/output_layers.rs) | See [live controls](../features/live-controls.md#output-layers) |
| Settings window | [settings/mod.rs](../../src/settings/mod.rs) | Pages and sidebar (`Section`: General, Outputs, Sermon Listener, Library, Themes); General (appearance, interface language, song slides); adds the logo theme and overlay ([settings/overlay.rs](../../src/settings/overlay.rs)) to Outputs, the listener language and captions ([settings/captions.rs](../../src/settings/captions.rs)) to Sermon Listener, song usage export to Library |
| Settings → Outputs page, toolbar display menu | [settings/outputs.rs](../../src/settings/outputs.rs), `render_toolbar` | See [outputs](../features/outputs.md) |
| Settings → Library page | [settings/library.rs](../../src/settings/library.rs) | Import/export songs, back up, restore, automatic backups; see [library-files](../features/library-files.md) |
| Theme editor | [settings/themes.rs](../../src/settings/themes.rs) | See [themes](../features/themes.md) |

## Key bindings

- Actions are declared with `actions!` and bound in `operator::bind_keys` (and each module's `bind_keys` it calls), `settings::init` and `main` (⌘Q).
- **`shortcuts::SHORTCUTS` is the one key table:** the Keyboard Shortcuts sheet (⌘/, Help menu, palette row) is drawn from it, and `every_bound_key_is_in_the_sheet` parses every `KeyBinding::new` in `src/` and fails, naming the action, when a binding has no row or a row's binding is gone. Keys read in `on_key` have rows with no actions.
- Slide keys use the `NOT_TYPING` context (`Operator && !Input`) so typing in a field never moves slides.
- Every ⌘ key is bound in `Operator` (Settings' ⌘, globally, ⌘W in `Settings`), not `NOT_TYPING`, so it works while a field has focus. ⌘T and ⌘L live in `controls::bind_keys`, ⌘J in `output_layers::bind_keys`, ⌘P in `print::bind_keys`, ⌘⇧L and ⌘⇧C in `listener::bind_keys`.
- ⇧Esc (Clear all) is a `NOT_TYPING` binding in `output_layers::bind_keys`, like Esc.
- ⌘K (command palette) is bound in `Operator` too. The palette renders inside the operator's tree so its search field keeps slide keys off and its action rows reach the operator ([operator-access](../features/operator-access.md)).
- **PageUp/PageDown are bound in `Operator` only, on purpose:** presentation clickers send them, and they must work while a search field has focus.
- `]`/`[` (next/previous service item) and ⌥↑/⌥↓ (move the selected item) are bindings in `NOT_TYPING`.
- Enter (load the selected service item) and Backspace/Delete (remove it) are `NOT_TYPING` bindings that act only while the Service tab shows; elsewhere their handler calls `cx.propagate()`, so the key reaches whatever had it before (a focused button's Enter). On the Listen tab Enter loads a queued reference (`load_heard`), propagating when the queue is empty.
- Single-letter section jumps, verse numbers, `+`, `.` and `l` (logo) are handled in `Operator::on_key` (only when the operator itself has focus, no modifiers except Shift), not as bindings.
- The root `README.md` key table is user documentation: keep it matching `SHORTCUTS`.
- The sheet is a kit `Dialog` (Esc closes it, title read as its label) holding a search `Input` and a list whose rows carry an `aria_label` with the keys spelled out (`key_text`). Help → Keyboard Shortcuts is handled by the operator, so it is greyed out while another window is in front.

## Current contracts

- **Cue vs live:** `live_ix` is what is on screen; `cue` is what the next "next" shows (set by a lookup or Enter in song search). Next/previous move from the cue, else the live slide. Loading another item resets both (`reset_position`).
- **Service run-through:** loading a service item only cues its first slide. Next on the last slide of an item loaded from the service loads the following item cued (`at_item_end` in `step`); nothing ever goes live without a press. Detail: [services](../features/services.md#running-a-service).
- **What's next** comes from `up_next` alone: the NEXT preview and the stage display both use it, and at a service item's end it is the following item's first slide.
- **On air:** the LIVE preview's red border and a service row's LIVE tag both use `on_air` (any output open, text or media on screen, not black). Use it for any new "live" indicator.
- **Library tabs:** five don't fit the 270 pt minimum panel with labels, so only the selected tab shows its label; the others are icons with a tooltip and `aria_label` (`library_tab`, its arithmetic in a comment). Keep that if a tab is added or renamed.
- `show(ix)` is the single path that puts a slide on screen; it also records song usage and ends a logo, quick text or test pattern. Route new "go live" actions through it.
- **Output lock:** every action that changes the audience's screen starts with `if self.locked_out(window, cx) { return }`; only Black and unlocking skip it. Gate any new one the same way ([live controls](../features/live-controls.md#output-lock)).
- Theme or prefs changes call `restyle`, which rebuilds the item in place without moving the live slide.
- Errors: use the window's `report` helper (logs, then an error notification). Use `Notification::warning` for "nothing matched" cases.
- Use `gpui-kit` components (`Button`, `Input`, `DropdownMenu`, `TabBar`, `Notification`, `Select`, `Slider`, `ColorPicker`) and theme colours from `cx.theme()`; don't hand-roll widgets.
- Settings window: opened by ⌘, or the app menu, brought forward if already open, ⌘W closes it. Changes save immediately (no Save button). Pages are built from `page`, `section`, `group` and `setting_row` in `settings/mod.rs`; every page must fit the window's 820×560 minimum: give dropdown buttons a width or `max_w` so long values truncate, and keep segmented controls short (wrap one in an `h_flex` so it sizes to its options).
- App appearance (`appearance` setting: dark, light or match system) styles the app's own windows, never slides. `follow_system_appearance` must be attached to a window that lives as long as the app.
- Every label, tooltip, accessibility label and message goes through `t!`, and switching the language redraws open windows; text a view caches must observe `i18n::Language` ([i18n](i18n.md)).

## Accessibility and colour

- Tally colours: red = live, green = cue, both carrying white bold text at 4.5:1 contrast or more (`LIVE_RED`, `CUE_GREEN`). Keep that ratio when changing them.
- Section pills are coloured by `SectionKind` (`section_colors`); keep text readable in light and dark appearance.
- Slide list rows and grid thumbnails share their tally look: theme border and surface, `LIVE_RED`/`CUE_GREEN` border (rows add a faint tint) from `tally_color`, tag from `tally_tag`. A row's gutter has fixed 20 pt slots (pill, then tag), so the tag never changes the row's height. Thumbnails of a section split over several slides add "n/of" (`section_parts`).
- Icon-only buttons carry a tooltip; give every new one a tooltip too.

## Change safely

- New text: add its key to every language in the right `locales/` file; the drift test fails until you do ([i18n](i18n.md#keys-and-files)).
- New key: add the action, bind it with the right context (typing-safe or not), add its `SHORTCUTS` row (the drift test fails until you do), update the README key table.
- New setting on the General page: follow the `Prefs` rule in [architecture.md](architecture.md#change-safely) and the key rule in [data.md](data.md#current-contracts).
- Check UI changes in the running app (`cargo run --release`) in both light and dark appearance.

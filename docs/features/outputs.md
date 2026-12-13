# Outputs and looks

Several output windows show the one shared `Live`: the audience projector, an overflow room, a lobby TV, a window for OBS to capture. Each output has a **look** that decides how it draws `Live`. Output state and drawing: [rendering.md](../agents/rendering.md). Live controls that act on every output: [live controls](live-controls.md).

## Source

| Concern | Source |
|---|---|
| `Output`, `Target`, `Look`, `Backdrop`, built-in looks, `Look::apply`, `sound_output`, settings parsing (pure, tested) | [outputs.rs](../../src/outputs.rs) |
| Windows per output: show/hide, open, display assignment (`assign`), disconnect and return (`output_fix`, `sync_output`), feeding each window (`feed_outputs`), settings changes (`outputs_changed`, `Layout`) | [operator/output_window.rs](../../src/operator/output_window.rs) |
| `OutputView`'s `sound` and `clear` flags | [output.rs](../../src/output.rs) |
| Toolbar display menu (first output) | `render_toolbar` in [operator/mod.rs](../../src/operator/mod.rs) |
| Settings → Outputs page (outputs and looks; the logo theme and overlay below them come from `settings/mod.rs`) | [settings/outputs.rs](../../src/settings/outputs.rs) |
| Identify displays with output names | `identify_displays` in [operator/controls.rs](../../src/operator/controls.rs), `outputs_by_display` |

## Model and settings

- `Prefs.outputs` (`outputs` setting, JSON list) and `Prefs.looks` (`looks` setting, the user's own looks). Both are settings keys, no migration.
- **Migration:** a library without `outputs` (or with an unreadable or empty one) reads as one output, "Main", on the display the older `output_display` setting names (`parse_outputs`). Nothing writes `output_display` any more; it is only read for that fallback.
- `Target::Display(uuid)`, `None` = any free display; `Target::Window` = an ordinary titled, resizable window, 960×540 content kept at 16:9 (`capture_window`, `platform::keep_aspect`). It keeps drawing while covered by other windows (`platform::keep_drawing`), so OBS never streams a frozen slide. macOS needs code for both; on Windows the aspect lock is a subclass and GPUI already keeps drawing covered windows; on Linux neither is done, so the capture window resizes freely and a hidden one may freeze (unverified with OBS) ([platform](../agents/platform.md#current-contracts)).
- Outputs name their look; an unknown name is *Full*. Looks are unique by name: `parse_looks` drops a nameless look or one named like a built-in or an earlier look, and renaming a look rewrites the outputs that use it; deleting one moves them to *Full*. One malformed look makes the whole `looks` value unreadable (no looks) rather than guessed.
- The first output is the audience output from before: it can be turned off but not removed, the toolbar's display menu sets its target, and only it turns Black when its display goes. That button shows a short name (*Display n*, *Window*, *No display*); its menu rows and tooltip use the full `display_name`.

## Looks

- `Look::apply(&Live, themes) -> Live` runs before drawing, so every output keeps `OutputView`'s one drawing path and animates the same way. The operator applies it in `feed_outputs` on every `Live` and `Prefs` change and gives each window its own `Entity<Live>`.
- Theme override: a theme id drawn instead of the slide's (a deleted theme = the slide's). Background: as the theme says, black, a chroma-key colour (`chroma`, one of OBS's chroma-key presets, `KEY_COLOURS`), or transparent. Black, chroma and transparent replace the theme's background with a colour and drop its dim, and ignore Clear background.
- Layers on or off: text (empty text also hides caption and footer), media (`Live.media`), message, overlay, captions.
- **Black on a keyed look** (chroma or transparent) empties the picture instead of covering it: text, media and layers fade out and the key colour stays, so Black never puts a black frame over the camera picture.
- Built-ins (`all_looks`): *Full* (default, everything as is), *Lower third on green* (the preset theme named "Lower third", found by name, on green, text and captions only), *Text only* (the slide's theme on black, text only). They can't be edited; *New look* copies any look. A user look's row labels its *Theme* and *Background* menus, shows its layers as checkboxes, and deletes from a red trash icon after a confirmation. Their names are stored in English and shown translated (`look_label`, [i18n](../agents/i18n.md#never-translate)).

## Transparent

- `Backdrop::Transparent` opens a **Window** output with `WindowBackgroundAppearance::Transparent` and `OutputView`'s `clear` flag: no black root, no backdrop. Checked with a scratch probe (not committed): a GPUI transparent window's clear pixels reach a window-server capture with alpha 0, an opaque window's with 255.
- On a display output Transparent draws on black instead (`clear` in output_window.rs): a clear borderless window would show the desktop behind it.
- Unverified: OBS itself was not run. Its macOS window capture is expected to keep that alpha; if it shows black, use a chroma look.

## Windows and displays

- ⌘⇧O and the toolbar's Show/Hide act on all outputs: any open or waiting → hide all; else open every enabled one (a notice when every output is off).
- `assign`: a connected chosen display first; then outputs with nothing chosen take the first display that is neither the operator's nor taken; last, the first output with its display missing opens wherever it can, the operator's screen included (as the single output always did). Any other output with its display missing waits for it.
- `sync_output` runs `output_fix` per display output. Lost: close and wait; the first output also turns Black. Back (its chosen display, or with none chosen a free non-operator display): reopen; the first output stays Black. Never un-black automatically.
- `outputs_changed` (every `Prefs` change and unlocking): reopens only outputs whose `Layout` (target, on/off, transparent window, sound) changed, if outputs are showing; any other change (name, look's theme or layers) only redraws. While the output lock is on it waits for unlocking.
- A window that finishes opening after its output changed or was hidden closes itself: each opening makes a new `Entity<Live>`, compared on arrival.

## Sound

- Video players are shared per file and take, so every output draws the same player. Only the window for `sound_output` (the first enabled output on a display, else the first enabled window) is built with `sound: true`; only it calls `video::set_sound`, on change and on release. If that output's look hides media, no output plays the sound.
- shortcut (in `main_output_on`): the stage display keeps off only the first output's display.

## OBS

User steps are in the root README (*Streaming and OBS*). Window capture of the **Window** output plus a Chroma Key filter (key colour type matching the look's colour), or no filter with a Transparent look. The app sends nothing over any network: OBS reads the window from the OS. On Windows OBS was not run; a covered capture window was checked through `PrintWindow` instead.

## Tests

`outputs.rs`: each built-in look's transformation, transparent and custom looks, `outputs` parsing with the `output_display` migration and fallbacks, `looks` parsing, `sound_output`. `output_window.rs`: single-output behaviour kept (`output_fix`, `assign`), displays shared out and a missing display waiting. `settings/outputs.rs`: free look names, look summary. `platform::windows`: the aspect lock's arithmetic. Not unit-tested: windows opening, the capture window's aspect lock on the Mac, transparency in OBS, the Settings page; check them in the running app.

# Operator and Settings UI

Read when: the operator window, key bindings, slide list, cue and live, the Settings window, notifications, app appearance, accessibility. Related: [architecture.md](architecture.md), [rendering.md](rendering.md).

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| Operator window | [operator/mod.rs](../../src/operator/mod.rs) | Toolbar (`render_toolbar`, also the window's title bar), library tabs, slide list/grid, preview pane and its Previous/Next (`render_preview`, `render_transport`), output control |
| Songs panel and editor | [operator/songs.rs](../../src/operator/songs.rs) | See [songs](../features/songs.md) |
| Bible panel | [operator/scripture.rs](../../src/operator/scripture.rs) | See [bible](../features/bible.md) |
| Stage display window, its toolbar menu (display, layout, timers, message) and timer readout | [operator/stage.rs](../../src/operator/stage.rs) | See [stage](../features/stage.md) |
| Service tab, custom slide and countdown editor | [operator/service.rs](../../src/operator/service.rs) | See [services](../features/services.md) |
| Check service dialog | [operator/readiness.rs](../../src/operator/readiness.rs) | See [services](../features/services.md#check-service) |
| ⌘K palette, dropped files, `worshipbadi://` commands | [operator/palette.rs](../../src/operator/palette.rs), [operator/commands.rs](../../src/operator/commands.rs) | See [operator-access](../features/operator-access.md) |
| Logo, quick text, output lock, test pattern, identify displays | [operator/controls.rs](../../src/operator/controls.rs) | See [live controls](../features/live-controls.md) |
| Listen tab (fourth library tab), toolbar Listen toggle, ⌘⇧L, captions toggle ⌘⇧C | [operator/listener.rs](../../src/operator/listener.rs) | See [listener](../features/listener.md) |
| Media tab (fifth library tab), media options menu, audio panel, slide show | [operator/media.rs](../../src/operator/media.rs) | See [media](../features/media.md) |
| Keyboard Shortcuts sheet (⌘/, Help menu) and its key table `SHORTCUTS` | [operator/shortcuts.rs](../../src/operator/shortcuts.rs) | See [Key bindings](#key-bindings) |
| Print dialog (⌘P), PDF hand-outs | [operator/print/](../../src/operator/print/mod.rs) | See [print](../features/print.md) |
| Messages dialog, Clear menu, Message pill, overlay and clear-all actions | [operator/output_layers.rs](../../src/operator/output_layers.rs) | See [live controls](../features/live-controls.md#output-layers) |
| Settings window | [settings/mod.rs](../../src/settings/mod.rs) | Pages and sidebar (`Section`: General, Outputs, Sermon Listener, Library, Remote, Themes); General (appearance, interface language, song slides); adds the logo theme and overlay ([settings/overlay.rs](../../src/settings/overlay.rs)) to Outputs, the listener language and captions ([settings/captions.rs](../../src/settings/captions.rs)) to Sermon Listener, phones and screens ([settings/remote.rs](../../src/settings/remote.rs), [remote](../features/remote.md)) to Remote, song usage export to Library |
| Settings → Outputs page, toolbar display menu | [settings/outputs.rs](../../src/settings/outputs.rs), `render_toolbar` | See [outputs](../features/outputs.md) |
| Settings → Library page | [settings/library.rs](../../src/settings/library.rs) | Import/export songs, back up, restore, automatic backups; see [library-files](../features/library-files.md) |
| Theme editor | [settings/themes.rs](../../src/settings/themes.rs) | See [themes](../features/themes.md) |

## Key bindings

- Actions are declared with `actions!` and bound in `operator::bind_keys` (and each module's `bind_keys` it calls), `settings::init` and `main` (⌘Q, Mac only: elsewhere the operator window's close button and Alt+F4 quit ([architecture](architecture.md#current-contracts)), and Ctrl+Q is too easy to hit mid-service).
- **⌘ keys are written `secondary-…`** (⌘ on macOS, Ctrl on Windows and Linux) and bound with `operator::binding(keys, action, context, cx)`: `KeyBinding::new` panics on `secondary-`. The drift test fails on a `cmd-` binding (except Quit) or a `secondary-` one made with `KeyBinding::new`. No Windows clash: gpui-kit inputs use Ctrl+A/C/V/X/Z/Y/H/[/]/./arrows/Home/End there, and Ctrl+F is the input's Search exactly as ⌘F is on the Mac.
- **Labels follow the OS:** `shortcuts::format_key` shows "⌘⇧O" / "Command Shift O" when `platform::MAC_CONVENTIONS`, else "Ctrl+Shift+O" / "Control Shift O" (Alt for Option); the sheet, its search and every tooltip use it through `key_label` ([i18n](i18n.md#writing-strings-in-code)). Palette rows with an action get their key from gpui-kit, which formats per OS itself.
- A `SHORTCUTS` row for a feature this system may lack uses `row_if(platform::…)`: the sheet leaves it out (Listener, captions, Print, Quit), while the drift test still checks it.
- **`shortcuts::SHORTCUTS` is the one key table:** the Keyboard Shortcuts sheet (⌘/, Help menu, palette row) is drawn from it, and `every_bound_key_is_in_the_sheet` parses every `KeyBinding::new` in `src/` and fails, naming the action, when a binding has no row or a row's binding is gone. Keys read in `on_key` have rows with no actions.
- Slide keys use the `NOT_TYPING` context (`Operator && !Input`) so typing in a field never moves slides.
- Every ⌘ key is bound in `Operator` (Settings' ⌘, globally, ⌘W in `Settings`), not `NOT_TYPING`, so it works while a field has focus. ⌘T and ⌘L live in `controls::bind_keys`, ⌘J in `output_layers::bind_keys`, ⌘P in `print::bind_keys`, ⌘⇧L and ⌘⇧C in `listener::bind_keys`.
- ⇧Esc (Clear all) is a `NOT_TYPING` binding in `output_layers::bind_keys`, like Esc.
- ⌘K (command palette) is bound in `Operator` too. The palette renders inside the operator's tree so its search field keeps slide keys off and its action rows reach the operator ([operator-access](../features/operator-access.md)).
- **PageUp/PageDown are bound in `Operator` only, on purpose:** presentation clickers send them, and they must work while a search field has focus.
- `]`/`[` (next/previous service item) and ⌥↑/⌥↓ (move the selected item) are bindings in `NOT_TYPING`.
- Enter (load the selected service item) and Backspace/Delete (remove it) are `NOT_TYPING` bindings that act only while the Service tab shows; elsewhere their handler calls `cx.propagate()`, so the key reaches whatever had it before (a focused button's Enter). On the Listen tab Enter loads a queued reference (`load_heard`), propagating when the queue is empty.
- F11, Esc and a double-click in an output or stage window placed by hand are read by `output::ByHand`'s `on_key_down`, not bindings; their row is `row_if(platform::BY_HAND)` ([outputs](../features/outputs.md#placed-by-hand-gnome-and-x11)).
- Single-letter section jumps, verse numbers, `+`, `.` and `l` (logo) are handled in `Operator::on_key` (only when the operator itself has focus, no modifiers except Shift), not as bindings.
- The root `README.md` key table is user documentation: keep it matching `SHORTCUTS`.
- The sheet is a kit `Dialog` (Esc closes it, title read as its label) holding a search `Input` and a list whose rows carry an `aria_label` with the keys spelled out (`key_text`). Help → Keyboard Shortcuts is handled by the operator, so it is greyed out while another window is in front.

## Current contracts

- **Cue vs live:** `live_ix` is what is on screen; `cue` is what the next "next" shows (set by a lookup or Enter in song search). Next/previous move from the cue, else the live slide. Loading another item resets both (`reset_position`).
- **Service run-through:** loading a service item only cues its first slide. Next on the last slide of an item loaded from the service loads the following item cued (`at_item_end` in `step`); nothing ever goes live without a press. Detail: [services](../features/services.md#running-a-service).
- **What's next** comes from `up_next` alone: the NEXT preview and the stage display both use it, and at a service item's end it is the following item's first slide. When Next has nowhere to go (`next_slide` is None) the preview carries a *NOTHING NEXT* tag over the background.
- **On air:** the LIVE preview's red border and red-dot heading and a service row's LIVE tag all use `on_air` (any output open, text or media on screen, not black). Use it for any new "live" indicator.
- **Preview transport:** *Previous*/*Next* under the NEXT preview call `step`, the keys' path, so the output lock and the service run-through apply; disabled while nothing is loaded.
- **Library tabs:** five equal segments (four without `platform::SPEECH`: no Listen tab; positions after it map back to their tab index in `render_library`), an icon over a 10 pt label, so no tab moves when another is picked (`library_tab`, its width arithmetic in a comment). Every label fits the 270 pt minimum panel in all languages; the Songs tab uses the shorter `"Songs|library tab"` key (fil *Kanta*, es *Cantos*), and only a tab showing a shortened word has a tooltip. Re-check all six languages at 270 pt if a tab is added or renamed.
- **Centre pane:** the header's buttons (Add to service, theme menu, Edit) drop their labels, keeping tooltips, when the pane is narrower than their measured widths plus 120 pt of title (`render_center`, which reads the library width from `pane_sizes`); the title keeps at least 60 pt and the pane clips its content. The key hints wrap onto a hidden second line, so whole hints drop from the end.
- **Panes are views:** the toolbar row, library, centre and preview each draw in a `Pane` view that calls the operator's render function for it, all four `cached_pane`s, reused until the operator or `Prefs` notifies, `Live` changes what the pane shows of it (`shown_of_live`: the preview all of it, the centre none), `Operator::redraw` names the pane, the window refreshes (theme, language, drags, menus) or the pane's size changes. A video or ticker wakes only the pane that drew it: the preview (its LIVE at about 15 fps; thumbnails and NEXT show [stills](../features/media.md#video-stills), so a video never wakes the centre); a child view (an input's caret) redraws its pane too.
- **Hot paths redraw by name:** `show` (centre; toolbar when Clear or the logo changed; library when the live service item changed; everything for a media item), a song search keystroke (library; centre when the song list is or was empty), the stage timers' tick (toolbar) and a live countdown's tick (centre) call `redraw`, and an output layer (`set_layers`, caption words included) notifies only `Live`; `cx.notify()` redraws every pane and the stage and phones look again. **Trap:** state a pane shows must reach it through one of these when it changes; a closed output window does through `observe_release`. A new state a narrowed path changes needs its pane added there. While assistive technology is on, the panes are drawn fresh every frame (GPUI builds the accessibility tree in prepaint, which a reused view skips).
- **First run:** with no songs, no Bible and nothing loaded, the centre pane shows a welcome with Import songs… (primary), Import Bible… and New song (outline), not the "Nothing loaded" state.
- `show(ix)` is the single path that puts a slide on screen; it also notes song usage (written after the output's frame, [songs](../features/songs.md#song-usage)) and ends a logo, quick text or test pattern. Route new "go live" actions through it.
- **Output lock:** every action that changes the audience's screen starts with `if self.locked_out(window, cx) { return }`; only Black and unlocking skip it. Gate any new one the same way ([live controls](../features/live-controls.md#output-lock)).
- Theme or prefs changes call `restyle`, which rebuilds the item in place without moving the live slide.
- Errors: use the window's `report` helper (logs, then an error notification). Use `Notification::warning` for "nothing matched" cases.
- Use `gpui-kit` components (`Button`, `Input`, `DropdownMenu`, `TabBar`, `Notification`, `Select`, `Slider`, `ColorPicker`) and theme colours from `cx.theme()`; don't hand-roll widgets.
- **Icons are embedded selectively:** `AppAssets` in [main.rs](../../src/main.rs) is gpui-kit's default set (what its components use) plus `ExtraIcons`, not the 1,830-icon catalog. A missing icon draws blank with no error: a new `IconName` variant outside both fails `every_icon_the_app_names_is_embedded` (it scans `src/`), so add it to `ExtraIcons`; one no longer named fails it too.
- Settings window: opened by ⌘, or the app menu, brought forward if already open, ⌘W closes it. Changes save immediately (no Save button; a slider or colour drag writes when it ends or pauses, [architecture](architecture.md#flow--state)). The Themes, overlay and captions views are made the first time their page shows (`show`). Pages are built from `page`, `section`, `group` and `setting_row` in `settings/mod.rs`; every page must fit the window's 820×560 minimum: give dropdown buttons a width or `max_w` so long values truncate, and keep segmented controls short (wrap one in an `h_flex` so it sizes to its options).
- App appearance (`appearance` setting: dark, light or match system) styles the app's own windows, never slides. `apply_appearance` also sets the app's AppKit appearance (`set_window_appearance`, None for match system), so every native title bar and the traffic lights follow it; for match system it reads `cx.window_appearance()`, since a window reports a cleared override late. `follow_system_appearance` must be attached to a window that lives as long as the app.
- Every label, tooltip, accessibility label and message goes through `t!`, and switching the language redraws open windows; text a view caches must observe `i18n::Language` ([i18n](i18n.md)).

## Toolbar

- **It is the title bar:** the operator window uses `TitleBar::window_options()` (transparent, traffic lights inset) and `Operator::render` wraps `render_toolbar`'s row in the kit's `TitleBar`, which drags the window and zooms on double-click. The `TitleBar` stays outside the cached toolbar pane: a reused view doesn't replay the window-control areas it sets on Windows. Other windows keep native title bars (OBS captures outputs by title).
- **Trap:** kit Buttons don't stop click propagation, so a quick second press would reach the title bar's double-click and zoom the window. Every control sits in a `toolbar_group`, which stops clicks; the gaps between groups still drag and zoom.
- **Trap (Windows):** the kit's `TitleBar` marks the whole row as the system's caption, so a press that propagates to it starts the system's window move, which swallows the release: the button never clicks. `toolbar_group` stops a left press a control took (`window.default_prevented()`, which kit Buttons set); any other press still moves the window. A clickable toolbar element that is not a kit Button must prevent the default on its press and sit in a `toolbar_group`.
- **Controls never move or resize:** toggles keep one label and show state by fill (`filled`: Clear amber, Black inverse, Logo info, Lock danger, Listen `LIVE_RED`, with `.toggled` for VoiceOver); a label that must change reserves its widest text (`steady_label`: output button, display menu; the status badge's slot). Things that come and go sit at a row's end (message pill) or right of the spacer (timer readout).
- **Narrow windows:** labels drop to icons in steps (Lock/Listen, then Stage and the display menu, then the output button; the message pill and timers shrink). `render_toolbar` takes a step only when what the row shows doesn't fit: labels measured in the language showing (`text_width`), the message's own text, the timer readout as drawn (an unseen copy off the window, `timers_width`), plus fixed parts listed in its comment. Add a new control's fixed width there; icon-only buttons keep a tooltip and `accessibility_label`.
- **Status badge** (`status_badge`): the pill hugs its text, right-aligned in a slot as wide as its longest state (`status_states`, measured in `render_toolbar`), so nothing beside it moves; bordered so every state keeps its pill shape (Black on a dark bar); Clear background adds an icon after the text, never extra text.

## Accessibility and colour

- Tally colours: red = live, green = cue, both carrying white bold text at 4.5:1 contrast or more (`LIVE_RED`, `CUE_GREEN`). Keep that ratio when changing them.
- Section pills are coloured by `SectionKind` (`section_colors`); keep text readable in light and dark appearance.
- Slide list rows and grid thumbnails share their tally look: theme border and surface, `LIVE_RED`/`CUE_GREEN` border (rows add a faint tint) from `tally_color`, tag from `tally_tag`. A row's gutter has fixed 20 pt slots (pill, then tag), so the tag never changes the row's height. Thumbnails of a section split over several slides add "n/of" (`section_parts`).
- Icon-only buttons carry a tooltip; give every new one a tooltip too.
- Library lists (Songs, Bible results, Service, Listen, Media) draw rows with `songs::list_row`: selected is a `list_active_border` outline over `list_active`, and every row keeps its 1 px border so selecting never shifts it. Their empty states use `songs::library_empty` (first action primary, the rest outline, one text measure).

## Change safely

- New text: add its key to every language in the right `locales/` file; the drift test fails until you do ([i18n](i18n.md#keys-and-files)).
- New key: add the action, bind it with the right context (typing-safe or not), add its `SHORTCUTS` row (the drift test fails until you do), update the README key table.
- New setting on the General page: follow the `Prefs` rule in [architecture.md](architecture.md#change-safely) and the key rule in [data.md](data.md#current-contracts).
- Check UI changes in the running app (`cargo run --release`) in both light and dark appearance.

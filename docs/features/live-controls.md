# Live output controls

The logo screen, quick text, the output lock, the way back to the item on air and resuming after a restart, the test pattern, identifying displays, the per-theme transition length and style, and the output layers: audience messages, the corner overlay, live captions ([listener](listener.md#captions)) and the clear groups. Output state and fades: [rendering.md](../agents/rendering.md). Keys and toolbar: [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Logo, quick text, lock, test pattern, identify, their actions and toolbar buttons | [operator/controls.rs](../../src/operator/controls.rs) |
| `Override` state, gating at each entry point, restyle with an override up | `over`, `output_locked`, `step`, `toggle_clear`, `on_key`, `restyle` in [operator/mod.rs](../../src/operator/mod.rs) |
| Loading an item, the way back to the one on air, reopening at a slide, resuming after a restart | `load`, `back_on_air`, `Places` in [operator/place.rs](../../src/operator/place.rs); `step_target` in [operator/mod.rs](../../src/operator/mod.rs) |
| Test pattern drawing, `Live.test_pattern`, fade length | `render_test_pattern`, `transition`, `fraction` in [output.rs](../../src/output.rs) |
| Identify badge windows | `badge_window`, `borderless` in [output_window.rs](../../src/operator/output_window.rs) |
| Logo theme setting | `Prefs::logo` in [library.rs](../../src/library.rs); picker in [settings/mod.rs](../../src/settings/mod.rs) |
| Stage LOGO badge | `StageInfo.logo` in [operator/stage.rs](../../src/operator/stage.rs) |
| Layer types, settings parsing, placeholder, overlay placement, ticker, drawing (pure, tested) | [layers.rs](../../src/layers.rs) |
| Messages dialog (⌘J), Clear menu, Message pill, layer actions and gating | [operator/output_layers.rs](../../src/operator/output_layers.rs) |
| Overlay settings (Settings → Outputs → Overlay) | [settings/overlay.rs](../../src/settings/overlay.rs); `Prefs::overlay` in [library.rs](../../src/library.rs) |
| Stage "On screen" notice | `StageInfo.on_screen` in [operator/stage.rs](../../src/operator/stage.rs) |

## Override: logo, quick text, test pattern

- `Operator.over` holds what is on screen instead of the loaded item's slides. Each one is an ordinary `Live` put on the output (black kept), so the output, LIVE preview and fades need nothing special.
- `show` ends any override. Esc (`toggle_clear` via `leave_override`) ends it too and leaves a cleared background: the covered screen's theme for the logo, the current theme otherwise.
- **Logo** (`l`, toolbar *Logo*, `ToggleLogo`): the `logo_theme` setting's background with no text. `Override::Logo` keeps the `Live` it covers; pressing `l` again puts it back (a covered countdown ticks on). Cue, `live_ix` and `cleared` are untouched. No logo theme (unset or deleted) → warning notification with an *Open Settings* button (Settings → Outputs). Never records song usage (it bypasses `show`).
- **Quick text** (⌘T, `QuickText`): kit dialog with one `Input`; Enter or *Show* puts the trimmed text up at once in the default song theme, empty does nothing, Esc cancels. Sets `cleared = false`, keeps `live_ix` and the cue, so Next continues from the slide shown before. Not saved anywhere.
- **Test pattern** (display menu, `ShowTestPattern`): `Live.test_pattern`; `render_text` draws `render_test_pattern` instead of text. It is opaque, sized from the target size only, so previews match. The stage display builds its own `Live` and never shows it.
- `restyle` with an override up: the logo restyles the screen beneath and refreshes the logo theme (leaving if it is gone); quick text and the pattern stay as they are.

## Output lock

- ⌘L / toolbar *Lock* (`ToggleLock`) flips `output_locked`; not saved. While locked the toolbar button keeps its *Lock* label, filled in the danger colour ([ui](../agents/ui.md#toolbar)).
- `locked_out` is the gate: called at the start of every action that changes the audience's screen (next/previous, first/last, slide clicks, section keys, `+`, `-`, Esc, logo, quick text, test pattern, identify, show/hide output, picking the output display, restarting a countdown). It shows one replaceable warning and returns true.
- Not gated: Black (`.`), unlocking, cueing, loading items, searching, editing, the stage display, a running countdown's ticks, and display loss/return (`sync_output`).
- `live_waits`: a song item's new choices (lines per slide, arrangement) and a countdown's new length reach the output at the next slide (`choices_saved`); until then `restyle` gives what is up only its theme, whoever calls it. Saving the song itself ends the wait, so a corrected word goes up.
- `restyle` leaves `Live` alone while locked, and Settings → Outputs changes wait too; unlocking calls `restyle` and `outputs_changed`, so edits made meanwhile (corrected words too) reach the outputs then.

## Places

`Operator.places` is everything the operator can come back to; `Places::default()` forgets it all. Only `stopped` is saved.

- **One way in:** `load(Loaded)` puts another item in the slide pane, `unload` empties it when its song or Bible is deleted. Never set `song`, `song_item`, `chapter` and `custom` by hand for another item.
- **`on_air`:** `load` keeps the item, its slides and the live slide when one is live; `show` drops them. Until then Previous goes back there (`step_target`, `back_on_air`), from an overshoot at an item's end or a lookup. `back_on_air` reads the song and the service item again and never touches `Live`, so nothing fades and a video plays on; a slide show has moved on, so its own slide counts. A `restyle` that rebuilds reaches the song or custom slide kept there too (`on_air_live`), so a correction saved after the overshoot still goes up.
- **`shown`:** the slide each service item but a song showed last, by item id, recorded only while an output is open (`note_shown`). `load_item` cues it again, or the first slide once its last one was shown (`reopens_at`); `first_slide` asks the same, so NEXT agrees. `toggle_output` forgets it, so a rehearsal doesn't set where the service starts.
- **`stopped` and `offer`:** `note_shown` also keeps the slide of the open service that went up last, songs included; a task writes it to the `resume` setting 1 s later (and at quit), never in the key's frame. Hiding the outputs empties the setting. At launch, `offer_resume` offers it in a notification and a palette row when it is from today and the item is still there; `Resume` opens the service and loads the item with that slide cued. Nothing goes live and no output opens.
- **Going stale:** `live_item` says which service item it is, so whatever maintains that covers it (removal, Undo). What else deletes or renumbers must reach `on_air` too: a deleted song (kept in `deleted` until another slide shows, `unload_song`, so restoring it brings the way back) or Bible, merged songs, another service opened (no item, no resume point). Service item ids are reused: whatever deletes items calls `forget_items`, Undo gives `shown` to the new id, and a saved custom slide moves it (`same_place`).

## Transitions

- `Theme.transition_ms` (default 400, 0 = cut) sets the text and background transition length in `OutputView`; the incoming slide's theme decides, and the old text moves in its style too. The black overlay keeps its own 400 ms `FADE`.
- Choreography (`Moment`): the new text comes in from the first frame over the whole length (`settle`, an ease-out: about a quarter strong 40 ms into the default 400, half by 85 ms), so the first words show at once; the old text leaves at once and is gone a quarter in (`LEAVE`; opacity `(1-u)²`, movement speeding up). For those few frames both show, never both above about 30% (`old_and_new_text_are_never_both_strong`). Stepping again mid-transition never snaps: the slide being replaced leaves from where it had got to and the ones already leaving go on, each on its own clock (`OutputView::leaving`, at most `LEAVING`; `hand_over`). A second background change mid-fade still snaps: `prev_bg` keeps only one.
- `Theme.transition_style` (`TransitionStyle`, serde default Fade) picks how the slide text changes: Fade, Cut (length ignored, background cuts too), Slide (in from below, old out above), Zoom (grows from 92% while fading in; the old text grows to 104% as it goes; see below), Rise (lines fade and rise in one after another; `line_progress` staggers them within the arrival by at most 0.15 and the last line ends at 1). Distances and scale: `SLIDE`, `RISE`, `ZOOM`, `ZOOM_OUT` in [output.rs](../../src/output.rs).
- Backgrounds keep the crossfade rules in [rendering](../agents/rendering.md#current-contracts); caption, footer, media and output layers never move. A caption or footer that both slides have, the same text in the same place and theme (`holds`: a caption only when pinned or on the edge the text keeps to), stays at full strength instead of fading against itself.
- Reduce Motion: `motion` turns Slide, Zoom and Rise into Fade; Cut and 0 ms still cut. Fades play.
- Zoom: GPUI has no glyph transform, so it draws the text at other sizes. Sizes keep to a 0.5% grid (`ZOOM_STEPS`): at most 25 per fitted size, the same every time, so glyphs are rasterised once (GPUI's glyph atlas never evicts). While scaled, each line is cut where it wraps at rest (`wrapped`, from GPUI's own wrap points), drawn unwrapped in a row of the rest line height times the scale, in a block of the rest height: no re-wrapping, no vertical wobble, caption in place.
- Rise draws one block per row of text while it plays (a wrapped line's rows and second-language lines each count), and the whole block at rest, so the end state matches the previews.
- Editor: Effects tab, *Transition* style picker with *Preview* (`SlidePreview::play` → `render_transition`, from a fixed stanza to the sample; both share the sample as their `group`, so the stanza takes the sample's size and the sample ends at its resting size), and the *Length* slider (`Knob::Transition`, clamped 0–2000 ms; hidden for Cut).

## Output layers

- `Live.layers` holds the message, the overlay, the captions and `hide_background`. Every place that replaces `Live` keeps them (`Live { black, layers, ..new }`), so slide changes, item loads, the logo, quick text and the test pattern leave them up; Black covers them and the test pattern hides message, overlay and captions. Draw order and fades: [rendering](../agents/rendering.md#output-layers).
- Each change (`show_message`, `hide_message`, `toggle_overlay`, `toggle_clear_background`, `clear_all`, `toggle_captions`) starts with `locked_out`. Not gated: the message's auto-hide timer (`message_hide`, like a countdown's ticks) and a shown overlay following its settings (`refresh_overlay`, run by `restyle`, which skips it while locked).
- **From a phone:** the remote's Tools tab toggles the overlay and captions, each refused under the lock as the keys are; it never shows, hides or edits a message to the audience ([remote](remote-tabs.md#tools-tab)).
- **Messages** (⌘J, `OpenMessages`): a kit Dialog whose body is the `MessagesPanel` view. Three parts: *Message* (the text, its `{}` fill-in, *Show* and, while one is up, *Hide message*), *Saved messages* and *How messages look*. Pick a saved message (it fills the name and text fields), or type one; a text with `{}` asks for its fill-in, and *Show* stays off until it is filled (`fill`). *Save message* stores the field under the name (or the text's start); a saved message of that name is replaced (the button then reads *Update saved message*), so picking, editing and saving updates it. Each row's trash button deletes it. Both rewrite the `messages` setting at once. The look (top or bottom, text size, ticker and speed, auto-hide minutes; `message_style`) saves as it changes and applies from the next Show.
- A shown message is `Message { text, style, since }`; `since` drives the ticker and identifies it for auto-hide. The toolbar shows a *Message:* pill with *Hide* while one is up, last in its group so nothing moves (narrow windows drop the label, then the text); the stage header shows *On screen: …* unless black or the test pattern hides it.
- **Overlay**: one image copied into `media/` with `db::import_media` and stored by file name in the `overlay` setting (corner, size, margin, opacity too; `Overlay::parse` resolves and clamps). Toggled from the Clear menu, ⌘K and `worshipbadi://overlay`; not saved, so it never comes up by itself at launch. No image chosen → warning pointing at Settings.
- **Clear groups** (the caret joined to *Clear*, a split button filled amber with it): *Clear text* (Esc, `ToggleClear`, unchanged), *Clear background* (toggle: black behind the text, text stays; `toggle_logo` turns it off when the logo goes up, so L never shows black), *Hide message*, *Overlay*, and *Clear all* (⇧Esc: `layers::clear_all` + `cleared`, also ends an override; Black untouched). Clear all takes captions down too (listening goes on; ⌘⇧C brings them back), because ⇧Esc means an empty screen. Esc then brings the text back; the background stays hidden until *Clear background* again.
- LIVE preview tags: *BACKGROUND CLEARED*, *TEXT AND BACKGROUND CLEARED*; the status badge adds a no-background icon (its tooltip says "· no background").

## Identify displays

- Display menu → *Identify displays*: one `PopUp` (non-activating panel, `focus: false`) per display, centred, made borderless (on Wayland a layer-shell overlay, `platform::overlay`), showing the number and `display_name` used by the toolbar menus, and the names of the enabled outputs on it or opening on it next (`outputs_by_display`). All close after 3 s. Where `platform::places_windows` is false a notice explains instead (the badges couldn't be placed).
- Black, Clear, Clear all, the logo, quick text, the test pattern and the lock change the one shared `Live`, so they reach every output, each through its look ([outputs](outputs.md#looks)); Black on a chroma or transparent look empties it to the key instead.

## Tests

`output.rs` (`transition_length_comes_from_the_theme`, `zero_transition_is_a_cut`, `each_style_poses_the_text`, `old_and_new_text_are_never_both_strong`, `unchanged_caption_and_footer_hold`, `every_slide_of_an_item_keeps_the_footer_room`, `an_interrupted_slide_leaves_from_where_it_got`, `rapid_stepping_never_piles_up`, `faded_copies_cover_what_the_rest_stack_would`, `zoom_draws_few_sizes`, `media_crossfades_and_a_video_goes_underneath`, `rise_staggers_the_lines_within_the_length`, `reduce_motion_crossfades_and_cut_has_no_length`, `the_test_pattern_replaces_the_text`, `layers_never_fade_the_text`), `layers.rs` (placeholder, saved messages and style parsing, overlay storage and corner placement, ticker offset, Clear all, caption lines and stacking), `command_url.rs` (`layer_commands`), `library.rs` (logo theme lookup), `settings/themes.rs` (clamp covers the transition), `db.rs` (`theme_json_round_trip` with `transition_ms` and `transition_style`), `theme.rs` (`transition_style_defaults_to_fade_and_round_trips`). The lock gate, overrides, the Messages dialog and how the band, ticker and overlay look need a window and are not unit-tested; check them in the running app.

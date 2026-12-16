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
- `Target::Display(uuid)`, `None` = any free display; `Target::Window` = an ordinary titled, resizable window, 960×540 content kept at 16:9 (`capture_window`, `platform::keep_aspect`). It keeps drawing while covered by other windows (`platform::keep_drawing`: only while something on it changes or moves, at the display's rate), so OBS never streams a frozen slide. macOS needs code for both; on Windows the aspect lock is a subclass and GPUI already keeps drawing covered windows; on Linux neither is done, so the capture window resizes freely and a hidden one may freeze (unverified with OBS) ([platform](../agents/platform.md#current-contracts)).
- Outputs name their look; an unknown name is *Full*. Looks are unique by name: `parse_looks` drops a nameless look or one named like a built-in or an earlier look, and renaming a look rewrites the outputs that use it; deleting one moves them to *Full*. One malformed look makes the whole `looks` value unreadable (no looks) rather than guessed.
- The first output is the audience output from before: it can be turned off but not removed, the toolbar's display menu sets its target, and only it turns Black when its display goes. That button shows a short name (*Display n*, *Window*, *No display*); its menu rows and tooltip use the full `display_name`.

## Looks

- `Look::apply(&Live, themes) -> Live` runs before drawing, so every output keeps `OutputView`'s one drawing path and animates the same way. The operator applies it in `feed_outputs` on every `Live` and `Prefs` change and gives each window its own `Entity<Live>`.
- Theme override: a theme id drawn instead of the slide's (a deleted theme = the slide's). `bible_theme` is the same for passages (`Live.prose`); None or deleted = the look's `theme`. Songs, custom slides, countdowns and quick text follow `theme`.
- **Trap:** whatever builds a `Live` that keeps a passage's background up without its text (Esc, Clear all, leaving the logo) keeps `prose`, or the outputs switch to the song theme's background.
- **Lines** (`max_lines`, 0 = as the slide, the menu offers 1 to 3): `joined` joins a slide's lines ("one / two") into at most that many, shared out as `song::split` does, a line and its translation counting as one; `group` alike, so one size fits the item. `Live.rows` carries the limit to the fit, which shrinks rather than wrap past it ([fitting](themes.md#fitting-the-text)). The slides, the operator, the stage and the remote know nothing of it: no extra key presses. Passages are left alone. Built-in looks have no limit.
- Background: as the theme says, black, a chroma-key colour (`chroma`, one of OBS's chroma-key presets, `KEY_COLOURS`), or transparent. Black, chroma and transparent replace the theme's background with a colour and drop its dim, and ignore Clear background.
- Layers on or off: text (empty text also hides caption and footer), media (`Live.media`), message, overlay, captions.
- **Black on a keyed look** (chroma or transparent) empties the picture instead of covering it: text, media and layers fade out and the key colour stays, so Black never puts a black frame over the camera picture.
- Built-ins (`all_looks`): *Full* (default, everything as is), *Lower third on green* (the preset theme named "Lower third", found by name, on green, text and captions only), *Text only* (the slide's theme on black, text only). They can't be edited; *New look* copies any look. A user look's row labels its *Theme*, *Bible passages*, *Lines* and *Background* menus, shows its layers as checkboxes, and deletes from a red trash icon after a confirmation. Their names are stored in English and shown translated (`look_label`, [i18n](../agents/i18n.md#never-translate)).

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
- While any output window is open on a display, the displays and the computer don't idle to sleep: outputs share one `platform::DisplayAwake` (`display_awake`), dropped with the last and at quit. macOS: an `NSProcessInfo` activity, seen in `pmset -g assertions` as "An output is showing". Windows: `SetThreadExecutionState` (compiled, never run). Linux: the desktop portal's Inhibit with its Idle flag (ashpd, on a thread of its own; GPUI's own call asks only for Suspend), which GNOME's and KDE's portals take; without one (wlroots' portal alone) it logs a warning (compiled, never run). Capture windows don't hold it.
- macOS `cover_screen` and `borderless` change the style mask on the next run-loop turn (`later`): inside the update that opens the window, AppKit's resize callback found GPUI borrowed ("RefCell already borrowed") and the resize was lost. `later` skips a window GPUI removed meanwhile (GPUI clears its delegate at once), and the covered capture window's pump draws its layer in that block (`display`), never only marks it: a mark left for Core Animation's flush, with a close in the same turn, gave GPUI a frame request for a removed window ("window not found", about 1 e2e run in 4).

## Placed by hand (GNOME and X11)

Where `platform::places_windows` is false (Wayland without layer shell, such as GNOME; any X11 session) the app can't put a window on a chosen display ([platform](../agents/platform.md#current-contracts)). Outputs on a display and the stage display then open as ordinary 960×540 windows wherever the desktop puts them (`Placement::ByHand`, `by_hand_window`), and the operator moves and fills them. macOS, Windows and layer-shell compositors never take this path.

- **The window** (`output::ByHand`, drawn by `OutputView` and `StageView`): while windowed, a bar across its top says "Drag this window by this bar onto Display n · size…" (the display `assign` gave it, unless that is the operator's own; else "onto the projector"), with *Fill screen*. The bar starts the desktop's window move (`start_window_move`), needed on GNOME, which gives GPUI windows no frame. *Fill screen*, a double-click or F11 call `toggle_fullscreen` (the desktop fills the monitor the window is on); Esc, F11 or a double-click leave. Filled, nothing is drawn over the slide except, while the window has the focus, "Esc, F11 or a double-click: back to a window". Filling from the window gives the focus back to the operator window.
- **Focus:** the desktop focuses a new window (Mutter activates it), so 300 ms after one opens the operator window asks for it back (`give_back_focus`); Mutter grants that only after a recent key press or click in the app.
- **Notices:** showing outputs says what to do each time (every showing opens the windows afresh); the toolbar display tooltip and Settings → Outputs say it too. Identify displays answers with a notice instead of badges.
- **Lost and back:** a window placed by hand never counts as moved. Its `cover` is the display it fills (`follow_fill`, run by `sync_output` when it fills or leaves), else the display it opened for unless that is the operator's. When that display goes, the window closes, the first output turns black and waits; on return it reopens as a window (not filled) with a notice to drag it back. This matters: Mutter keeps an unplugged fullscreen window fullscreen on another monitor.
- An output with nothing chosen opens even with no free display (X11 offers one); one whose chosen display is missing waits, as elsewhere. Hiding outputs closes the windows, so showing them again means dragging again: use Black or Clear during a service.
- X11: one display (GPUI's), so the bar says "onto the projector" and the window manager fills the monitor the window is on (EWMH). Proper monitor support needs RandR displays through shared code ([platform](../agents/platform.md#current-contracts)).
- Checked: headless Mutter 51.2 with two virtual monitors (protocol logs: opens once, sized 960×540 with the app id; `set_fullscreen(NULL)` fills its monitor; unplug closes it; replug reopens it as a window; the stage opens once); Hyprland with by-hand forced, and Xwayland (screenshots: bar, F11 fill on the second output, hint while focused, Esc, unplug, replug). Unverified: dragging with a real pointer, GNOME Shell's top bar and focus rules, an X11 window manager other than Hyprland's, the focus hand-back after a real key press.

### Manual check: GNOME with a projector

1. Plug in the projector as a second, extended display. Start the app, load a song, show a slide.
2. Press Ctrl+Shift+O. A notice says the app can't put the output on the projector itself. A 960×540 window titled with the output's name opens, probably on your screen, with a dark bar across its top naming the projector's display (number and size). Your keys should still move slides; if not, click the operator window and say so.
3. Drag the window by the bar onto the projector. Click *Fill screen*. The projector shows only the slide, over GNOME's top bar if it is there, with no bar or hint. Keys in the operator window move slides on it.
4. Click the projector's output once: "Esc, F11 or a double-click: back to a window" appears at its bottom. Press Esc: it is a window again. Double-click it: it fills again. Click back in the operator window: the hint goes.
5. Ctrl+Shift+M (stage display) with a third display, or on your own screen: the stage window has the same bar and fills the same way.
6. Unplug the projector's cable while filled. The output closes at once (it must not cover your screen), the toolbar shows black, a notice says the projector disconnected. Plug it back: the output reopens as a window, black, and a notice says to drag it onto the projector and fill it. Do that, then press `.`.
7. Display menu → *Identify displays*: a notice instead of numbers. Settings → Outputs and the display button's tooltip mention dragging and *Fill screen*.
8. Quit and relaunch: the output opens on your screen again when shown (GNOME doesn't remember where).

### Manual check: X11 (for example Linux Mint) with a projector

1. Log in to an X11 session with the projector extended. The display menu offers one display: X11 shows all monitors to the app as one.
2. Ctrl+Shift+O: a normal window with the window manager's title bar and the app's bar ("onto the projector"). Drag it onto the projector (by either bar), click *Fill screen* or press F11: it fills the projector only, and your keys still drive the slides.
3. Esc or double-click in it goes back to a window. Clicking *Fill screen* while it is on your own screen covers your screen: Esc or a double-click in it, or Ctrl+Shift+O from the operator, gets you out. Say if anything stays on top of the filled output (panels, other windows).
4. Unplugging the projector is not noticed on X11 (the app sees no monitor change): report what the window manager does with the filled window.

## Video layer

macOS only.

- An `OutputView` draws a theme's looping video (take 0) with `Motion::Plane`: `video_plane` ([video.rs](../../src/video.rs)) shows an `AVPlayerLayer` on the shared player through GPUI's public `NativeView` (a view beneath GPUI's, seen through a hole in its Metal layer), one per window and file, kept while both are: hidden under Black or a picture, it shows its held frame at once when the background comes back (a new layer takes 13–21 ms to show its first frame). The window server composites each frame, so window capture and `screencapture -l` see the video; the output redraws once a second (`KEEP_ALIVE`; twice a loop for a clip under 2 s, else its two queued copies run out between draws and the layer shows black) to keep the player (approved change, 2026-12-15; before, about 33 draws a second). A covered window (`WindowVisibility::Hidden`, another app's windows over the whole app) draws it as `video_layer` does, pumped by `platform::keep_drawing`: there the window server updated the layer only now and then, and capture held one frame 0.2–0.5 s.
- Trap: the layer applies the file's rotation (a phone's portrait clip stands upright, cover-cropped), as stills do (`video::poster`), but frames drawn in the app (LIVE, a covered capture window, media videos, the stage, previews) come unturned from `AVPlayerItemVideoOutput`, so LIVE shows it sideways (checked 2026-12-15; before, the output too). Turning them needs a rotation pass or an `AVVideoComposition` on every item; not done. Pixel aspect and HDR, which the layer also applies, were not checked.
- What GPUI paints after it covers it: dim, text, Black, the fades (the old background drawn over the new). Element opacity never reaches it, so video to video still dips through black. Elsewhere `video_plane` is `video_layer`; media videos, the stage and previews keep drawing frames (a played-once video must hold its last frame).
- Checked on a Mac with a 1080p projector and a capture window (2026-12-15): text, Black and Clear background fades frame for frame as before, a resize, close and reopen, no black frame across loop wraps (about 100 captures); the `video_background`, `video_under_media`, `video_covered` and `video_short_loop` e2e scenarios. Not checked: unplugging, a display move, a transparent look over video in OBS.

## Sound

- Video players are shared per file and take, so every output draws the same player. Only the window for `sound_output` (the first enabled output on a display, else the first enabled window) is built with `sound: true`; only it calls `video::set_sound`, on change and on release. If that output's look hides media, no output plays the sound.
- shortcut (in `main_output_on`): the stage display keeps off only the first output's display.

## OBS

User steps are in the root README (*Streaming and OBS*). Window capture of the **Window** output plus a Chroma Key filter (key colour type matching the look's colour), or no filter with a Transparent look. None of this uses the network: OBS reads the window from the OS. On Windows OBS was not run; a covered capture window was checked through `PrintWindow` instead.

## Tests

`outputs.rs`: each built-in look's transformation, transparent and custom looks, `outputs` parsing with the `output_display` migration and fallbacks, `looks` parsing, `sound_output`. `output_window.rs`: single-output behaviour kept (`output_fix`, `assign`), displays shared out and a missing display waiting. `settings/outputs.rs`: free look names, look summary. Not unit-tested: windows placed by hand (`follow_fill`, `ByHand`); see the manual checks above. `platform::windows`: the aspect lock's arithmetic. Not unit-tested: windows opening, the capture window's aspect lock on the Mac, transparency in OBS, the Settings page; check them in the running app.

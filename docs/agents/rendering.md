# Rendering and output

Read when: what the output shows, fades, clear/black, font fitting, previews and thumbnails, the projector window, video backgrounds. Related: [architecture.md](architecture.md), [themes](../features/themes.md).

## Ownership / entry points

| Concern | Source | Responsibility |
|---|---|---|
| On-screen state | `Live` in [output.rs](../../src/output.rs) | Text, caption, footer, slide group, theme, black, layers, media |
| Output layers | [layers.rs](../../src/layers.rs) | Message band/ticker, corner overlay, live captions, Clear background ([live controls](../features/live-controls.md#output-layers), [captions](../features/listener.md#captions)) |
| Projector window | `OutputView` | Observes its output's `Live` (the shared one through a look); animates text transitions (several slides may be leaving at once), crossfades background, media and the black overlay |
| Shared renderer | `render_slide`, `render_background`, `render_text` | Used by the output, operator preview, thumbnails and the theme editor |
| Full-screen cover | `platform::cover_screen` | macOS: borderless window over the whole screen, menu bar included; Windows: a subclass; Linux: `platform::overlay` makes it a layer-shell surface before it opens ([platform](platform.md)) |
| Video backgrounds and media videos | `video_layer`, `media_video` in [video.rs](../../src/video.rs) | AVFoundation decode, drawn with GPUI `surface`; also plays background audio. Windows builds [video_windows.rs](../../src/video_windows.rs) (Media Foundation, frames as images); Linux [video_linux.rs](../../src/video_linux.rs) (GStreamer, frames as images); other systems [video_none.rs](../../src/video_none.rs) (black, silent) |
| Media-bin pictures, PDF pages, videos | `render` in [media.rs](../../src/media.rs) | [Media bin](../features/media.md) |

## Current contracts

- `Live` meanings: empty `text` = cleared (caption and footer hidden, background kept); `black` fades everything, background included, and survives slide changes; `group` holds every slide of the item so the font size fits the largest and doesn't jump between slides; only an item's first slide has the `footer`, but every one keeps its room (`footer_room`, set wherever an item's slides are built) so the text doesn't shift; `test_pattern` draws `render_test_pattern` in the text layer instead of the text.
- A `text` line starting with `SECONDARY` (U+001F) is a second-language line drawn smaller under the one above and fitted with it; text without one draws as before. UI showing slide text as text strips it with `plain_text` ([bilingual](../features/bilingual.md#how-the-second-language-travels)).
- The logo, quick text and test pattern are plain `Live` values the operator puts up (`Operator.over`); nothing in the renderer knows about them except `test_pattern` ([live controls](../features/live-controls.md)).
- When replacing `Live`, keep the current `black` and `layers` (`Live { black: l.black, layers: l.layers.clone(), ..new }`). Dropping them un-blacks the screen or takes the message, overlay and captions down.
- Every size is a proportion of the target size (theme sizes are % of screen), so previews look exactly like the output. Never use fixed pixel sizes inside the renderer.
- `fit_font` picks one size for the slide group that fits the box; lyrics lines are kept unwrapped while that is readable (h/14), long ones wrap. `Live.prose` (Bible slides: `SlideItem.verses` is set) takes the bigger of one line and wrapped, so a short verse never sets smaller than a longer one. Anything that builds or copies a passage's `Live` sets or keeps `prose` (`slide_live`, `first_slide`, the stage). Its tests pin these properties.
- **Small sizes set wider:** Core Text tracks the system font wider at small sizes (about 19% at 6 px), so text measured at 100 px wrapped early in thumbnails and NEXT. `render_text_at` re-measures the widest line at the fitted size and shrinks by that ratio, so the text takes the same share of the box, and wraps the same, at every size. Measure any new fitted text the same way.
- Text and background transitions take the incoming theme's `transition_ms` (`transition`; 0 or the Cut style = cut); the black overlay always takes 400 ms (`FADE`). The background fades only when `background` or `dim` really changes (`fades`), so stepping through slides never restarts a video.
- `fades` decides *whether* text and background change; `Moment::pose` decides *how* the slide text looks partway: how far it came in (its own style), then how far it has gone out (the next slide's style). Old text is gone before new text is well in. Only the slide text moves; caption, footer, media, background and output layers only fade, and a caption or footer both slides share holds (`holds`). Detail: [live controls](../features/live-controls.md#transitions).
- Trap: GPUI's `.opacity()` multiplies into every glyph on its own; it never composites a subtree. Text with a shadow or outline (`with_effects`) must be told the opacity it is faded to, so `faded_copy` keeps the stacked copies from showing through half-faded text; at rest it draws as before.
- Reduce Motion never moves anything but keeps fades: `motion` turns moving styles into Fade; black and message fades play too.
- Only `OutputView` animates. Every preview (LIVE, NEXT, thumbnails, stage, editor cards) draws the end state through `render_slide`/`render_text`; the theme editor plays a transition only on *Preview* (`render_transition`). Keep any new preview at the end state.
- GPUI's `surface` ignores opacity: on macOS a video can't fade in. A new video goes underneath while the old background fades out; video to video dips through black. Media videos follow the same rule (`media_change`). Windows frames are images and do fade; the logic is the same.

## Output layers

- Draw order, in `OutputView` and `render_slide` alike: background (black instead while `layers.hide_background`), `Live.media` (a media-bin picture or video covering the background), slide text, overlay, message, captions, then Black over everything. The test pattern hides overlay, message and captions. `Live.media` changes with the text (`fades` compares the whole `Live`) but crossfades on its own like a background (`prev_media`, `media_change`), under all the text: the new over the old, so unchanged media never dips.
- Fully black (Black on and its fade done; in `render_slide` whenever `live.black`), only the black layer is built: no text fitting, no ticker frames. Its videos are kept, not drawn (`keep_videos` → `video::keep`), so a playing video is at the right place when Black lifts. During the fades everything is drawn as usual. Anything new drawn under Black must not need a draw to stay correct.
- `fades` ignores `layers` for the text: a message, overlay or caption change never crossfades the slide (captions change word by word and always cut; `captions_never_crossfade`). `hide_background` counts as a background change. The message fades on its own (`prev_message`, `FADE`); the overlay cuts. Under Reduce Motion a ticker stands still, wrapped to two lines.
- Consumers: the output and the LIVE preview draw `Live.layers`. Thumbnails, NEXT, the song editor's cards, the theme editor and the stage's slides build `Live` without layers, so they show slides, not output state. Keep it that way for any new preview.
- Sizes are shares of the target size (message text % of height, overlay height and margin % of height), so the LIVE preview matches. A ticker asks for animation frames while drawn, in the operator window too, where they redraw only the preview pane ([ui](ui.md#current-contracts)).

## Projector window

- Several outputs ([outputs](../features/outputs.md)), each its own `OutputView` fed the shared `Live` through its look (`feed_outputs`); never add a second drawing path for a look. Displays: `assign` (a chosen display, else a free non-operator one; the first output falls back as the single output always did).
- On a second display it opens as a non-focused `PopUp` (on Wayland a layer-shell overlay, `platform::overlay`) and `cover_screen` makes it borderless over the menu bar. "The operator's own screen" is `platform::primary_display`. On the operator's own screen it opens as a normal 960×540 window so the controls stay visible.
- Display changes, wake from sleep and the cover window changing screen all run `sync_output` ([output_window.rs](../../src/operator/output_window.rs)); the pure `output_fix` decides. Per output: a lost display closes the cover (macOS would move it over the operator's controls) and marks it waiting; its return reopens it. Only the first output turns black on loss and stays black on return. Never un-black automatically.
- *Identify displays* opens a borderless non-activating badge on each display (`badge_window`, `borderless`) for 3 s, naming the outputs on it; never give it focus.
- The stage display is another projection window built with the same `projection_window`; it only reads state and never shares the first output's display except on the operator's own screen (`main_output_on`, [stage](../features/stage.md)).
- Output, capture and stage windows open `unthrottled`: GPUI caps a window that isn't key (an output never is) and any window in Low Power Mode at ~30 FPS, so fades would play at 30. They draw at the display's rate only while something animates; idle they draw nothing. The badge, operator and Settings keep the caps. Any new window that shows `Live` needs the same.
- Trap: GPUI stops drawing a fully covered window (occlusion), but a window capture (OBS) still records it. A capture window runs `platform::keep_drawing`, asking AppKit to draw it about 30 times a second while hidden; any new window meant to be captured needs the same.
- Trap: gpui-fast reports every macOS display at origin 0,0, so rearranging displays fires no event; the window's own display observer covers that case. Hardware unplug paths are unit-tested only.

## Video backgrounds

- One shared player per canonical file path and **take**: take 0 (backgrounds, previews, thumbnails) is shared, muted and looping; a media-bin video gets a new take each time it goes live, so it starts over, and the output and LIVE preview share it. Black until the first frame, black if the file can't play (logged once per file).
- Each view gets one wake-up per frame, at the video's frame rate (the view that drew it: in the operator a `Pane`, never the whole window); a paused or ended video, or one kept under Black (`video::keep`), only one a second (`KEEP_ALIVE`). Players nobody has drawn or kept for 3 s are stopped and dropped, so a view still showing one must keep drawing it at least that often, or the next draw starts it over.
- Players are keyed by canonical path, remembered per path asked for (`Players::key`; forgotten past 64), so two spellings of a file share one player without resolving the path every draw.
- Sound: only the take `video::set_sound` names plays aloud, and only the one `OutputView` built with `sound` calls it (`sound_output`; the live media take, none while Black or once that output closes), so other outputs and previews never make sound ([media](../features/media.md#showing)). Needs the main thread (`MainThreadMarker`).
- The backend is compiled three times: in the app, in `tests/video.rs` and in `examples/video_demo.rs` via `#[path]`. Keep `video.rs`, `video_windows.rs`, `video_linux.rs` and `video_frame.rs` free of `crate::` paths.

### Windows backend

- [video_windows.rs](../../src/video_windows.rs): one `IMFMediaEngine` per player in frame-server mode on a shared Direct3D 11 device; every call on GPUI's main thread (a COM STA); its header states the thread model. Media Foundation decodes (GPU where it can), plays sound and syncs on its own threads.
- Frames: a ticker polls every engine every 8 ms (`OnVideoStreamTick`, with 1 ms Windows timers while it runs) and redraws only views that drew an older frame; the views of a player nobody drew for a second (paused, ended, kept under Black: `Viewers::keep`) once a second, so it isn't dropped. A view copies the frame at its drawn size, never larger than the video (`TransferVideoFrame` → BGRA texture → read back → `RenderImage`); the replaced image is dropped from every window's atlas (`cx.drop_image`). Copies under 640×360 refresh at about 15 fps. Pure rules and tests: [video_frame.rs](../../src/video_frame.rs).
- Sound: audio files and videos' sound play through the same engine. Loading opens the sound device: 0.5–2 s on a real PC before `duration()` is known (a silent video loads in about 0.3 s), so time playback from the load, not from `open_here`. Mute and dropping a player (`Shutdown`) silence it within about 150 ms; a looping AAC file dips for tens of ms where it starts over. Checked on a Windows 11 PC.
- Failures (missing file, no decoder, no Direct3D video device, device lost) log one line and draw black, as on the Mac. Trap: a failed entry stays failed for the session, even after the GPU recovers (`shortcut:` in source).

### Linux backend

- [video_linux.rs](../../src/video_linux.rs): one `playbin` per player, its video sink an `appsink` taking BGRA at the video's size, sound through `autoaudiosink` (a silent fake sink without a sound device). Take 0 decodes no sound at all. GStreamer and GLib are loaded at run time (`gst()`; [platform](platform.md#current-contracts)); the header states the thread model.
- Frames: the Windows ticker, `Viewers` and copy sizes ([video_frame.rs](../../src/video_frame.rs)); the appsink's callbacks only keep the newest sample. A view copies it on the CPU: as is at the video's size, else `shrink` (up to 4×4 samples per pixel). 1080p is converted to BGRA on the CPU on every core (`element_setup`).
- Looping is a segment seek restarted from the bus's sync handler (`segment_done`). **Trap: never use playbin's `about-to-finish`**: with a file that has video and sound it deadlocked GStreamer 1.28 at the end of the first pass, and the main thread with it (in `query_position`). **Trap: keep the system clock** (`pipeline_use_clock`): on the sound card's clock, the picture of a looping file with sound stalled 75–150 ms at each wrap.
- **No network:** loading gives rank none to every URI source but `file`, every adaptive (HLS, DASH) demuxer and libav's demuxers (`lock_out_network`); players only get `file://` URIs. `tests/video.rs` checks an HLS playlist named `.mp4` connects nowhere.
- Failures: a missing plugin is named (from GStreamer's missing-plugin messages) and fails at load, in about 10 ms; `length_ms` (a `GstDiscoverer`) fails the same way, so the media bin refuses the file at import. A file that hasn't loaded in 10 s fails. Checked on the aarch64 VM with software rendering only: smoothness and CPU on real hardware are unverified.

## Change safely

- A new `Live` field: set it everywhere a `Live` is built in the operator (`slide_live`, `restyle`, `toggle_clear`, `show`, `set_live`, previews) and decide whether changing it should fade text. Replacing `Live` keeps `black` and `layers` from the old value.
- `Live.countdown` marks a running countdown; the operator rewrites `text` each second and `fades` skips the crossfade for those ticks ([services](../features/services.md#custom-slides-and-countdowns)).
- After touching fades or fitting, run the output tests (`cargo test output`) and look at the real output window; tests cannot see visual glitches.
- Video changes: run `cargo test --test video` (needs `ffmpeg`; see [development.md](development.md)) and the `video_demo` example. The Windows backend runs only on Windows: CI's `cargo test` (no sound device, so no sound checks), or a Windows PC or VM; the Linux one on Linux (CI's job runs its sound checks against GStreamer's silent sink).

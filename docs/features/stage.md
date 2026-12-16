# Stage display

A confidence monitor for the band, singers and preacher: the slide on screen now, the next one, item titles, the time of day, a running countdown, the loaded item's planned time left, service and sermon timers and a stage-only message, in one of five layouts. Cross-cutting rules: [rendering.md](../agents/rendering.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Stage window, view, display choice, display sync, clock | [operator/stage.rs](../../src/operator/stage.rs) (`stage_screen`, `choose_stage`, `sync_stage`) |
| Layouts, timers, message, their menu items and toolbar readout | `StageControls`, `StageLayout`, `StageLanguage`, `Stopwatch`, `sermon_text`, `stage_controls_menu`, `render_stage_timers` in [operator/stage.rs](../../src/operator/stage.rs) |
| Chords layout drawing, the chord text for now and next | `chord_chart`, `Operator::stage_chords` in [operator/chord_chart.rs](../../src/operator/chord_chart.rs) |
| What's next (shared with the NEXT preview) | `up_next` and pure `next_target` in [operator/mod.rs](../../src/operator/mod.rs); `first_slide`, `item_at` in [operator/service.rs](../../src/operator/service.rs) |
| Shared window plumbing with the output | `projection_window`, `screen_list`, `from_outside` in [operator/output_window.rs](../../src/operator/output_window.rs) |

## Contracts

- **Read-only.** The stage reads the `Operator` and `Live` entities and never writes `Live` or touches the output window. It holds a `WeakEntity<Operator>`: a strong one would keep the app from quitting when the operator closes.
- **The wireless display reads the same gathering.** `stage_wire` turns `stage_info` into the JSON phones and TVs draw ([remote](remote.md)); a new thing on the stage goes in `StageInfo`, `stage_wire`, `wire::Stage` and `src/remote/web/stage.js`, or the two displays drift apart.
- **One "what's next".** `up_next` feeds both the operator's NEXT preview and the stage; change it, never a copy. At the end of a service item it returns the following item's first slide via `first_slide`, which must stay in step with `build_song`, `build_chapter` and `build_custom` (theme, footer, group, the item's own translation and second translation). It reads the database only at an item's end, cached in `next_first_slide` (cleared by `refresh_service` and `restyle`).
- **The band's song stays** until another slide is shown: what the stage reads of the item on screen (title, section, chords) comes from `item_on_screen` ([place.rs](../../src/operator/place.rs)), never from the loaded item, which the operator may have changed already.
- When the audience output is cleared or black, the stage still shows the words with a *CLEARED* or *BLACK* badge. The logo screen shows a *LOGO* badge (black wins over it, it wins over cleared).
- An audience message on screen shows as one amber line, *On screen: …*, in the header (`StageInfo.on_screen`; not while black or the test pattern hides it). The stage never draws the message band or the overlay. Live captions draw over the layout's bottom (or top) only when Settings → Sermon Listener → Captions → *Stage display* is on (`StageInfo.captions`, off by default; [listener](listener.md#captions)).
- Text is drawn with `render_text` and a fixed high-contrast stage theme (a song's slides at one size, whatever the output's theme), so it gets the output's font fitting without theme backgrounds or video. A media slide (now or next) shows its file's name instead (`stage_info`), and the header shows a media video's or audio's time left and a slide show's next slide (`StageInfo.media_times`, [media](media.md#showing)).
- Timers and the message live in `Operator.stage_controls` and reach the stage through `StageInfo`, like everything else; they never touch `Live`.
- `StageView` redraws only when its gathered state changes (the operator notifies for every change of its own, most of which the stage doesn't show), gathering once per turn however many notifies came (`refresh_soon`). Its tick (`tick_every`) wakes at the minute's turn when only the clock shows (looking at least every 5 s, `wait_for`, so a sleep or a clock or time-zone change shows within seconds; a look that changes nothing redraws nothing), each second while a timer, countdown (live or in NEXT, `next_counts`), item time or live video shows (a video's time left appears once its player knows its length), every 250 ms while a media time shows (a playing video wakes only the operator's preview, so it never reaches the stage); a new state that ticks belongs in `tick_every`. The words are a cached child view (`StageSlides`), so a tick or a message's flash redraws only the header and banner. The clock uses `platform::short_time` with the system's own locale (`None`; short style) because std has no local time zone.

## Display choice and lifecycle

- `stage_display` setting: a display UUID, empty or missing = Off. A per-window setting, not in `Prefs`. The stage reopens on it at launch.
- ⌘⇧M (`ToggleStage`, `Operator` context, so it works while typing) turns it off, or on: on a display that is neither the operator's nor the output's, else the operator's.
- `stage_screen` (pure, tested) never picks the output's display unless that is the operator's own screen, where both are plain windows. The output's display means the first output's ([outputs](outputs.md)): where it covers now if open, else its chosen display, else where it would open; other outputs' displays are not kept free.
- `sync_stage` runs after every `sync_output` (display changes, wake), on the stage window's own display events, and when the output opens or changes display. A lost display closes the stage at once with a notice and reopens it on return; the output moving onto its display makes it step aside.
- Where `platform::places_windows` is false the stage opens as a window the operator places, with the output's bar and *Fill screen* (`ByHand`, [outputs](outputs.md#placed-by-hand-gnome-and-x11)); it then never counts as moved.
- `StageWindow.handle` is `None` while opening, which stops a burst of display events opening two windows. Closing the stage's plain window turns it Off and saves that; closing from code or ⌘Q doesn't.

## Layouts, timers and message

- **Layouts** (`stage_layout` setting, default `lyrics`; an unknown value falls back to it): *Lyrics* (now, then NEXT below), *Lyrics, large* (the slide alone, `large_theme`), *Next up* (now and next at equal height), *Timer* (huge clock and timers, no words), *Chords* and *Whole song* (both below). Every layout keeps the CLEARED/BLACK badge, the countdown and the message banner in its header or body. Layouts ending in words leave the side margin (2 vh) below them (`edge`, taken from the last slide's height).
- **Language** (`stage_language` setting: `both`, `first`, `second`; default and unknown: both): `StageLanguage::of` drops the other language's lines in `Slides::of`, from the slide and from its `group`, or the size would still fit the hidden lines. The second alone is drawn as the first is; a slide without the language shows what it has; chord charts are in the original only. The wire keeps both languages and names the choice, so `spoken` in `stage.js` mirrors this.
- **Timers** are session state (`Stopwatch`, lost at quit): *Service* and *Sermon*, counting up as m:ss, h:mm:ss from an hour. Started, paused and reset from the Stage menu; ⌘⇧T (`ToggleSermonTimer`, `Operator` context, works while typing) and the toolbar readout start/pause the sermon timer. A timer shows once started.
- **Item time left**: with a planned length on the loaded service item ([services](services.md#run-down-timing)), `item_left_text` shows "Item 3:12 left" in the header (an *ITEM* readout in *Timer*), amber in its last minute, then "+0:40 over" in red: the sermon colours. The next item's name carries its length ("Then: Offering · 5 min"); *Lyrics, large* and *Timer*, which have no NEXT bar, show it in the header.
- **Sermon target** (`stage_sermon_minutes` setting, default 30, picked from `SERMON_LENGTHS`): `sermon_text` turns amber in the last 5 minutes (target included), red past it, then shows overtime as `+m:ss`.
- While a timer runs, a one-second task (`StageControls.tick`) redraws only the toolbar pane so its readout ticks; the stage needs none, its own one-second tick recomputes `StageInfo`, and phones count from the start time. Reset drops the task once no timer runs. The readout sits right of the toolbar's spacer, in tabular digits, so it never moves a control.
- The toolbar's *Stage* menu button keeps that label (selected while a display is chosen); off / *Display n* / waiting is in its tooltip and spoken name.
- **From a phone:** the remote's Tools tab starts, pauses and resets the timers (`run_timer`, `reset_timer`) and sends or clears the message (`send_stage_message`, the same presets), while the output is locked too ([remote](remote-tabs.md#tools-tab)).
- **Message**: *Stage message…* opens a dialog (text field, preset buttons that send at once, Send, Clear); *Clear stage message* in the menu. A banner 14% of the height, amber with black text, flashing white for 3 s via `with_animation` keyed by the message's number. GPUI draws a one-shot animation's end state under Reduce Motion, so the end state must stay steady amber.

## An item's own note and layout

- `ServiceItem.band_note` and `stage_layout` (*Note for the band…* and *Stage layout* in a service row's menu; not for headers) apply while the item is **on screen**. `read_stage_choices` keeps them in `StageControls.item`, read again when another item is shown (`set_live_item`, the only way to set `live_item`) and when the list is; with the row gone (another service opened, the item removed) they stay. Before anything is shown, the loaded item's note shows, its layout doesn't.
- A layout this version doesn't know counts as none and is written back. Order: the device's own, the item's, the Stage menu's.
- The note is the `note` event, to stage screens only (`screens_only`): `stage` goes to phones too, so it is never in it. Never put the operator's `note` on the stage.

## A device's own choices

- *This screen* on `/stage` (a button beside *Full screen*; a panel worked by touch, mouse or a TV remote's arrows, OK and Back) picks a layout, steps for the chords and a language **for that browser only**, kept in its `localStorage` (`worship-badi-stage`; without storage, until the page closes). Nothing is sent back, so the wire carries what any choice needs: both languages, and chords in every layout.
- *My chords* moves what the band already reads (−11…11, on top of *Transpose for the band*). Sharps or flats depend on the song's key, which the page doesn't know: `Slide.flats` (`chords::flats_by_step`) has a bit for each of the 12 steps.

## Chords layout

- *Chords* (`chords`) draws now and next like *Lyrics*, but from `SlideItem.chords` ([songs](songs.md#chords)): each line split (`chords::Line`, shared with [print](print.md#chords-above-the-words)) into words that never wrap apart, every chord in `CHORD` blue at 60% of the lyric size stacked over the text it starts, so it begins where its syllable begins; chord-only lines as a row of chords. `fit` sizes the lyrics to the line count (a chord row adds 60%) and an estimated width (marked `shortcut:`). A slide without chords (a passage, a custom slide) is drawn by `render_text` as in *Lyrics*. The other layouts read `Live.text`, which never has them.
- `StageInfo.now_chords`/`next_chords` are gathered in every layout, for a tablet that chose this one for itself; the wired display draws them only here. The next slide's index comes from `next_target` with `up_next`'s arguments; the following service item's first slide (at an item's end) shows its plain words (marked `shortcut:`). Text that isn't the slide's own (a countdown, quick text) falls back to `Live.text`.
- **Transpose for the band** (`StageControls.transpose`, session only, −11…11): Stage menu *Down a semitone*, *Up a semitone*, *Reset*; the header shows *Transpose +2* in this layout. It moves the stage chords only, spelled for the loaded song's key moved as much; the song is transposed in its editor instead.

## Whole song layout

- `whole_song` ([place.rs](../../src/operator/place.rs)) gives every slide of the item **on screen** (`item_on_screen`, so loading the next one changes nothing) and the slide: corrections, a slide show's own moves (`slide_moved`) and going back follow with no code of their own. None for a countdown, media, quick text and the test pattern, and while the words up aren't that slide's (choices that wait for the next slide, an edit under Lock): the layout then looks as *Lyrics*, so no verse is lit that the audience isn't seeing.
- Wired: no scrolling. `first_shown` picks the first slide to draw from estimated heights (`song_rows`, marked `shortcut:`), and drawing stops at 1.5 views, so a long psalm costs no more than a song. Fixed text size (5 vh). Words only, no chords.
- Wireless: the `song` event (`wire::Song`, label and lines per slide) goes to stage screens only, when the slides change; `Stage.at` (its token and the slide) moves in it, and a page draws the two together only when the tokens match. The page scrolls to the slide when it, the size or the window changes, so a player may read ahead. It is sent whatever the layout, since a device can choose this one for itself.

## Tests and verification

`next_target`, `stage_screen`, timer formatting, sermon pace thresholds and overtime, the item time-left text, `Stopwatch`, layout/length setting fallbacks, the Chords layout's word grouping and sizing, and *Whole song*'s first slide have unit tests. The Chords layout, band transpose and the item time left were not checked in the running app. Layouts, timers, message and ⌘⇧T were not checked in the running app. Checked in the running app on one screen (normal window): slide, clock, NEXT across items, CLEARED/BLACK, countdown, ⌘⇧M, relaunch. Not verified: anything needing a second display (full-screen stage, disconnect, output clash), the toolbar menu, light appearance. On a single laptop macOS pauses drawing the stage window while it is fully covered.

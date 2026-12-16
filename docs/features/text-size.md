# Text size of the app's windows

Read when: changing a size, width or row height in the operator window, Settings or a dialog, or the *Text size* setting. The size of the slides' text is another thing: [fitting the text](../agents/rendering.md). Related: [ui.md](../agents/ui.md).

## How it works

- *Settings → General → Text size* saves `text_size` (`TextSize` in [settings/mod.rs](../../src/settings/mod.rs)): *Normal* is 16 px to the rem, *Large* 20 (1.25×). Missing or unknown reads as *Normal*. Not in `Prefs`.
- `apply_text_size` (at launch, and when the setting changes) puts it in the kit theme's `font_size`. The kit's `Root` makes that the window's rem size at every frame, so every `text_*`, `gap_*`, `p_*`, `h_*` and kit button follows, in all the app's windows at once.
- **Outputs, the stage display and the identify badges have no `Root`** and draw slides in `px`: their rem stays 16 and nothing in them follows. Print, the phones' pages and the slide previews don't either (previews fit their text at the frame's own size, so lines break as on the output). Never use `scaled` or `cx.theme().font_size` in code that draws any of those.
- *Normal* must look exactly as it did without the setting. What gives way only for *Large* asks `large_text(cx)`.

## Writing a size

- A fixed size that has to hold text: `scaled(180.)` (rems) or, where `Pixels` are needed (a dialog's `.w`, a list's row height, a measured budget), `scaled_px(180., cx)`. Both take the points at *Normal*. A `px(…)` is for what must not grow: previews, thumbnails, borders, icons inside a fixed frame.
- **Trap:** some kit parts are `px` whatever the rem: tabs, switches, the title bar, a notice's width, a dialog's padding. Their words grow, the part doesn't.
- **Trap:** a virtual list keeps the heights it measured. `Operator::new` measures the song list again (`measure_song_rows`) and calls `remeasure` on the slide, service and verse lists when the kit theme changes; a new virtual list needs its line there.
- **Trap:** `pane_sizes` can say less than the library pane's minimum after the window got smaller. Use `library_w`.

## What gives way at 980×600

Everything an operator needs in a service has to fit the smallest window, with *Large*, in all six languages.

| Place | With *Large* |
|---|---|
| Library pane | Its minimum is 270 pt at *Normal* and 330 here: the five tab labels need it (`library_min_w`) |
| Toolbar | The same steps to icons as at *Normal*, with the budget's parts times 1.25; then, when a message or a timer leaves no room, Clear, Black and Logo become icons too (`short_4`) |
| Preview pane | Only the words grow, not the space; Previous and Next lose their arrows; the line under LIVE (*Output window is hidden…*, also the toolbar's status) stays out where it would push Next off the window |
| Song, custom slide and song options editors | The preview goes under the form when the pane is narrow |
| Stage menu | Scrolls, being taller than the window |
| Settings at 820×560 | The sidebar is 215 pt, not 225 (`sidebar_w`); the theme editor's header, style buttons and badges wrap |

Already cut off at *Normal*, and left so: with a 4:3 output the buttons under NEXT; *Save* of the custom slide editor in Filipino; the theme editor's *Revert* in Indonesian.

## Tests

Units in `settings/mod.rs`: the setting's round trip, the sizes at both. e2e `window_text_size` picks *Large* in Settings and reads `rem_sizes`, a song row's drawn height and the output's text size. To look at a layout in the smallest window, drive the app with `resize/980/600` ([qa.rs](../../src/qa.rs)), `text_size` and `ui_language` set in the scratch library.

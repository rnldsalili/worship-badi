# Worship Badi

Lyrics and Bible projection for macOS, built with Rust and [GPUI](https://gpui-kit.com).

## Run

```sh
cargo run --release
```

The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it on first build).
The library lives in `~/Library/Application Support/worship-badi/library.db`
(set `WORSHIP_BADI_DB=/path/to.db` to use another one).

## Use

- **Songs** (⌘1): ⌘N or *+* for a new song. `[Verse 1]`, `[Chorus]`, `[Bridge]`… start
  sections; a blank line starts a new slide. *Order* (`V1 C V2 C B C`) repeats sections;
  sections left out of it are skipped. Copyright and CCLI song number go in the footer of
  the first slide. *Theme* picks the song's look (*Default* follows the default song theme);
  the preview beside the editor shows each slide in it. ⌘S saves. Type in the search box,
  ↑/↓ and Enter to cue a song.
- **Bible** (⌘2): import a Zefania XML file from the translation menu, then type a
  reference (`John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-`) and press Enter, or click
  a book and chapter. A verse range shares slides where it fits. Anything that isn't a
  reference searches the text (exact phrase first).
- **Service** (⌘3): plan a service order ahead of time. The name field renames the open
  service; the menu beside it opens another, starts a new one or deletes this one (the open
  one is remembered). *Add to service* (the list-plus button in the slide header) adds the
  loaded song or passage after the selected item; *+* adds a custom slide (a title, text
  where a blank line starts a slide, and a theme; leave the text empty to show only the
  theme's image or video) or a countdown (a caption and a length in minutes; the clock starts
  when you show it and stops at 0:00). Click an item to load it with its first slide cued.
  `]` and `[` load the next and previous item, and Next on the last slide of an item loads
  the following one, so one more press shows it: nothing goes live on its own. On an item's
  last slide, the NEXT preview already shows the following item's first slide. The arrows
  under the list (⌥↑/⌥↓) reorder the selected item, the pencil edits a custom slide or
  countdown, and × takes it out of the service. Items are marked *Live* and *Loaded*; a
  deleted song or a removed translation shows as unavailable.
- **Slides**: the toggle in the slide header switches between a text list and thumbnails,
  each slide drawn as it will look on the output. Click a slide to show it.
- **Themes**: the theme menu in the slide header changes the look of what's loaded, live
  slide included. For a song, custom slide or countdown it sets its own theme (or *Default*); for a Bible passage
  it sets the theme every passage uses. *Edit themes…* opens the theme editor.
- **Output** (⌘⇧O): opens a borderless window covering the chosen display (pick it in the
  toolbar). On the operator's own screen it opens as a normal window. The right-hand pane
  shows what is live and what is next. *Clear* (Esc) hides the text and keeps the
  background; *Black* (.) fades everything to black, and stays black while you move between
  slides until you press it again.

  If the projector disconnects (a loose cable, a power cycle), the output window closes at once,
  so it never lands on your own screen, and *Black* turns on. The toolbar shows *Projector
  disconnected*, and your place in the song or passage is kept. When the same display comes
  back (or, if you never picked one, any display other than yours), the output reopens on it,
  still black. Press . or *Restore* when you want the audience to see it. Picking another
  display meanwhile opens the output there. A change of resolution, or waking the Mac, refits
  the output to its display.
- **Stage display** (⌘⇧M): a plain black screen for the band and singers. It shows the slide
  on screen now in large white type, with its song and section (e.g. *Verse 2*), the slide
  coming next (what the NEXT preview shows) dimmed below it, the next service item, the time of
  day and a running countdown's time left. When you clear the text or go black, the band still
  sees the words, marked *CLEARED* or *BLACK*. Nothing it does changes what the audience sees.

  Pick its display with the *Stage* menu in the toolbar, or *Off*. The display showing the
  audience output is listed but can't be picked. On another display the stage covers the whole
  screen; on your own screen it opens as a normal window, and closing that window turns it off.
  ⌘⇧M turns it off, or on, on a display that is neither yours nor the output's (else on yours).
  The choice is remembered: it comes back on its display at the next launch. If its display
  disconnects, the stage closes at once and reopens when the display comes back; it also steps
  aside, with a notice, if the audience output moves onto its display.
- **Settings** (⌘,, or the gear): lines per song slide, CCLI licence number, light or dark appearance, and the themes.
  Changes show on the output straight away.
- **Song usage**: each song shown on the output is noted once per day. *Export…* under
  Settings → Song usage saves them as a CSV file (date, title, author, CCLI song number,
  copyright) for your CCLI report.

### Keys while nothing is being typed

| Key | Action |
| --- | --- |
| → ↓ Space · PgDn | next slide; on the last slide of a service item, load the next item |
| ← ↑ · PgUp | previous slide |
| Home / End | first / last slide |
| Esc | clear the text, press again to bring it back |
| . | fade to black, background included; press again to bring it back |
| C B P T I E | next chorus, bridge, pre-chorus, tag, intro, ending |
| 1–9 | verse n |
| + | add the next verse to the passage on screen |
| ] / [ | load the next / previous service item, first slide cued |
| ⌥↑ / ⌥↓ | move the selected service item up / down |
| ⌘⇧M | turn the stage display on or off (works while typing too) |
| ⌘F | jump to the search box |
| ⌘1 ⌘2 ⌘3 | Songs, Bible, Service |

## Diagnostics

Worship Badi sends nothing anywhere. Crashes are written to `crash.log` and errors to
`errors.log`, next to `library.db`. Attach them to a bug report if you like. A log over 1 MB
is renamed to `.log.old` at the next launch.

## License

[MIT](LICENSE)

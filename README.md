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
- **Slides**: the toggle in the slide header switches between a text list and thumbnails,
  each slide drawn as it will look on the output. Click a slide to show it.
- **Themes**: the theme menu in the slide header changes the look of what's loaded, live
  slide included. For a song it sets the song's own theme (or *Default*); for a Bible passage
  it sets the theme every passage uses. *Edit themes…* opens the theme editor.
- **Output** (⌘⇧O): opens a borderless window covering the chosen display (pick it in the
  toolbar). On the operator's own screen it opens as a normal window. The right-hand pane
  shows what is live and what is next. *Clear* (Esc) hides the text and keeps the
  background; *Black* (.) fades everything to black, and stays black while you move between
  slides until you press it again.
- **Settings** (⌘,, or the gear): lines per song slide, CCLI licence number, light or dark appearance, the
  library's files and backups, and the themes. Changes show on the output straight away.
- **Library** (Settings → Library):
  - *Import…* adds songs from one or many files: plain text (the first line is the title;
    lines like `Verse 1`, `Chorus` or `Bridge:` start sections), CCLI SongSelect lyrics `.txt`
    (song number, writers and copyright come from the footer) and `.usr` files, OpenLyrics
    `.xml` (with its verse order), ChordPro (`.cho`, `.chordpro`, `.chopro`, `.pro`; chords are
    dropped) and OpenSong files. A song whose title and lyrics are already in the library is
    skipped, and files that can't be read are listed afterwards. *Import songs…* in an empty
    song list does the same.
  - *Export…* saves every song as an OpenLyrics file in a folder you pick, for other software
    or a readable copy. Importing those files brings back the title, writers, copyright, CCLI
    number, order and lyrics.
  - *Back up…* saves songs, Bibles, themes, settings and backgrounds in one `.zip` file.
  - *Restore…* checks a backup, then replaces the library with it and restarts. The library it
    replaces is kept in a `before-restore-…` folder next to `library.db`. Backups from a newer
    version of Worship Badi are refused.
- **Song usage**: each song shown on the output is noted once per day. *Export…* under
  Settings → Song usage saves them as a CSV file (date, title, author, CCLI song number,
  copyright) for your CCLI report.

### Keys while nothing is being typed

| Key | Action |
| --- | --- |
| → ↓ Space · PgDn | next slide |
| ← ↑ · PgUp | previous slide |
| Home / End | first / last slide |
| Esc | clear the text, press again to bring it back |
| . | fade to black, background included; press again to bring it back |
| C B P T I E | next chorus, bridge, pre-chorus, tag, intro, ending |
| 1–9 | verse n |
| + | add the next verse to the passage on screen |
| ⌘F | jump to the search box |

## Diagnostics

Worship Badi sends nothing anywhere. Crashes are written to `crash.log` and errors to
`errors.log`, next to `library.db`. Attach them to a bug report if you like. A log over 1 MB
is renamed to `.log.old` at the next launch.

## License

[MIT](LICENSE)

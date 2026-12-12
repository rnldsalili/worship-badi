# Worship Badi

Lyrics and Bible projection for macOS, built with Rust and [GPUI](https://gpui-kit.com).

## Install

Open `Worship Badi <version>.dmg` and drag *Worship Badi* to *Applications*. It needs
macOS 12 or later. If the build wasn't signed with a Developer ID, macOS warns the first
time: right-click the app → *Open*, or *System Settings → Privacy & Security → Open Anyway*.

There is no auto-update, so nothing can interrupt a live service. To update, quit the app and
replace it in *Applications* with the new one. The library and logs stay where they are.

## Run from source

```sh
cargo run --release
```

The Rust toolchain is pinned in `rust-toolchain.toml` (rustup installs it on first build).
The library lives in `~/Library/Application Support/worship-badi/library.db`
(set `WORSHIP_BADI_DB=/path/to.db` to use another one).

## Build a release

```sh
scripts/bundle.sh               # this Mac's architecture
scripts/bundle.sh --universal   # Apple silicon and Intel (adds the Rust targets if missing)
```

This writes `target/bundle/Worship Badi.app` and `target/bundle/Worship Badi <version>.dmg`,
using only the Xcode command-line tools and rustup. The version comes from `Cargo.toml`.
Optional environment variables:

- `SIGN_IDENTITY="Developer ID Application: … (TEAMID)"` signs with hardened runtime;
  without it the app is signed ad hoc and Gatekeeper warns on other Macs.
- `NOTARY_PROFILE=<profile>` notarizes and staples the dmg (create the profile once with
  `xcrun notarytool store-credentials`). Needs `SIGN_IDENTITY`.
- `BUNDLE_ID` (default `org.worshipbadi.WorshipBadi`) and `BUILD_NUMBER` (default: the version).

The icon is `assets/icon/icon.svg`; after changing it, render `icon.png` (1024×1024) and run
`scripts/make-icon.sh` to rebuild the checked-in `AppIcon.icns`.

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
- **Settings** (⌘,, or the gear): lines per song slide, CCLI licence number, light or dark appearance, and the themes.
  Changes show on the output straight away.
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

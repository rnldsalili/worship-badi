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
  the first slide. ⌘S saves. Type in the search box, ↑/↓ and Enter to cue a song.
- **Bible** (⌘2): import a Zefania XML file from the translation menu, then type a
  reference (`John 3:16`, `jn 3:16-18`, `ps 23`, `1 cor 13:4-`) and press Enter, or click
  a book and chapter. A verse range shares slides where it fits. Anything that isn't a
  reference searches the text (exact phrase first).
- **Output** (⌘⇧O): opens a borderless window covering the chosen display (pick it in the
  toolbar). On the operator's own screen it opens as a normal window. The right-hand pane
  shows what is live and what is next.
- **Settings** (⌘,): lines per song slide, CCLI licence number.

### Keys while nothing is being typed

| Key | Action |
| --- | --- |
| → ↓ Space · PgDn | next slide |
| ← ↑ · PgUp | previous slide |
| Home / End | first / last slide |
| Esc | clear the text, press again to bring it back |
| C B P T I E | next chorus, bridge, pre-chorus, tag, intro, ending |
| 1–9 | verse n |
| + | add the next verse to the passage on screen |
| ⌘F | jump to the search box |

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

- **Songs**: click *New*, type the lyrics. `[Verse 1]`, `[Chorus]`… start sections;
  a blank line starts a new slide.
- **Bible**: *Import Zefania XML…* once per translation, then type a reference
  (`John 3:16`, `jn 3:16`, `ps 23`, `1 cor 13:4`) and press Enter. The verse is cued;
  press → or Space to show it.
- **Output**: *Show Output* opens a borderless window covering the chosen display
  (click *Display N of M* to pick). On the operator's own screen it opens as a normal window.
- **Keys** (with the slide list focused): → ↓ Space PgDn next · ← ↑ PgUp previous ·
  Esc / B clear and restore.

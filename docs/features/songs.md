# Songs

Lyrics → slides, the song editor and search, the copyright footer, and the song usage report. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md).

## Source

| Concern | Source |
|---|---|
| Parsing, arrangement, line splitting, section kinds | [song.rs](../../src/song.rs) |
| Library panel, editor, footer, slide items | [operator/songs.rs](../../src/operator/songs.rs) |
| Storage, search, usage | `Song`, `search_songs`, `save_song`, `record_song_use`, `song_usage_csv` in [db.rs](../../src/db.rs) |
| Section jump keys | `Operator::on_key`, `find_section` in [operator/mod.rs](../../src/operator/mod.rs) |

## Lyrics format

- `[Name]` alone on a line starts a section; a blank line starts a new slide within it. Text before any marker has an empty label.
- `parse_slides(lyrics, arrangement, max_lines)` is the single entry point: parse, apply the arrangement, then split by lines.
- **Lines per slide** (`max_lines` setting, default 4, 0 = no limit, capped at 20 in Settings): a longer slide splits into near-equal parts, larger first (5 lines by 4 → 3 + 2).

## Arrangement (*Order*)

- Tokens like `V1 C V2 C B C` name sections; repeated tokens repeat the section; sections left out are skipped. Empty = as written.
- A token matches a section's exact label first (normalised: case, spaces, hyphens and dots ignored), else by kind and number via `section_kind` (`V2` = `Verse 2`, `C` = `Chorus`, `PC` = `Pre-Chorus`…).
- The editor shows `arrangement_problems`: unknown tokens, then labelled sections the order never uses.

## Section kinds and keys

- `section_kind` maps a label to `SectionKind` + optional number; aliases live in that function.
- Keys while not typing: `C B P T I E` jump to the next chorus, bridge, pre-chorus, tag, intro, ending; `1`–`9` to verse n. The search starts after the cue (else the live slide) and wraps. A section without a number counts as verse 1.
- Kinds also pick the section pill colour (`section_colors`).

## Editor and search

- ⌘N or *+* starts a new song; ⌘S saves; a title is required (`save_song` rejects an empty one). `id == 0` means unsaved.
- Search matches title, author or lyrics, case-insensitive, ranked: title starts with the query, title contains it, author, lyrics only; then by title. ↑/↓ and Enter cue a song.
- Right-click a song row for *Add to service*: added without loading it ([services](services.md#adding-items)).
- A song's theme is `theme_id` (None = the default song theme); see [themes](themes.md).

## Footer

`copyright_line` builds the footer on the **first slide only**: title · author · © copyright · CCLI Song # · CCLI Licence # (the `ccli_licence` setting). It is empty when the song has neither copyright nor CCLI number.

## Song usage

- `show()` records a use only when the song is saved (`id != 0`) **and** the output window is open: only what reaches the screen counts.
- One row per song per local day (`INSERT OR IGNORE`), so two services on one day count once. This is a marked `shortcut:` in `record_song_use`.
- Settings → Song usage → *Export…* writes `song_usage_csv` (RFC 4180 quoting, CRLF) for the CCLI report.

## Tests

`song.rs` tests cover markers, blank lines, arrangement order and precedence, line splitting and problems; `db.rs` tests cover search ranking and usage/CSV.

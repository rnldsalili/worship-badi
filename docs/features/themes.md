# Themes

How slides look: the theme model, presets, which theme applies, the theme menu and the theme editor. Drawing and video: [rendering.md](../agents/rendering.md). Storage: [data.md](../agents/data.md).

## Source

| Concern | Source |
|---|---|
| Model, defaults, `pick` | [theme.rs](../../src/theme.rs) |
| Storage, presets, delete rules, media import, media paths | `themes`, `save_theme`, `delete_theme`, `preset_themes`, `import_media`, `media_relative`, `media_absolute` in [db.rs](../../src/db.rs) |
| Theme menu in the slide header | `render_theme_menu`, `choose_theme` in [operator/mod.rs](../../src/operator/mod.rs) |
| Theme editor (Settings → Themes) | [settings/themes.rs](../../src/settings/themes.rs) |

## Model

- Fields are documented on `Theme`. Sizes are **percentages of the screen** (text and caption of height, margins of width/height, outline of text size), so every preview matches the output.
- `Theme::default()` is the pre-themes look: bold white system font on black. Serde fills any missing field from it.
- Background is a colour, an image or a video; image and video paths point into the library's `media/` folder. `dim` darkens an image or video background.
- Media paths are **stored relative to `media/`** (`save_theme`) and **resolved to absolute when loaded** (`Db::themes`): an absolute path that is gone relinks to the same file name in `media/` (older libraries, restores, moved libraries). A file found nowhere stays missing and renders black. `Prefs` and the renderer only ever see absolute paths; resolve in `db.rs`, never in `output.rs`.
- `secondary_size` (% of the slide text), `secondary_color` (None = the text colour) and `secondary_italic` style second-language lines ([bilingual](bilingual.md)); the editor sets them on the Text tab and its *Two languages* sample shows them.
- `transition_ms` is how long slides and backgrounds coming in with the theme take (default 400, 0 = hard cut); `transition_style` is how the text changes (default Fade); see [live controls](live-controls.md#transitions).
- The `logo_theme` setting names a theme whose background is the logo screen ([live controls](live-controls.md)).

## Text size

- `max_text_size` is a ceiling, not the size: `fit_text` in [output.rs](../../src/output.rs) shrinks text until it fits ([rendering](../agents/rendering.md)). Lyrics lines stay on one row while readable, so the longest line usually decides, and raising the ceiling past that changes nothing.
- `one_size` off (default, and for themes saved before it existed): each slide is sized on its own, so the size changes between a song's slides. On: every slide takes the smallest size any slide of the song needs (`Live.group`).
- Only songs have a `group`: passages, custom slides and countdowns are always sized slide by slide. The stage display's own themes (`stage_theme`) keep `one_size` on.

## Which theme applies

- `pick(themes, choices)`: the first choice that names an existing theme, else the first theme, else the default.
- Song: its own `theme_id`, then the `song_theme` setting. Bible passage: the `bible_theme` setting. Nothing loaded: the song theme's background.
- Theme menu: for a song, custom slide or countdown it saves its own theme (or *Default (X)* = follow `song_theme`, X its name); for a passage it sets `bible_theme`; for a song whose service item chose a theme, that item's ([services](services.md#song-items-own-choices)). The live slide restyles in place.
- A signed-in phone can choose the same among existing themes, behind the output lock: the loaded service item's, the theme for songs and for Bible passages ([remote tabs](remote-tabs.md#themes)); `library::use_theme` sets the last two for Settings, the menu and the phone.

## Presets and deletion

- A new library (seeded with `SCHEMA_V1` in `Db::init`) gets *Default*, *Lower third* and *Light*; *Default* becomes both `song_theme` and `bible_theme`.
- Deleting a theme sends its songs back to the default song theme and moves `song_theme`/`bible_theme` to the oldest remaining theme. The last theme can't be deleted. The background file stays in `media/`.

## Editor

- A card per theme plus an editor with a live preview (`render_slide` at the editor's size). Tabs: Text, Layout, Effects (shadow, outline, transition style menu with *Preview*, length), Caption (position and alignment menus), Background. Menus rather than segmented tabs where options are many or long, so the editor fits the window's minimum size in every language.
- The header shows *Used for songs* / *Used for Bible* as a quiet check label (its tooltip: edits show on the output straight away), and *Use for songs* / *Use for Bible* buttons only where they would change something. The selected card uses the list selection colours (`list_active`, `list_active_border`).
- **Every change saves immediately** (`save` → `Db::save_theme` → update `Prefs`), so a theme in use changes on the output as you edit, at once: an edit to the theme of the slide on screen (same theme id, same slide) never starts a transition (`fades`; `editing_the_theme_on_screen_repaints_at_once`). *Revert* restores the theme as it was when selected.
- Numeric values are clamped to each knob's range (`clamp`, NaN → minimum).
- Images: JPEG, PNG, HEIC, GIF. Videos: MP4, MOV, M4V. The file picker can't filter, so `Media::accepts` checks the extension; the chosen file is copied with `import_media` on the background executor (it takes the media folder, not the `Db`) while the File row shows *Copying…* and the background controls are locked. The copy then goes to the theme it was chosen for, on the main thread; a failure is a notification.
- Theme names are trimmed and must not be empty.

## Change safely

- New field: add it to `Theme` with a default in `Theme::default()`, draw it in `output.rs`, add a control in the editor (and to `clamp` via `Knob` if numeric), and extend `theme_json_round_trip`.
- Never store an absolute path outside `media/` in a theme; import the file first (`media_relative` keeps such a path absolute, so it is not portable).

## Tests

e2e `song_text_size` (the sizes an output drew, `text_size` in the QA state, with `one_size` off and on). `output.rs` (`one_size_is_the_smallest_a_song_needs`), `theme.rs` (defaults, caption, `one_size` and transition-style round-trips, `pick` fallback), `db.rs` (JSON round-trip, save/update/delete, presets on migration, song theme, media import, portable media paths), `settings/themes.rs` (clamping, position picker).

# Services

Service orders (set lists): the Service tab, running through items, custom slides, countdowns, headers, notes, service dates, run-down timing and the readiness check. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md), [rendering.md](../agents/rendering.md).

## Source

| Concern | Source |
|---|---|
| Service tab, run-through, item editor, countdown ticker, dates and their order | [operator/service.rs](../../src/operator/service.rs) |
| Run-down timing: start time, lengths, planned starts, pace | `choose_start`, `edit_length`, `planned_starts`, `service_pace`, `planned_left`, `pace` in [operator/service.rs](../../src/operator/service.rs) |
| *Check service…* (problem finder and its dialog) | `problems`, `check_service` in [operator/readiness.rs](../../src/operator/readiness.rs) |
| `Item`, `ServiceItem`, storage and queries | `Item`, `services`, `create_service`, `set_service_date`, `set_service_start`, `duplicate_service`, `service_items`, `save_service_items` and neighbours in [db.rs](../../src/db.rs) |
| Adding from Songs and Bible (right-click) | `render_songs` in [operator/songs.rs](../../src/operator/songs.rs), `add_menu` in [operator/scripture.rs](../../src/operator/scripture.rs) |
| Next at an item's end, `]`/`[`, Enter, Backspace actions and bindings | `step`, `bind_keys` in [operator/mod.rs](../../src/operator/mod.rs) |
| Countdown on the output | `Live.countdown`, `fades` in [output.rs](../../src/output.rs) |
| A song item's own arrangement, theme and lines (menu, badges, options panel) | [operator/arrangements.rs](../../src/operator/arrangements.rs); `Item::present` in [db.rs](../../src/db.rs) |
| Restart button, countdown text in slides and previews | `render_center` header, `slide_live` in [operator/mod.rs](../../src/operator/mod.rs) |
| Media items (images, videos, audio, PDFs, slide shows) | [media](media.md#media-items) |

## Data

- Tables `services` and `service_items`; `services.date` is nullable (`yyyy-mm-dd`, NULL = undated). An item is JSON in `data`, tagged by `kind` (`Item` with `#[serde(tag = "kind")]`); deleting a service cascades to its items.
- The row JSON is a `ServiceItem`: the item's fields flattened, plus an optional `note` (`#[serde(default)]`, omitted when empty) and `planned_minutes` (omitted when None), so neither needed a migration. Build new items with `ServiceItem::new`.
- Trap: `ServiceItem` fields share the JSON object with the item's. Never name one like an item field: `minutes` would swallow a countdown's.
- `services.start` is nullable (minutes after local midnight, NULL = none). `services()` returns `ServiceRow` (id, name, date, start); *Duplicate service* copies the start.
- Saving rewrites the service's whole item list in one transaction, keeping item ids: add, reorder, edit, remove and undo all go through that one path (`save_service` in the UI). A phone's move, remove, Undo and Add use the same calls ([remote](remote.md#commands)).
- Trap: `INTEGER PRIMARY KEY` without `AUTOINCREMENT`, so a new row takes the highest id + 1 and a deleted highest id comes back. `save_service_items` writes kept ids before new rows, else a new item inserted before kept ones hits a UNIQUE error. Never hold an id of a removed item: the UI uses `REMOVED` (0) instead, and Undo restores with a new id.
- Songs and passages are **references**, not copies: edits to the song show up. A song item keeps its title at add time so a deleted song still lists by name, as unavailable; a passage keeps its reference label.
- An item kind this version doesn't know (or a broken row) loads as `Item::Unknown(raw)`, shown as unavailable and skipped. `save_service_items` writes `raw` back unchanged (its note included, so that note isn't shown or editable), so reordering or editing a service after a downgrade keeps the item. Trap: never serialize `Unknown` with serde (it is `#[serde(skip)]` and fails); fields a newer version adds to a *known* kind are still dropped on save.
- The open service is remembered in the `service` setting.
- An imported package writes its items as raw rows in the import's transaction (`insert_service_rows`, [packages](packages.md#import)), so fields a newer version added survive until the service is next saved.
- *Duplicate service* copies the items in one transaction (`duplicate_service`: new ids, same order and data), so a copy never shares ids with its original.

## Headers

- `Item::Header { title }` divides the list ("Worship", "Word"). It is never loaded or edited as slides: `Item::is_presentable` is false for it, and every stepping, numbering or "what comes next" path must check it.
- `item_at`/`step_index` pass over headers (`]`/`[`, Next at an item's end, `up_next`, the stage's next item, the *UP NEXT* tag); `item_numbers` numbers presentable items only (row numbers, "3 of 9" labels, "Item 3 of 9", the item count).
- The resume point is never a header: `load_entry` ignores one (Enter; a header's row menu has no *Load* or *Length…*) and `resume_after_removal` picks the presentable item before the removed one.
- Double-click, the row menu's *Rename header* and the pencil rename it (`rename_header`, a dialog); dragging, moving and Remove/Undo work as for any row.

## Selection and resume point

Two separate states (`service_sel`, `service_resume` in [operator/mod.rs](../../src/operator/mod.rs)); never merge them again:

- **Selection**: a single click, a right click, a drag or a reorder selects. Move, Remove, Edit and where new items go (after it) act on the selection. Selecting never loads, so a click mid-service can't change what the next press shows.
- **Resume point**: the service item loaded last. `]`/`[` and Next at an item's end move from it (`item_at`). It stays put while the operator selects other rows or loads from Songs or Bible.
- Loading (double click, Enter, the row menu's *Load*, `]`/`[`, saving in the item editor while nothing is on screen) selects the item and makes it the resume point; so does the slide header's *Add to service*. Adding from a library list's right-click menu only selects.

## Running a service

- Loading an item loads it with its first slide **cued, never shown**: the output changes only on the operator's next Next or click.
- Next (→, Space, PageDown) on the last slide of an item loaded from the service loads the following item cued instead (`at_item_end`), so one more press shows it. Clickers keep working and nothing goes live by itself. Items loaded from Songs or Bible directly don't advance.
- A passage item ends at the last verse of its range, not its chapter; `+` still extends it. An unavailable item has nothing to show, so one Next skips past it.
- A passage item loads in its own translation (`Chapter.book_name`); the Bible tab keeps its own translation.
- The NEXT preview and the stage display show the following item's first slide at an item's end (`up_next`, [stage](stage.md#contracts)). `next_first_slide` caches it by item id and item (countdowns skip the cache: their time left changes); `refresh_service` and `restyle` clear the cache, so a new path that changes songs, translations or prefs must go through one of them.
## Adding items

- Every add goes after the selected item, else at the end (`add_item`), and makes a service first if there is none. Songs and passages go through `add_to_service`, whose notification says where (`added_message`: after "X", at the end, at the top), because the selection is invisible from Songs and Bible.
- Right-click *Add to service* on a song row, a verse search result (that verse) or a chapter cell (the whole chapter) adds it in the Bible tab's translation without loading anything.
- *Add to service* (labelled button in the slide header) adds the loaded song or passage and makes it the loaded item and resume point. It is hidden for an item loaded from the service, and shown again once that item was removed (`REMOVED`) so it can go back.
- *+* offers *Song…* and *Bible passage…* (switch tab and focus its search via `set_tab`), then *Custom slide…* and *Countdown…* (the item editor), then *Header…* (named in a dialog, added on OK). "…" = needs more input first.

## Naming and the services menu

- The name is a title (truncating), not a field: double-click it or choose *Rename…* to swap in the `service_name` input, focused and selected (`renaming`). Enter or leaving the field commits, Esc (caught on a wrapper, since the input passes it on) restores; an empty name is never saved. Switching service drops rename mode, so the old service's text can't rename the new one.
- New services are named after today's date in the interface language, full date style without time (`today_label`; dates: [i18n](../agents/i18n.md)), with " (2)", " (3)"… when taken (`unique_name`); a duplicate is "<name> copy" in the language showing, made unique the same way. Both are dated today and open in rename mode.
- The services menu is `scrollable` (opening on the checked service); separators set *Import service…* and *Export service…* ([packages](packages.md)) and then *Delete …* apart from New, Duplicate, Rename, *Set date…*, *Check service…* and *Print…* ([print](print.md)). The empty state (no services) offers *Import service…* beside *New service*. The line under the name reads "Sun, Dec 13 · Starts 9:00 AM", each part when set. Menu rows show the date (`date_label`; the year only when not this year's).

## Service dates

- Today is `today_iso`: Foundation's local time zone offset, then Gregorian arithmetic (`iso_date`, `iso_days`), so a non-Gregorian locale calendar can't change the stored year. Never std or SQLite `localtime`.
- `order_services` sorts `Operator.services` on every reload: coming up (dated today or later, nearest first), then past (latest first), then undated; same-day services stay newest first. `reload_services` without a valid id opens the first listed.
- At launch `open_first_service` opens the remembered service, unless it is dated before today and one is dated today or later: then the nearest of those (`upcoming_instead`) opens, with a deferred notification (the window's notification layer isn't up while the operator is built).
- *Set date…* shows the kit `Calendar` in a dialog: picking a day saves it, *No date* clears it. The kit's date type is jiff's, not re-exported, so it is made by parsing the `yyyy-mm-dd` string.

## Service list

- Rows are numbered; rows before the resume point are done (muted title, never a dimmed row), except one still on screen. The slide header subtitle adds "Item 3 of 9" for an item loaded from the service.
- Tags: *LIVE* only while its slide is really on screen (the same `on_air` rule as the LIVE preview's red border: output open, text not cleared, not black); *LOADED*; *UP NEXT* on what `]` loads, shown while the loaded item isn't the resume point. One per row (LIVE over LOADED over UP NEXT), ending the title line so it never squeezes the detail or changes the row's height.
- Row menu (right click): Load, Edit, Note…, Length…, Move to top/up/down/bottom, Remove; keys shown via the item's `action`. Rows drag to a new place (a line shows where they land); dragging never loads. All reorders go through `move_item_to`.
- Edit (pencil, menu): the song editor for a song, the item editor for a custom slide or countdown; disabled for passages and unavailable items.
- A song item's row menu adds *Arrangement*, *Theme* and *Lines per slide* submenus (and *Translation* when the song has one) and *Options for this service…*; its row shows a badge per choice ([below](#song-items-own-choices)).
- Remove (×, Backspace, Delete, menu) asks nothing and offers **Undo** in a notification: the item goes back at its old index (the end if the list got shorter), with a new id, into the service it came from even if another is open; a deleted service gets a warning instead.
- Removing the loaded item keeps its slides: `loaded_item` becomes `REMOVED`, the resume point moves to the item before, so Next at its end and `]` load the one that followed and `[` the one before; a custom slide keeps its header Edit, and saving it adds it back as the loaded item and resume point.
- Rows are `Role::ListItem` in a `Role::List`; the label carries number and state ("3 of 9, Amazing Grace, John Newton, live", a header "Header, Worship") and the note. The tooltip adds only a cut-off title and detail (`cut_off`), and the note.
- **Notes:** the row menu's *Note…* (a dialog; empty removes it) and a *Note* field in the item editor set `ServiceItem.note`. A row's note icon has it as tooltip; `note_line` shows the loaded item's under the slide header, and the following one's beside NEXT once Next loads that item. Never on the output, stage or phones.

## Song items' own choices

- `Item::Song` may carry `arrangement` (a name of one of the song's named arrangements), `theme_id` and `max_lines`, each None = the song's own, and `hide_translation` (false = the song's translation shows; [bilingual](bilingual.md#songs)); serde defaults and `skip_serializing_if`, so older rows load without them and an item without choices writes the same JSON as before. `Item::song` builds one without. A passage's `second_bible_id` works the same way ([bilingual](bilingual.md#passages)).
- `Item::present(song)` is the one place that applies them: the named order (a name the song no longer has plays the default order), then the theme and lines over the song's. Everything that builds a song item's slides goes through it: `load_item`, `first_slide` (NEXT, stage up-next, palette and URL loads go through these), `problems`, print ([print](print.md)). The song row is never changed.
- The loaded one: `Operator.song_item` holds the item beside the pristine `song`; `build_song` presents through it. Only `load_item` passes one to `load` (a song from Songs plays its own); saving the song in its editor keeps it. Trap: never put a presented song in `song`; Enter in the song search, the header Edit and `choose_theme` save or reuse `song`.
- Changing a choice (submenus, the options panel: the item editor with `ItemEditor.song`) rebuilds the loaded item in place; the output follows at the next slide. The theme menu on a song whose item chose a theme changes the item's (no *Default* entry; clearing it is the item's *The song's theme*), else the song's as before.
- Badges (`song_item_badges`): the arrangement name (warning colour and tooltip when the song lost it), the theme name (skipped if deleted: `pick` then falls back to the default song theme, not the song's own), the lines. *Check service…* reports a lost arrangement and checks the item's own order and theme. Removed and restored (Undo, *Add to service* after REMOVED) items keep their choices.

## Custom slides and countdowns

- Custom slide: a name (the `title` field; only the Service list shows it, never the output), text (blank line = new slide; empty text = one background-only slide, e.g. an image announcement), a theme (None = default song theme, shown as *Default (X)*) and *Several slides*: by hand, or every 5–30 s in a loop (`advance`, left out of the JSON when None; an older version drops it when it saves the service). The loop is the media [slide show](media.md#showing): it starts when a slide is shown, or on saving the choice for the slides on screen (not while cleared, locked or under the logo).
- Countdown: label (shown as the caption), `minutes` (1–999) or `until` (minutes after local midnight; None = duration mode) and a theme. `until` has `#[serde(default)]`, so rows saved before it existed parse as duration countdowns.
- Duration suits a service that may start late; *until* suits "the service starts at 10:00". Local time comes from `platform` (as the stage clock), never std. An `until` that has passed shows 0:00: it never rolls over to tomorrow. Before it starts, slides and previews show the time left from now (`ends_at`).
- End times: `countdown_end` is the loaded countdown's, and `countdowns` remembers each one by service item id for the session (never under `REMOVED`), so loading it again resumes it (0:00 once ended). It starts when first shown and keeps its time across Esc. *Restart* (slide header, duration countdowns only) and saving a new length or target clear it; Restart restarts the output at once when it shows that countdown.
- The ticker (`tick_countdown`) rewrites `Live.text` once a second while `Live.countdown` matches; `fades` skips the crossfade for those ticks. `show` replaces the ticker task, so only one runs.
- Their editor takes over the centre pane like the song editor (Save/Cancel, ⌘S, discard prompt, live preview). Hints wrap under their field; a pane too narrow for the preview beside the form stacks it below (`ItemEditor.narrow`). Minutes use the kit `NumberInput` with an inline error; Save and ⌘S do nothing while it is invalid. The time uses the kit `TimeField` (12- or 24-hour from the locale), wrapped in an `Input` key context so the slide keys stay off while typing.
- Saving never hijacks the next press (`save_item`): the loaded item is rebuilt in place, live slide and cue kept (a custom slide's new words show at once, [songs](songs.md#editor-and-search) too); another or a new item is only selected while one is on screen, else it is loaded cued.

## Run-down timing

- **Planning.** *Set start time…* (services menu, or a click on the timing line) sets `services.start` in a kit `TimeField`; *No start time* clears it. *Length…* in a row's menu sets `planned_minutes` (1–999, empty removes; not for headers or unknown items).
- **Headers carry no length**: a section takes as long as its items (`planned_lengths` ignores a header's even if a package brings one). An item without a length takes none, so the times after it assume it is instant; *Check service…* warns about it once any item has a length.
- `planned_starts` adds the lengths before each row to the start. Rows show "10:05 · 5 min" (a header: its section's start) only once some item has a length. The line under the title shows `run_label` ("10:00–11:15 · 75 min").
- **Live.** Loading a service item records `loaded_at` (id, `Instant`, local seconds of the day; reloading it keeps it). `service_pace` compares that with the item's planned start: "On time", "3 min behind" (warning colour), "2 min ahead", to the nearest minute.
- **When the service has started**: an item was loaded from the service at or after its start time, on its date (today, or undated). An item loaded earlier (a pre-service loop) shows no pace. Times of day only: a service past midnight reads wrong (`shortcut:` on `pace`).
- The stage shows the loaded item's planned time left (`planned_left`: length minus time since loaded) and the next item's length ([stage](stage.md#layouts-timers-and-message)); the run sheet prints the times ([print](print.md)); packages carry the start ([packages](packages.md)).

## Check service

- `problems` is pure over the entries and a `Lookup` (song by id, `Prefs` themes, a file-exists check, the installed Bibles, media-bin files by id, and the minutes since midnight only when the service is dated today). It presents each song item in its choices, then reports deleted songs, a named arrangement the song no longer has, removed translations (the entry's `available`) and second translations, `arrangement_problems` of the order it plays, a theme image or video missing on disk (theme picked as loading would), empty custom slides whose theme has no image or video, media files deleted from the bin or missing from `media/`, a song's backing track missing there, `until` countdowns already past on the service day and unknown items; missing CCLI number or copyright, and items without a length in a service where some have one, are warnings.
- `check_service` lists each item once ("3. Amazing Grace", its problems joined by " · ") with a button that selects it and opens its editor when `edit_label` has one (else *Select*); nothing found shows an all-good line. A snapshot at opening.

## Tests

`db.rs` tests cover service CRUD with every item kind, start times and planned lengths (no clash with a countdown's `minutes`), song items' choices and `Item::present`, duplicating, reordering, inserting before kept ids, unknown items, notes, headers and dates; `operator/service.rs` tests cover its pure helpers (clock and minutes, stepping, numbering, removal and Undo, names, dates and their order, planned starts, pace and labels); `operator/readiness.rs` tests cover the problem finder, song items and missing lengths included; `operator/arrangements.rs` tests the choice lists; `output.rs` tests cover countdown ticks not fading. Drawing, menus, dialogs, drag and drop and the editor are untested. Start time and *Length…* dialogs and pace: not checked in the app.

# Services

Service orders (set lists): the Service tab, running through items, custom slides and countdowns. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md), [rendering.md](../agents/rendering.md).

## Source

| Concern | Source |
|---|---|
| Service tab, run-through, item editor, countdown ticker | [operator/service.rs](../../src/operator/service.rs) |
| `Item`, `ServiceItem`, storage and queries | `Item`, `services`, `create_service`, `service_items`, `save_service_items` and neighbours in [db.rs](../../src/db.rs) |
| Next at an item's end, `]`/`[`, Enter, Backspace actions and bindings | `step`, `bind_keys` in [operator/mod.rs](../../src/operator/mod.rs) |
| Countdown on the output | `Live.countdown`, `fades` in [output.rs](../../src/output.rs) |

## Data

- Tables `services` and `service_items` (migration v5). An item is JSON in `data`, tagged by `kind` (`Item` with `#[serde(tag = "kind")]`); deleting a service cascades to its items.
- Saving rewrites the service's whole item list in one transaction, keeping item ids: add, reorder, edit, remove and undo all go through that one path (`save_service` in the UI).
- Trap: `INTEGER PRIMARY KEY` without `AUTOINCREMENT`, so a new row takes the highest id + 1 and a deleted highest id comes back. `save_service_items` writes kept ids before new rows, else a new item inserted before kept ones hits a UNIQUE error. Never hold an id of a removed item: the UI uses `REMOVED` (0) instead, and Undo restores with a new id.
- Songs and passages are **references**, not copies: edits to the song show up. A song item keeps its title at add time so a deleted song still lists by name, as unavailable; a passage keeps its reference label.
- Trap: an item kind this version doesn't know parses as `Item::Unknown`, and saving that service rewrites it as unknown, losing its data (only on a downgrade; marked `shortcut:` in source).
- The open service is remembered in the `service` setting.

## Selection and resume point

Two separate states (`service_sel`, `service_resume` in [operator/mod.rs](../../src/operator/mod.rs)); never merge them again:

- **Selection**: a single click, a right click, a drag or a reorder selects. Move, Remove, Edit and where new items go (after it) act on the selection. Selecting never loads, so a click mid-service can't change what the next press shows.
- **Resume point**: the service item loaded last. `]`/`[` and Next at an item's end move from it (`item_at`). It stays put while the operator selects other rows or loads from Songs or Bible.
- Loading (double click, Enter, the row menu's *Load*, `]`/`[`, saving in the item editor) selects the item and makes it the resume point; so does *Add to service*.

## Running a service

- Loading an item loads it with its first slide **cued, never shown**: the output changes only on the operator's next Next or click.
- Next (→, Space, PageDown) on the last slide of an item loaded from the service loads the following item cued instead (`at_item_end`), so one more press shows it. Clickers keep working and nothing goes live by itself. Items loaded from Songs or Bible directly don't advance.
- A passage item ends at the last verse of its range, not its chapter; `+` still extends it. An unavailable item has nothing to show, so one Next skips past it.
- A passage item loads in its own translation (`Chapter.book_name`); the Bible tab keeps its own translation.
- The NEXT preview and the stage display show the following item's first slide at an item's end (`up_next`, [stage](stage.md#contracts)). `next_first_slide` caches it by item id and item; `refresh_service` and `restyle` clear the cache, so a new path that changes songs, translations or prefs must go through one of them.
- *Add to service* (slide header) inserts the loaded song or passage after the selected item; it is hidden when the loaded item came from the service.

## Service list

- Rows are numbered; rows before the resume point are dimmed (done), except one still on screen. The slide header subtitle adds "Item 3 of 9" for an item loaded from the service.
- Tags: *LIVE* only while its slide is really on screen (the same `on_air` rule as the LIVE preview's red border: output open, text not cleared, not black); *LOADED*; *UP NEXT* on what `]` loads, shown while the loaded item isn't the resume point.
- Row menu (right click): Load, Edit, Move to top/up/down/bottom, Remove. Rows drag to a new place (a line shows where they land); dragging never loads. All reorders go through `move_item_to`.
- Edit (pencil, menu): the song editor for a song, the item editor for a custom slide or countdown; disabled for passages and unavailable items.
- Remove (×, Backspace, Delete, menu) asks nothing and offers **Undo** in a notification: the item goes back at its old index (the end if the list got shorter), with a new id, into the service it came from even if another is open; a deleted service gets a warning instead.
- Removing the loaded item keeps its slides: `loaded_item` becomes `REMOVED`, the resume point moves to the item before, so Next at its end and `]` load the one that followed and `[` the one before; a custom slide keeps its header Edit, and saving it adds it back.
- Rows are `Role::ListItem` in a `Role::List`; the label carries position and state ("3 of 9, Amazing Grace, John Newton, live"), the tooltip the full title and detail.

## Custom slides and countdowns

- Custom slide: title, text (blank line = new slide; empty text = one background-only slide, e.g. an image announcement) and a theme (None = default song theme).
- Countdown: label (shown as the caption), **duration in minutes** (std has no local time zone, and a duration survives a late start) and a theme. It starts when first shown, keeps its time across Esc, and restarts only when the item is loaded again.
- The ticker (`tick_countdown`) rewrites `Live.text` once a second while `Live.countdown` matches; `fades` skips the crossfade for those ticks.
- Their editor takes over the centre pane like the song editor (Save/Cancel, ⌘S, discard prompt, live preview).

## Tests

`db.rs` tests cover service CRUD with every item kind, reordering, inserting before kept ids, unknown items and the v4→v5 migration; `operator/service.rs` tests cover clock rounding, custom-text splitting, stepping from the resume point, removing it, and the Undo index; `output.rs` tests cover countdown ticks not fading. Drawing, drag and drop, the row menu and Undo are not covered by tests.

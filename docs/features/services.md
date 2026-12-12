# Services

Service orders (set lists): the Service tab, running through items, custom slides and countdowns. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md), [rendering.md](../agents/rendering.md).

## Source

| Concern | Source |
|---|---|
| Service tab, run-through, item editor, countdown ticker | [operator/service.rs](../../src/operator/service.rs) |
| `Item`, `ServiceItem`, storage and queries | `Item`, `services`, `create_service`, `service_items`, `save_service_items` and neighbours in [db.rs](../../src/db.rs) |
| Next at an item's end, `]`/`[` actions and bindings | `step`, `bind_keys` in [operator/mod.rs](../../src/operator/mod.rs) |
| Countdown on the output | `Live.countdown`, `fades` in [output.rs](../../src/output.rs) |

## Data

- Tables `services` and `service_items` (migration v5). An item is JSON in `data`, tagged by `kind` (`Item` with `#[serde(tag = "kind")]`); deleting a service cascades to its items.
- Saving rewrites the service's whole item list in one transaction, keeping item ids: add, reorder, edit and remove all go through that one path.
- Songs and passages are **references**, not copies: edits to the song show up. A song item keeps its title at add time so a deleted song still lists by name, as unavailable; a passage keeps its reference label.
- Trap: an item kind this version doesn't know parses as `Item::Unknown`, and saving that service rewrites it as unknown, losing its data (only on a downgrade; marked `shortcut:` in source).
- The open service is remembered in the `service` setting.

## Running a service

- Loading an item (click, `]`/`[`) loads it with its first slide **cued, never shown**: the output changes only on the operator's next Next or click.
- Next (→, Space, PageDown) on the last slide of an item loaded from the service loads the following item cued instead (`at_item_end`), so one more press shows it. Clickers keep working and nothing goes live by itself. Items loaded from Songs or Bible directly don't advance.
- A passage item ends at the last verse of its range, not its chapter; `+` still extends it. An unavailable item has nothing to show, so one Next skips past it.
- The NEXT preview and the stage display show the following item's first slide at an item's end (`up_next`, [stage](stage.md#contracts)).
- `]`/`[` move from the selected item, which stays selected while the operator loads something else directly, so the service resumes where it left off.
- *Add to service* (slide header) inserts the loaded song or passage after the selected item; it is hidden when the loaded item came from the service.

## Custom slides and countdowns

- Custom slide: title, text (blank line = new slide; empty text = one background-only slide, e.g. an image announcement) and a theme (None = default song theme).
- Countdown: label (shown as the caption), **duration in minutes** (std has no local time zone, and a duration survives a late start) and a theme. It starts when first shown, keeps its time across Esc, and restarts only when the item is loaded again.
- The ticker (`tick_countdown`) rewrites `Live.text` once a second while `Live.countdown` matches; `fades` skips the crossfade for those ticks.
- Their editor takes over the centre pane like the song editor (Save/Cancel, ⌘S, discard prompt, live preview).

## Tests

`db.rs` tests cover service CRUD with every item kind, reordering, unknown items and the v4→v5 migration; `operator/service.rs` tests cover clock rounding and custom-text splitting; `output.rs` tests cover countdown ticks not fading. The Service tab, editor and run-through were not exercised by hand.

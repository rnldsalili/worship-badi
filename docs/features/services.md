# Services

Service orders (set lists): the Service tab, running through items, custom slides and countdowns. Cross-cutting rules: [data.md](../agents/data.md), [ui.md](../agents/ui.md), [rendering.md](../agents/rendering.md).

## Source

| Concern | Source |
|---|---|
| Service tab, run-through, item editor, countdown ticker | [operator/service.rs](../../src/operator/service.rs) |
| `Item`, `ServiceItem`, storage and queries | `Item`, `services`, `create_service`, `service_items`, `save_service_items` and neighbours in [db.rs](../../src/db.rs) |
| Next at an item's end, `]`/`[` actions and bindings | `step`, `bind_keys` in [operator/mod.rs](../../src/operator/mod.rs) |
| Countdown on the output | `Live.countdown`, `fades` in [output.rs](../../src/output.rs) |
| Restart button, countdown text in slides and previews | `render_center` header, `slide_live` in [operator/mod.rs](../../src/operator/mod.rs) |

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

- Custom slide: a name (the `title` field; only the Service list shows it, never the output), text (blank line = new slide; empty text = one background-only slide, e.g. an image announcement) and a theme (None = default song theme, shown as *Default (X)*).
- Countdown: label (shown as the caption), `minutes` (1–999) or `until` (minutes after local midnight; None = duration mode) and a theme. `until` was added after v5 with `#[serde(default)]`, so older rows parse as duration countdowns.
- Duration suits a service that may start late; *until* suits "the service starts at 10:00". Local time comes from Foundation (`NSTimeZone`, `NSDateFormatter`, as the stage clock), never std. An `until` that has passed shows 0:00: it never rolls over to tomorrow. Before it starts, slides and previews show the time left from now (`ends_at`).
- End times: `countdown_end` is the loaded countdown's, and `countdowns` remembers each one by service item id for the session, so loading it again resumes it (0:00 once ended). It starts when first shown and keeps its time across Esc. *Restart* (slide header, duration countdowns only) and saving a new length or target clear it; Restart restarts the output at once when it shows that countdown.
- The ticker (`tick_countdown`) rewrites `Live.text` once a second while `Live.countdown` matches; `fades` skips the crossfade for those ticks. `show` replaces the ticker task, so only one runs.
- Their editor takes over the centre pane like the song editor (Save/Cancel, ⌘S, discard prompt, live preview). Minutes use the kit `NumberInput` with an inline error; Save and ⌘S do nothing while it is invalid. The time uses the kit `TimeField` (12- or 24-hour from the locale), wrapped in an `Input` key context so the slide keys stay off while typing.
- Saving never hijacks the next press (`save_item`): the loaded item is rebuilt in place like a theme change (live slide and cue kept, output untouched until the next slide); another or a new item is only selected while the loaded item has a slide on screen, else it is loaded cued.

## Tests

`db.rs` tests cover service CRUD with every item kind, a countdown saved without `until`, reordering, unknown items and the v4→v5 migration; `operator/service.rs` tests cover clock rounding, minutes parsing, time-left until a time of day and custom-text splitting; `output.rs` tests cover countdown ticks not fading. The Service tab, editor and run-through were not exercised by hand.

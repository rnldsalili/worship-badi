# Service drafts

Getting a service together from what a church already has: a pasted order of service, or the notes of a sermon in Word or PowerPoint. The service itself, its items and running it: [services.md](services.md). **Nothing here loads, cues or shows anything.**

## Source

| Concern | Source |
|---|---|
| *New service from a list…*: line reader, title matching, dialog | [operator/order.rs](../../src/operator/order.rs) (`read_list`, `guess`, `NewServiceFromList`) |
| Dropped Word and PowerPoint files, *Split into slides*, the passages notice | [operator/sermon.rs](../../src/operator/sermon.rs) (`ask_office`, `open_notes`, `split_slides`, `offer_passages`) |
| Their words | `notes` in [songimport/mod.rs](../../src/songimport/mod.rs), `text` in `office.rs` |
| References in written text | `written`, `BookNames::written` in [listener.rs](../../src/listener.rs) |

## Service from a list

- *New service from a list…* (services menu, the empty Service tab, ⌘K) takes a pasted order of service, an item a line, and makes a service named and dated as *New service* does. *Create* or ⌘Enter; Enter is a new line.
- A line loses its bullet, number ("1.", "2)"), time ("10:05 am") and length ("(5 min)") first (`clean`). Then, in order: the exact title of a song; references the Bible tab's translation has; a close title; else a **header** with the note "Not found in the library". A line that says it is a song (`SONG_WORDS`, in every language of the app) tries the close title before the reference.
- **Titles only, never lyrics**: the song search would find "Prayer" in half the library. Close means, in this order (`guess`): an alternate title, or the title but for brackets, article or what follows a dash or comma; a title the line starts with; every word in the title; the same misspelled (`find::Typed`). A **single word must be the whole title**: every order of service has its "Welcome".
- Anything but the exact title or reference is a guess: the item's note shows the line ("From the list: …"). A notice counts what was added and names the lines not found (5 at most).
- The look-up runs in the background on a connection of its own. Measured 2026-12-16, release build, 3,000 songs: 30 lines that match nothing take 46 ms.

## Sermon notes to slides

- **One** dropped `.docx` or `.pptx` asks what it is (`import_sorted` → `ask_office`): *Sermon* (the default) opens its words in the custom slide editor, *Song* imports it as *Import songs* does. Several files, a folder and Settings import songs without asking. `.ppt`, `.key` and `.odp` (`Dropped::Slides`) get a notice that says to drop a PDF.
- **Enter in a kit dialog runs `on_ok` whichever button has the focus.** A second choice like *Song* needs its own `Confirm` handler around the button.
- Nothing is saved until *Save*: the editor opens as new and changed, so leaving it asks. Text over `MAX_NOTES` is refused.
- `split_slides` leaves a slide of up to `MAX_SLIDE_CHARS` alone, and makes a longer one a slide for each line, cut after a sentence when the line is too long. A PowerPoint file keeps its own slides. *Split into slides* does it to any text, and ⌘Z undoes it.
- Saving notes (`ItemEditor.notes`: from a file, or split) looks up the passages they name in the background (`order::passages`: those the Bible tab's translation has, each once). A notice names 5 at most and offers *Add to service*, which puts them after the notes (`Operator.passages`, `add_items`).

## Written references

`listener::written` reads a line or whole notes with the Sermon Listener's detector, so a book counts only with a chapter after it. On top of what is spoken it knows:

- The short names of `BOOK_ABBREVIATIONS`, with or without a full stop ("Rom. 8:28"), and "II Cor 5:17", "John 3.16".
- The parts after the first ("John 3:16, 18; 4:2"), as far as `parse_reference` reads them ([bible](bible.md)).
- **"Song" alone is no book**: "Song 1" is a line of a service order. Never use `parse_reference` on a whole line: it takes any start of a name.

## Tests

Unit: `operator/order.rs` (a table of lines, passages), `operator/sermon.rs`, `operator/commands.rs`, `songimport/{mod,office}.rs`, `listener.rs` (`written_references`). e2e: `service_from_list`, `sermon_notes` (`add_passages` presses the notice's button).

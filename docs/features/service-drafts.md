# Service drafts

Getting a service together from what a church already has: a pasted order of service, the notes of a sermon in Word or PowerPoint, or last week's service. The service itself, its items and running it: [services.md](services.md). **Nothing here loads, cues or shows anything.**

## Source

| Concern | Source |
|---|---|
| *New service from a list…*: line reader, title matching, dialog | [operator/order.rs](../../src/operator/order.rs) (`read_list`, `guess`, `NewServiceFromList`) |
| Dropped Word and PowerPoint files, *Split into slides*, the passages notice | [operator/sermon.rs](../../src/operator/sermon.rs) (`ask_office`, `open_notes`, `split_slides`, `offer_passages`) |
| Their words | `notes` in [songimport/mod.rs](../../src/songimport/mod.rs), `text` in `office.rs` |
| *Duplicate service*, *Replace with…* | `duplicate_service`, `next_date`, `copy_name`, `replace_item` in [operator/service.rs](../../src/operator/service.rs); the pick: `Palette.replacing` in [palette.rs](../../src/operator/palette.rs) |
| References in written text | `written`, `BookNames::written` in [listener.rs](../../src/listener.rs) |

## Service from a list

- *New service from a list…* (services menu, the empty Service tab, ⌘K) takes a pasted order of service, an item a line, and makes a service named and dated as *New service* does. *Create* or ⌘Enter; Enter is a new line.
- A line loses its bullet, number ("1.", "2)"), time ("10:05 am") and length ("(5 min)") first (`clean`). Then, in order: the exact title of a song; references the Bible tab's translation has; a close title; else a **header** with the note "Not found in the library". A line that says it is a song (`SONG_WORDS`, in every language of the app) tries the close title before the reference.
- **Titles only, never lyrics**: the song search would find "Prayer" in half the library. Close means, in this order (`guess`): an alternate title, or the title but for brackets, article or what follows a dash or comma; a title the line starts with; every word in the title; the same misspelled (`find::Typed`). A **single word must be the whole title**: every order of service has its "Welcome".
- Anything but the exact title or reference is a guess: the item's note shows the line ("From the list: …"). A notice counts what was added and names the lines not found (5 at most).
- The look-up runs in the background on a connection of its own. Measured 2026-12-16, release build, 3,000 songs: 30 lines that match nothing take 46 ms.

## Sermon notes to slides

- **One** dropped `.docx` or `.pptx` asks what it is (`import_sorted` → `ask_office`): *Sermon* (the default) opens its words in the custom slide editor, *Song* imports it as *Import songs* does. Several files, a folder and Settings import songs without asking. `.ppt`, `.key` and `.odp` (`Dropped::Slides`) get a notice that says to drop a PDF.
- *Sermon* has the focus as the question opens, and is what Enter does until Tab reaches another button ([ui](../agents/ui.md)).
- Nothing is saved until *Save*: the editor opens as new and changed, so leaving it asks. Text over `MAX_NOTES` is refused.
- `split_slides` leaves a slide of up to `MAX_SLIDE_CHARS` alone, and makes a longer one a slide for each line, cut after a sentence when the line is too long. A PowerPoint file keeps its own slides. *Split into slides* does it to any text, and ⌘Z undoes it.
- Saving notes (`ItemEditor.notes`: from a file, or split) looks up the passages they name in the background (`order::passages`: those the Bible tab's translation has, each once). A notice names 5 at most and offers *Add to service*, which puts them after the notes (`Operator.passages`, `add_items`).

## Next week from last week

- *Duplicate service* dates the copy to the next same weekday after both today and the original (a Sunday when that has no date). A name that is only a date, as *New service* writes it for a day up to a month from the service's own, becomes the new date; any other gets "… copy". Both are made unique, and the copy opens in rename mode.
- *Replace with…* in a row's menu (headers too, so what a list didn't find can be filled) opens ⌘K with songs and passages only. The pick takes the row's place with its note and length, without the band's note and the stage layout, which were for the old one; the note "Not found in the library" goes too.
- `Palette.replacing` goes with the palette, so a later pick never replaces anything.
- The new item has a new id and the old one counts as **removed** (`took_out`, shared with `remove_at`): loaded or on screen, it stays there, and Next at its end loads the one in its place. *Undo* (`Removed.by`) takes the new item out the same way and puts the old one back under its id.

## Written references

`listener::written` reads a line or whole notes with the Sermon Listener's detector, so a book counts only with a chapter after it. On top of what is spoken it knows:

- The short names of `BOOK_ABBREVIATIONS`, with or without a full stop ("Rom. 8:28"), and "II Cor 5:17", "John 3.16".
- The parts after the first ("John 3:16, 18; 4:2"), as far as `parse_reference` reads them ([bible](bible.md)).
- Names without their accents ("Isaias"), "Salmo 23" of a book "Salmos", and "1 Jo" of "1 João". Words of two letters keep theirs, in the Bible field too: in Portuguese "Jó" is Job and "Jo" is João.
- Notes are read line by line (`passages`): the number the next line starts with is no part of the reference.
- **"Song" alone is no book**: "Song 1" is a line of a service order. Nor are "Mic 2" and "Dan 2" chapters ("Mic 6:8" is a verse). Never use `parse_reference` on a whole line: it takes any start of a name.

## Tests

Unit: `operator/order.rs` (a table of lines, passages), `operator/sermon.rs`, `operator/commands.rs`, `operator/service.rs` (dates and names of a copy), `songimport/{mod,office}.rs`, `listener.rs` (`written_references`). e2e: `service_from_list`, `sermon_notes` (`add_passages` presses the notice's button), `replace_item`. No scenario: the menu item *Duplicate service*, and Undo of a replacement (the channel can't press either).

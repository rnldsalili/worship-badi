# The words pages: people's phones and a video stream

Two pages of the [local-network server](remote.md) that show the words on screen and nothing else, without a PIN: `/words`, for the phones of people in the room, and `/stream`, for a browser source in OBS or vMix. The server, its other pages and limits: [remote.md](remote.md).

## Source

| Concern | Source |
|---|---|
| What is sent | [remote/wire.rs](../../src/remote/wire.rs) (`Words::for_phones`, `Words::for_stream`, `Style`, `hidden`) |
| When it is sent | [operator/remote.rs](../../src/operator/remote.rs) (`pages_live`, `pages_captions`, `stream_words`, `RemoteFeed::refresh_pages`, `counted`) |
| Who gets it, places | [remote/server.rs](../../src/remote/server.rs) (`Kind::Reader`, `Kind::Stream`, `wants`, `Hub::seat`, `place`) |
| The pages | [remote/web/](../../src/remote/web/): `words.html`, `stream.html`, both on `words.css` and `words.js`; `fit.js` (text size, shared with the stage page) is joined in front |
| Settings rows, the third card, the code for the media bin | [settings/remote.rs](../../src/settings/remote.rs) (`set_words`, `add_code`) |

## Rules

- **Anybody on the network reads these**, so `Words` is made from `Live` alone. Never send a reader the `stage` event or the operator's other state (stage messages, timers, notes, the next slide), and never what `Live` knows beyond the screen: `group` (the other slides), a media file's name, the theme's background path. `Style` picks fields one by one for that reason. `readers_get_what_is_on_screen_and_nothing_else` lists the exact fields.
- **`Operator::pages_live` is the one source of both pages.** In [practice](live-controls.md#practice-mode) it returns `Live::default()`, so both are empty; whatever else must be kept off them belongs there too.
- **`/words` is off by default** (`remote_words`, [data](../agents/data.md)): off, the page and its stream answer 404 and open streams end at once. `/stream` needs only the server: `/stage` shows the same words without a PIN already.
- **Nobody connected, nothing gathered.** Each event is made only while somebody who wants it is connected, compared with the last one sent, and published after the stage's and the phones' events, so a full room never goes first. A countdown goes as its end; the digits send nothing.
- **Text is only ever set as text** (`textContent`), and a font's name goes into CSS quoted.

## What each page shows

| Screen | `/words` | `/stream` |
|---|---|---|
| Slide, passage, quick text | Lines, reference, copyright line under every slide (`Live.item_footer`) | As the output: the copyright line on the first slide only |
| Black, Clear, logo, test pattern, practice | "Nothing on screen right now" | Empty |
| Picture, PDF, video | "A picture or video is on the screen" | Empty |
| Audience message | Shown, hidden by Black and the test pattern | Never |
| Captions | With the page's button (Mac only), at most every 500 ms (`CAPTIONS_EVERY`) | Never |

- Both follow `Live` with the outputs on or off, and stay on the slide while the output is locked, as it does.
- **`/stream`** is the built-in *Lower third on green* look (`Look::apply`) without the green: editing the *Lower third* theme restyles it. It sets no background colour and no `color-scheme`, or vMix and OBS stop being see-through. It has no `group`, so a long slide may shrink on its own, and slides change without a fade.
- **`/words`** ignores themes: the reader picks the size, light or dark, and captions, kept in that browser (`localStorage`, in a `try`).

## Connection

- A countdown's end is on the operator's clock. Both pages get it as a `now` event when their stream opens, never inside an event: the server replays the newest event, which may be minutes old.
- **Lost:** `/words` dims the old words under "Reconnecting…" until new ones come. `/stream` never shows a status: it keeps the words 5 s, then goes empty. A silent connection counts as lost after 25 s (`/stream`: 15 s) without a ping.
- **Retries** are the page's own, at a random 2–6 s (10–30 s when refused), so a room doesn't come back in one moment; EventSource's own retry is never used. EventSource hides the status, so a refused page asks the same address by XHR: 404 is switched off, 503 is full. A new build or language reloads `/words` at a random 5–25 s.
- `/words` closes its stream after 30 s hidden and reopens it when looked at. `/stream` never sleeps: a scene shown again would start with old words.
- The phone's own lock can't be held off: the browser's wake lock needs HTTPS.

## Places

- **Readers** (`Kind::Reader`: `/events?for=words`) have 256 places of their own (`MAX_READERS`): such a connection starts among the server's 64 and leaves every count once its request is read (`Open::leave`), so 200 phones, behind one router too, take nothing from screens and signed-in phones. All taken: 503, unless an address holds at least two more than the newcomer's; its oldest then ends (`place`), so one device can't keep the others out. `page=<hex>` names the open page: its new stream replaces one the phone lost without the computer hearing of it.
- **`/stream`** takes a place among the 64, like a screen, and counts as one in Settings.
- `Status.readers` follows at most once a second, so a room joining at once doesn't redraw the operator's windows 200 times.
- **Page loads still share the 64:** many phones behind one address (a router that hides them) can have loads refused; the static text asks to load the page again. Their connections stop waiting once they hold half of the address's places, so the phone remote there keeps working ([limits](remote.md#limits)).

## Settings

Settings → Remote, while the server runs: *Words for a video stream* (the address on 127.0.0.1 with *Copy*, and the one for another computer) and *Show the words on people's phones*, with the licence note beside the switch. Keep that note: the licences' summaries don't mention lyrics on people's own phones. With the switch on, the connect dialog has a third card; *Add the code to the media bin* imports its QR code as a PNG and sets the `MediaAdded` global, on which the operator reads the bin again. The code holds the address of that day's network.

## Tests and verification

- Unit: `wire.rs` (fields, covered states, countdown), `server.rs` (`a_reader_gets_only_the_words_and_only_while_they_are_on`, `a_video_stream_gets_only_its_own_words`, places), `http.rs` routes, `settings/remote.rs` (the code's picture, the count). e2e: `remote_words`, with 200 readers. Benchmarks: [remote.md](remote.md#tests-and-verification).
- Checked on macOS (2026-12-16) in headless Chrome against a debug build: every row of the table but captions, a lost, switched-off, full and restored connection through a local proxy, and the stream page beside the output window. The code for the media bin was read back with macOS's QR reader, its function called directly, not by a click.
- Not checked: OBS and vMix, real phones, a code scanned off a projector, running captions, many devices on real Wi-Fi, Windows and Linux.

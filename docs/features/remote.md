# Phones and screens (local-network server)

An optional server on the church's own network: a TV, tablet or phone opens the **wireless stage display** in its web browser, with no app to install. Step 1 of 4; a PIN-protected phone remote comes in steps 2–4 (planned, not built). The wired stage display it mirrors: [stage.md](stage.md).

## Source

| Concern | Source |
|---|---|
| Port plan, binding, LAN address, QR text, the times clock (`ms`), `Status`, the network guard test | [remote/mod.rs](../../src/remote/mod.rs) |
| The thread, connections, event streams, limits | [remote/server.rs](../../src/remote/server.rs) (`Server`, `Hub`) |
| Request parsing, routes, headers, the page's words | [remote/http.rs](../../src/remote/http.rs) (`parse`, `reply`, `PAGE_WORDS`, `VERSION`) |
| What is sent | [remote/wire.rs](../../src/remote/wire.rs) (`Stage`, `steady`) |
| The page | [remote/web/](../../src/remote/web/) `stage.html`, `stage.css`, `stage.js`, embedded with `include_str!` |
| Starting/stopping with the setting, the feed, the menu/palette action | [operator/remote.rs](../../src/operator/remote.rs) (`sync_remote`, `RemoteFeed`, `ConnectDevices`) |
| The stage as data | `Operator::stage_wire` in [operator/stage.rs](../../src/operator/stage.rs), `media_clocks` in [operator/media.rs](../../src/operator/media.rs), `chart_lines` in [operator/chord_chart.rs](../../src/operator/chord_chart.rs) |
| Settings → Remote, "Connect a phone or screen" | [settings/remote.rs](../../src/settings/remote.rs) (`render`, `open_connect_dialog`) |

## Contracts

- **Privacy.** The app never connects to the internet. This server only accepts connections, on the local network, and is off by default (`remote` setting). All network code stays in `src/remote/`: `network_code_stays_in_remote` fails on `std::net`, `smol::net`, `async_net`, `TcpListener`, `TcpStream` or `UdpSocket` anywhere else (Linux's single-instance Unix socket line is allowed), and on a `TcpStream::connect` in `src/remote/` outside tests. `lan_ip` finds the address with a UDP `connect` to 192.0.2.1 (TEST-NET), which sends no packet.
- **Off costs nothing:** no thread, socket or work. On: one thread, `remote`, running a smol `LocalExecutor` that owns every socket; the main thread never blocks on it (`publish` is a channel send). Dropping `Server` stops and joins the thread, so the port is free at once; `sync_remote` drops the old one before binding again (GPUI releases entities late).
- **State, not pixels.** One `stage` Server-Sent Event per change: `stage_wire` reads the same `stage_info` the wired display draws. With no screen connected nothing is gathered. Messages are compared with `now` at 0, so only a real change is sent; a per-second check runs only while a screen is connected (the clock's minute, a media end). Each stream keeps only the newest message per event name; a new stream gets the newest at once. A `ping` event every 10 s (a comment would reach no script). `TCP_NODELAY`.
- **Times tick in the browser.** Ends and starts are ms on one clock (`remote::ms`); every message carries its `now`, and the page keeps an offset from `performance.now()`, so a TV with a wrong clock still counts right. The time of day comes pre-formatted from the operator (its 12/24-hour style). `steady` keeps a playing file's end still unless it moved a second.
- **Page words** come from `t!` when `/stage` is served (`PAGE_WORDS`, in a JSON `<script>`); the operator's own text arrives translated. A page whose `v` (hash of the three files) or `lang` differs from a message reloads, at most every 5 s.
- **Limits:** 32 connections (more are closed), 8 KB request head (431), 5 s to send it, 5 s per write (a stalled screen is dropped and reconnects). GET only: any other method, HEAD included, gets 405. The parser never panics (`malformed_requests_are_answered_400_never_a_panic`, random noise included).
- **Routes:** `/` redirects to `/stage` (it becomes a chooser once `/remote` exists; `/remote` is reserved); `/stage`, `/stage.css`, `/stage.js`, `/icon.svg` with `no-cache` + ETag and a CSP that allows only this origin; `/events`; anything else 404. Paths ignore case and a trailing slash.

## The page

- Plain ES5 (old TV browsers), no framework, build step, web font or outside request. 1rem = 10% of the visible height (set from `innerHeight`), so sizes read as the wired display's vh: header 8%, NEXT bar 6%, banner 14%. Same colours.
- Five layouts as on the wired display; text is fitted only on change or resize: whole lines unless that makes them too small (Bible passages wrap when that sets them bigger), 24% of the box at most (45% in *Lyrics, large*). Second-language lines 80%, italic. Chords: (chord, text) parts from `chart_lines`, whole lines first, wrapped only below half size. *Timer* shrinks the clock and readouts to the width.
- Header items truncate before the badge and clock. Banner flashes three times in 3 s per message number (steady under reduced motion). "Reconnecting…" after an error or 25 s without an event; the stream is recreated and the page recovers when the app comes back. A *Full screen* button where the browser has it, fading after 3 s with the pointer.

## Settings and connecting

- **Settings → Remote:** *Let phones and screens connect* (`remote` = `on`/`off`), the address and screen count, *Show how to connect…*; *Advanced → Port* (`remote_port`, empty = automatic). Both take effect at once ([data](../agents/data.md)).
- **Port:** automatic tries 80, then 4747, then any free port; a typed port is used exactly, with a plain error if taken or reserved. The address omits `:80`. Under QA (`WORSHIP_BADI_QA`) the server takes any free port on 127.0.0.1 only (no firewall prompt) and reports `remote_url`, `remote_screens` ([qa.rs](../../src/qa.rs)).
- **"Connect a phone or screen"** (Settings, the app menu *Connect a Phone or Screen…*, ⌘K): off: one sentence and *Turn on* (Enter). On: a QR code (`stage_qr`, upper case so it fits a version-2 code), the typed address, `<name>.local` on macOS (`platform::local_host_name`), "same Wi-Fi", and the live screen count. Room on the right for step 2's second code.

## Seams for steps 2–4

- A new kind of message: another `&'static str` event name through `Server::publish`; a stream keeps the newest of each name.
- The phone remote's page: a new route in `http::reply` (`/remote` is reserved), its files in `web/`, its words in a `PAGE_WORDS`-like list; `/` becomes the chooser.
- Commands from a device (POST, PIN) are not accepted yet: `reply` refuses everything but GET.

## Tests and verification

Unit tests: request parsing and limits, malformed and random input, routes and ETags, the wire JSON, `steady`, the port plan and bind errors, `ms`, the event streams (newest at once, each change, hang-up noticed, cache cleared, connection limit, stop frees the port), a published stage reaching a screen, `chart_lines`, the port field and the QR size, the guard test. e2e `remote_stage`: Enter in the dialog turns it on, `next` reaches a stream. Benchmark `remote_push_slide`.

Checked in the running app on macOS (2026-12-14): the dialog off and on, curl of every route, the stream and its ping, the five layouts in headless Chrome at 1920×1080 and 1024×768, recovery after the app quit and restarted and after it was frozen 30 s, automatic port 80 without admin rights. Banner, badges, countdowns, captions, pace colours and bilingual lines were checked with hand-made events against the same page, not from the app. Not checked: a real phone, tablet or TV (Safari, Android, smart-TV browsers), a firewall prompt (the firewall was off), Windows and Linux, a busy or reserved typed port in the running app.

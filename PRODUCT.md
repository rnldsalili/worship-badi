# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Stack

delegated: static HTML and CSS in `site/`, no build step, hosted as Cloudflare static assets. One page needs no framework; move to a site generator when a second kind of page (user guide, changelog, translations) appears. This covers the website only. The app itself is Rust on GPUI ([AGENTS.md](AGENTS.md)).

## Users

Volunteer operators who run lyrics and Bible slides at a small or mid-size church (confirmed 2026-12-13). They have little training, sit at a booth during a live service, and often use a Mac that is not theirs. Their job: put the right words on the screen at the right moment, and never be the reason the room stops singing.

Secondary, not confirmed as a page audience: worship leaders who plan a service at home and send it to the operator; the band and preacher who read the stage display.

## Product Purpose

Worship Badi is a desktop app for macOS, Windows and Linux that projects song lyrics and Bible passages to a second display. It exists so a volunteer can run a service without fearing the software. Success for the website: a visitor understands what the app does, trusts it for a live service, and downloads it.

## Positioning

- The app works without the internet: no telemetry, no account, no update checks. It connects only when the user presses Download for a Bible, only to fetch that one file, and sends nothing about them. A neighbouring product with cloud sync or licence checks cannot say this. Its only other network use is optional and local: phones on the church's own Wi-Fi can run the slides or show the words, and screens can show the stage display, off until turned on, and the app only answers them.
- No auto-update, by design, so nothing interrupts a live service.
- The Sermon Listener hears spoken Bible references ("John three sixteen") and queues them, with recognition on the Mac (macOS only: the listener and live captions are hidden on Windows and Linux); audio and transcripts are never stored or sent.
- A native app (Rust, GPUI), one library file, no server.
- Free and open source under the MIT licence (confirmed 2026-12-13; the repository is public).

## Operating Context

A booth at the back of a church during a live service: operator computer, projector or TV as the audience output, optionally a stage display for the band, optionally OBS capturing a lower third for a livestream, optionally a Stream Deck. Services are planned ahead (often by someone else) and arrive as a `.wbservice` package. Existing libraries come from ProPresenter, EasyWorship, OpenLP, FreeShow, VideoPsalm, FreeWorship, SongSelect, OpenLyrics, ChordPro, OnSong, PowerPoint or Word.

## Capabilities and Constraints

Confirmed in the repository ([README.md](README.md)):

- Songs: section markers, arrangements, chords with transpose, a translation under each line, search across title, writers, tags and lyrics, CCLI footer and usage report.
- Bible: import eBible.org zips (USFX), Zefania, OSIS, Beblia or OpenSong XML; type a reference (`jn 3:16-18`) or search the text; a second translation under each verse.
- Service: a service order with songs, passages, custom slides, countdowns, headers, notes, dates, run-down timing, a readiness check and a practice mode that keeps the outputs empty.
- Outputs: several outputs with looks (lower third, chroma key, transparent), a capture window for OBS, a stage display with seven layouts, which each player can set on their own tablet, and timers.
- Live controls: logo, quick text, lock, audience messages, live captions, clear groups.
- Media bin: images, videos, audio and PDFs as slides.
- Local network, off until turned on: a phone remote with a PIN, the stage display in any browser, the words on people's phones, and the words for a video stream.
- Print and PDF: run sheet, lyric sheets (with chords for the band), song index, a one-page guide for a new volunteer.
- Command palette (⌘K, Ctrl+K on Windows and Linux), `worshipbadi://` URLs for Stream Deck and Shortcuts.
- Interface in six languages: English, Filipino, Spanish, Brazilian Portuguese, Korean, Indonesian.
- macOS 12 or later, with one file for Apple silicon and one for Intel; 64-bit Windows 10 or later (an unsigned installer, so SmartScreen warns on first run); Linux on x86_64 or arm64 (a `.deb` for Debian 12, Ubuntu 22.04, Linux Mint 21 and LMDE 6 or later, a `.tar.xz` for other distributions with glibc 2.35 or later). Version 0.2.1. Not signed with a Developer ID, so Gatekeeper warns on first open; the user decided against code signing (2026-12-16).
- The app holds a sample service of 17 public-domain hymns and downloads five free Bibles (three English, one Tagalog, one Cebuano), both only when the user asks; the site offers the same Bible files for a computer that is never online. The user imports their own songs and other Bibles.

The site says Mac, Windows and Linux since 0.2.0, the first release with Linux packages. Linux has had little use on real desktops, so the site asks people to try it with their projector before a service.

## Brand Commitments

- Name: Worship Badi. "Badi" is "buddy": a friendly helper beside the operator (confirmed 2026-12-13). Voice: warm and plain, never salesy.
- Logo: the Waveform Cross mark, five rounded bars from pink `#ff6fae` to violet `#7b5cff` on a `#251c52` to `#0d0a1f` rounded square ([assets/logo/mark.svg](assets/logo/mark.svg), [assets/icon/icon.svg](assets/icon/icon.svg)).
- Wordmark: "worshipbadi" in Space Grotesk 700, "worship" `#1a1438` and "badi" `#5b3fe0`; on dark, white and `#7b5cff`.
- The website keeps the app's privacy stance: no analytics, no third-party requests.

## Evidence on Hand

- The app itself, to screenshot from a scratch library (`WORSHIP_BADI_DB`).
- Logo and icon files in `assets/`.
- The README's usage guide and the feature docs.

Absent, never to be invented: testimonials, user counts, church names, press, benchmarks, comparisons with named competitors' prices.

## Product Principles

1. Nothing interrupts a live service.
2. It works without the internet: it connects only for the one download the user presses, and sends nothing about them.
3. A volunteer can run it: plain words, obvious next step.
4. Say only what the app does today.

## Accessibility & Inclusion

WCAG 2.2 AA for the website: contrast, keyboard access, reduced motion honoured. Visitors include volunteers of any age on phones and older laptops.

# Sermon Listener

While the preacher speaks, the Bible references they say ("John three sixteen", "Romans 8 28") queue up in the operator's Listen tab, to load with one click. Privacy is the product: recognition runs on the Mac, and audio and transcripts are never stored or sent. Keys and toolbar: [ui.md](../agents/ui.md). Loading a passage: [bible](bible.md#slides).

## Source

| Concern | Source |
|---|---|
| Detection (pure, tested): spoken numbers, book matching, reference grammar, snippets, the dedup queue, locale choice, contextual strings | [listener.rs](../../src/listener.rs) |
| Speech session, request chaining, Listen tab, toolbar toggle and pill, ⌘⇧L, palette rows | [operator/listener.rs](../../src/operator/listener.rs) |
| Recognizer and microphone | gpui-kit's `speech` feature (`SpeechState`, `SystemRecognizer`, `Microphone` in gpui-component `src/speech/`) |
| Language picker | `render_listener_language` in [settings/mod.rs](../../src/settings/mod.rs) |
| Usage descriptions, microphone entitlement | [scripts/bundle.sh](../../scripts/bundle.sh), [scripts/entitlements.plist](../../scripts/entitlements.plist) |

## Privacy contracts

- **On-device only.** gpui-kit's `SystemRecognizer` sets `requiresOnDeviceRecognition` on every request and reports a locale without an on-device model as unsupported. `pick_locale` refuses (warning notification pointing at System Settings → Keyboard → Dictation → Languages) rather than fall back to server recognition or to another language. Never add a path that lets audio leave the Mac.
- **Nothing stored.** No audio or transcript is written anywhere, logs included. The rolling transcript is the previous request's text (last `KEEP_CHARS` characters) plus the running one, dropped when listening stops. The queue lives in memory until *Clear queue* or quit.
- **Never starts by itself.** Off at launch; only ⌘⇧L, the toolbar's *Listen*, the tab's *Start listening* or the palette row start it. Quitting drops the session with the operator.
- **Nothing goes live by itself.** Enter, a double click or *Load* calls `cue_passage` (the Bible tab's translation, cued, like Enter in the Bible field). Loading only cues, so it is not gated by the output lock.

## Recognition

- `start_listening`: reads `listener_locale` (default `en-US`), checks it against `SystemRecognizer::supported_locales()` (the on-device ones), then checks the bundle's `NSSpeechRecognitionUsageDescription`: without it (`cargo run`) macOS can't ask for permission, so it refuses with a notice.
- Contextual strings: the 66 English names, then the Bible tab's own names, at most 100 (`contextual_strings`).
- **Chained requests.** macOS ends a request after about a minute. On `Final` or a recognizer error the next request starts at once; at a pause (1.2 s of no new text) after 50 s the running request is stopped so the next starts before macOS cuts it. A request ending within 2 s waits 0.5 s before the next; five such in a row stop listening with an error notice.
- Permission denied or restricted (microphone or speech), no input device, or the language becoming unavailable stop listening with a notice saying where to fix it (System Settings → Privacy & Security, Sound, or Keyboard → Dictation).

## Detection

- `detect(text, names, done)` runs over previous + current text on every partial result, so a reference spoken across two requests is still found.
- Book names: `STANDARD_BOOKS`, `ALIASES` (in [bible.rs](../../src/bible.rs)), `SPOKEN` recognizer spellings and the Bible tab's own names; numbered books also match "1st", "first" and "one" ("one John").
- **A book needs a chapter number right after it** ("John said", "Mark my words", "Job", "Acts of kindness" are not references), the chapter must exist (`CHAPTERS`) and a reference never runs across a sentence end (`.`, `?`, `!`). One-chapter books are cited by verse ("Jude 3").
- Grammar: "three sixteen", "chapter 3 verse 16", "3:16", ranges with `-`, *to*, *through*, *and*; numbers in digits or words up to 176 ("one hundred nineteen", "a hundred and five", "twenty-three"). Three or more digits run together split into chapter and verse, the longest valid chapter first ("John 316" → 3:16).
- A reference followed only by joining words and no sentence end ("John three", "3:16 through") waits for the next word, even from the next request, so a half-said verse doesn't queue as a chapter. "Turn to Psalm 23." queues at once.
- **Dedup:** the same reference heard within 2 minutes of its last hearing is one entry; re-reading the transcript refreshes it rather than adding it again. At most 100 entries, newest first.
- Known limit: a number word before "John" can read as its ordinal ("chapter two John three" → 2 John 1:3).

## Listen tab

- The fourth library tab: a full-height queue fits rows with the verse text, which the dense Bible tab (field, picker, search hits) has no room for, and the toolbar pill shows the state from any tab.
- Rows: reference (Bible tab's book names), time heard, the verse text read once per translation (`heard_text`, "Not in …" when missing) and the heard snippet. Click selects; Enter (selected, else newest), double click or *Load* loads. The last transcript words show small and muted while listening.
- Toolbar: *Listen* (ghost, `Mic`) or the red *Listening* pill (`LIVE_RED`, white bold; tooltip names the language). Palette: *Start/stop listening (Sermon Listener)* and *Listen tab*, chained onto the Actions rows from `palette_actions`.

## Settings

`listener_locale`: Settings → General → Sermon Listener → *Language*. The menu lists only on-device locales, read when it opens (asking the system about each language is slow). Read by the operator when listening starts, not through `Prefs`.

## Tests and verification

- `listener::tests`: spoken numbers, references, ranges, ordinal books, run-together digits, false positives, a sample sermon, the Bible's own names, waiting for a half-said reference, snippets, the dedup window, the on-device locale choice, contextual strings.
- Unverified in the running app at the time of writing: microphone and speech permission prompts, recognition quality and request chaining over a whole sermon, the Listen tab's look, the pill, and the Settings menu. A bundled app is needed for permission; `cargo run` refuses with a notice.

# Sermon Listener

While the preacher speaks, the Bible references they say ("John three sixteen", "Romans 8 28") queue up in the operator's Listen tab, to load with one click; so do verses quoted without their reference. Privacy is the product: recognition runs on the Mac, and audio and transcripts are never stored or sent. Keys and toolbar: [ui.md](../agents/ui.md). Loading a passage: [bible](bible.md#slides).

## Source

| Concern | Source |
|---|---|
| Detection (pure, tested): spoken numbers, book matching, reference grammar, snippets, quotations, the dedup queue, locale choice, contextual strings | [listener.rs](../../src/listener.rs); `impl Bibles for Db` in [db.rs](../../src/db.rs) |
| Evaluation of quotations over whole Bibles and sermons (test only) | [listener_eval.rs](../../src/listener_eval.rs) |
| Speech session, request chaining, Listen tab, toolbar toggle, ⌘⇧L, captions toggle ⌘⇧C, palette rows | [operator/listener.rs](../../src/operator/listener.rs) |
| Captions layer: `Captions`, `CaptionStyle`, line wrapping, stacking with the message band, drawing (pure, tested) | [layers.rs](../../src/layers.rs) |
| Captions settings (Settings → Sermon Listener → Captions) | [settings/captions.rs](../../src/settings/captions.rs); `Prefs::captions` in [library.rs](../../src/library.rs) |
| Recognizer | gpui-kit's `speech` feature (`SpeechState`, `SystemRecognizer` in gpui-component `src/speech/`) |
| Microphone: `Microphone` (cpal), `Batcher`, `Converter` (the kit's, copied); permission `platform::microphone_denied`; names `platform::microphones` | [operator/listener.rs](../../src/operator/listener.rs) |
| Language and microphone pickers | `render_listener_language`, `render_listener_input` in [settings/mod.rs](../../src/settings/mod.rs) |
| Usage descriptions, microphone entitlement | [scripts/bundle.sh](../../scripts/bundle.sh), [scripts/entitlements.plist](../../scripts/entitlements.plist) |

## Privacy contracts

- **On-device only.** gpui-kit's `SystemRecognizer` sets `requiresOnDeviceRecognition` on every request and reports a locale without an on-device model as unsupported. `pick_locale` refuses (warning notification pointing at System Settings → Keyboard → Dictation → Languages) rather than fall back to server recognition or to another language. Never add a path that lets audio leave the Mac.
- **Nothing stored.** No audio or transcript is written anywhere, logs included. The rolling transcript is the previous request's text (last `KEEP_CHARS` characters) plus the running one, dropped when listening stops. Captions show a copy of it in `Live.layers`, memory only. The queue lives in memory until *Clear queue* or quit.
- **Never starts by itself.** Off at launch; only ⌘⇧L, the toolbar's *Listen*, the tab's *Start listening*, the palette row or turning captions on start it. Quitting drops the session with the operator.
- **Nothing goes live by itself.** Enter, a double click or *Load* calls `cue_passage` (the Bible tab's translation, cued, like Enter in the Bible field). Loading only cues, so it is not gated by the output lock.

## Recognition

- **Where `platform::SPEECH` is false** (Windows for good: its recognizer needs online mode; [platform](../agents/platform.md)) the Listener has no entry point: no Listen tab (later tabs keep their indices, `render_library`), toolbar toggle, Settings page, palette rows, ⌘⇧L/⌘⇧C bindings or sheet rows (`row_if`), and no Captions checkbox on Settings → Outputs looks. Only `worshipbadi://captions` still reaches `start_listening`, which answers with a notice.
- `start_listening`: refuses with that notice where `SPEECH` is false. Then reads `listener_locale` (default `en-US`), checks it against `SystemRecognizer::supported_locales()` (the on-device ones), then `platform::speech_permitted` (the bundle's `NSSpeechRecognitionUsageDescription`): without it (`cargo run`) macOS can't ask for permission, so it refuses with a notice.
- Contextual strings: the 66 English names, then the Bible tab's own names, at most 100 (`contextual_strings`).
- **Chained requests.** macOS ends a request after about a minute. On `Final` or a recognizer error the next request starts at once; at a pause (1.2 s of no new text) after 50 s the running request is stopped so the next starts before macOS cuts it. A request ending within 2 s waits 0.5 s before the next; five such in a row stop listening with an error notice.
- **Microphone off the main thread.** The app's own `Microphone` (not the kit's) mixes, resamples and gathers 100 ms (`BATCH`) on Core Audio's thread, so the main thread wakes about 10 times a second for audio, not about 100 (once per buffer). Same device, samples (`batches_hold_the_kits_samples`, `batches_carry_samples_across_buffers`) and errors as the kit's; a stop drops the batch not yet sent (100 ms or a little more, as a batch ends on a device buffer).
- **Which microphone:** the one named in `listener_input`, else the system's default. A saved one that is not connected gives a notice and the default is used (`pick_input`). Core Audio opens it by name at each request; a headset's microphone and speakers share a name, so the one that opens as an input counts.
- **Trap: never call cpal's `input_devices`, or ask a device for its configurations, only to list it.** Both open the device, so macOS asks for microphone permission and the main thread waits for the answer (seen: 450 s). `platform::microphones` (AVFoundation) and cpal's `devices` with `name` open nothing.
- Known limit: `Batcher` averages every channel, so one live input of a 16-channel mixer arrives 24 dB quieter.
- Permission denied or restricted (microphone or speech), no input device, or the language becoming unavailable stop listening with a notice saying where to fix it (System Settings → Privacy & Security, Sound, or Keyboard → Dictation).

## Detection

- `Transcript::detect` runs over previous + current text on every partial result (previous is split into words only when it changes; `BookNames` is keyed by a name's first word), so a reference spoken across two requests is still found. A partial result redraws only the library pane, and only while the Listen tab shows (`on_speech`); captions redraw through `set_layers`, which notifies only `Live`: a new word redraws the preview, not the toolbar, library or centre. Anything new that shows heard words or the queue elsewhere must notify itself.
- Book names: `STANDARD_BOOKS`, `ALIASES` (in [bible.rs](../../src/bible.rs)), `SPOKEN` recognizer spellings and the Bible tab's own names; numbered books also match "1st", "first" and "one" ("one John").
- **A book needs a chapter number right after it** ("John said", "Mark my words", "Job", "Acts of kindness" are not references), the chapter must exist (`CHAPTERS`) and a reference never runs across a sentence end (`.`, `?`, `!`). One-chapter books are cited by verse ("Jude 3").
- Grammar: "three sixteen", "chapter 3 verse 16", "3:16", ranges with `-`, *to*, *through*, *and*; numbers in digits or words up to 176 ("one hundred nineteen", "a hundred and five", "twenty-three"). Three or more digits run together split into chapter and verse, the longest valid chapter first ("John 316" → 3:16).
- **Verses without a book** (`relative`, English only): "verse 8", "verses 8 to 10", "chapter 5 verse 3", "next verse" follow the last reference heard; "chapter 5" alone queues nothing but moves the verses after it there. Only verses the Bible tab's translation has (`Db::last_verse`). Not when the number counts something else ("this verse two things…", `DETERMINERS`) or the verse is of something else ("verse two of the hymn", "verse 28 of Romans 8").
- **Every reading resolves left to right from a fixed start**, or "next verse" would run on (17, 18, 19…) as partial results repeat it: `Transcript::before`, the last reference before the kept text, moves only when a request ends. With none heard, the start is the loaded passage (`loaded_verses`: its live, else cued, verses) for words said after it was loaded; once used it stays, so loading the queued verse moves nothing.
- A reference followed only by joining words and no sentence end ("John three", "3:16 through") waits for the next word, even from the next request, so a half-said verse doesn't queue as a chapter. "Turn to Psalm 23." queues at once.
- **Dedup:** the same reference heard within 2 minutes of its last hearing is one entry; re-reading the transcript refreshes it rather than adding it again. At most 100 entries, newest first.
- **Quoted verses** join the same queue, marked: [Quotations](#quotations).
- Known limit: a number word before "John" can read as its ordinal ("chapter two John three" → 2 John 1:3).

## Quotations

A verse said without its reference ("for God so loved the world that he gave…") queues as an entry marked *Quoted* (`Entry::quoted`). Like any entry it is never cued or shown by itself.

- **Found by runs of four words.** `Transcript::quotes`, after every `detect`, looks up each new word with the three before it as a phrase in every installed Bible (`Db::verses_with_phrase`). A run in 64 verses or more is everyday wording and counts for nothing. A verse with the last run, two runs or more in the last 40 words and one rare run (at most 3 places) is a candidate.
- **Then compared word by word** (`align`): a word in order counts 1, each word added, left out or different −2. It is a quotation from 8 of the verse's words (7 when three runs are rare) worth 6 or more, or a whole verse of 5 words or more ("I and my Father are one").
- **Verses with the same words** ("Now unto him that is able to" is in Ephesians 3 and Jude) wait for the word that tells them apart, up to 20 words (`Transcript::open`). Parallel accounts that stay alike queue the best match, else the first in Bible order.
- The last word of a partial result waits, as the recognizer may still change it.
- **Quiet** (`Queue::quote`, `Operator::detect`) when an entry of the last 2 minutes has the verse, or it is in the loaded chapter. A quoted entry grows by the next verse, or the one after: a passage read aloud is one entry.
- Cost, with three Bibles in a release build on a busy Mac: 0.4 ms for the middle partial result, 2 ms for the slowest in a hundred (cold lookups of common words can take tens), on the main thread but off the key-to-output path (bench row `listener_partial_3_bibles`). Words seen before are not looked up again.

### Evaluating quotations

The numbers in `listener.rs` ("What makes a quotation") were tuned on one set of sermons and checked once on another. **Change none of them without this evaluation**, with new final books once you have looked at these. A wrong verse in the queue is worse than a missed one; the bar is at most 2 wrong entries an hour of speech (8,000 words) and 80% of quotations of 8 words or more found.

1. Make a folder outside the repository; its files must never be committed. `bibles/`: eBible.org's `eng-kjv2006_usfx.zip` and `engwebp_usfx.zip`, as they come. `tune/` and `final/`: plain-text sermons from Project Gutenberg, one `.txt` each.
2. Run `WORSHIP_BADI_QUOTES=<folder> QUOTES_SET=final cargo test --release --bin worship-badi -- --ignored --nocapture eval_quotations`. `QUOTES_SET` defaults to `tune`; `QUOTES_MISHEARD=12` gets every 12th word wrong; `SURE` (default 10) is the number of exact words in a row from which an entry isn't listed.
3. Read every `CHECK` entry. It is right when the preacher quotes that verse there, or one with the same words; a chance likeness, or a different verse of the same story, is wrong. `MISSED` lists quotations not found.

Result of 2026-12-16, on the final set (Gutenberg 11693, 27316, 33014, 33520, 42518: Moody, Spurgeon and others, 31.3 hours):

| | Result | Bar |
|---|---|---|
| Wrong entries | 19 of 848, 0.61 an hour | 2 an hour |
| Quotations of 8 words or more found | 795 of 806, 98.6% | 80% |
| … with every 12th / 8th word misheard | 90.0% / 84.7% | |

- The 322 entries with fewer than 10 exact words in a row were read one by one. Of the others a random 45 were read: all right.
- Wrong entries are Bible-like wording ("bring the children of Israel out of" → Exodus 6:13, "one on the right … on the left" → Matthew 27:38) or a sister verse (Romans 5:11 for 5:1, Luke 12:46 for Matthew 24:51). Two come from the World English Bible's deuterocanon ("Now I say to you" → 2 Esdras 14:7).
- The tuning set (Gutenberg 11713, 14139, 30449, 33340, 28.0 hours) gave 99.3% and about 0.4 wrong an hour.
- **Not shown by it:** these are printed sermons of 1860–1910 by preachers who quote the King James Version. Modern speech, a modern translation and a real recognizer are untested.

## Listen tab

- The fourth library tab: a full-height queue fits rows with the verse text, which the dense Bible tab (field, picker, search hits) has no room for, and the toolbar toggle shows the state from any tab.
- Rows: reference (Bible tab's book names), time heard, the verse text read once per translation (`heard_text`, "Not in …" when missing) and the heard snippet; *Quoted* beside the reference of one found by its words. Click selects; Enter (selected, else newest), double click or *Load* loads. The last transcript words show small and muted while listening.
- **Level bar** while listening: ten steps from `SpeechState::levels` (the kit's: 50 dB, room noise 0, of the sound the recognizer gets). `on_level` redraws the library pane only, on this tab only, when the step changes.
- Toolbar: *Listen* (`Mic`), ghost while off and filled `LIVE_RED` with white text while listening; same label and width either way, spoken as "Listening. Stop listening", tooltip names the language. Palette: *Start/stop listening (Sermon Listener)* and *Listen tab*, chained onto the Actions rows from `palette_actions`.

## Captions

- **What:** the last 1–3 lines of what is heard, live on the output as an output layer (`Layers.captions`), updating with each partial result; older lines scroll off the top. Off at launch, never saved as on (the `captions` setting holds only the look).
- **Toggle** (`toggle_captions`): ⌘⇧C (`Operator` context, works while typing), the Listen tab's *Captions* switch, ⌘K *Captions on the output* and `worshipbadi://captions`. Turning on starts listening if needed (a refusal leaves them off); stopping listening takes them down. Both go through `locked_out`: with captions up, ⌘⇧L's stop is refused while locked. A recognizer error stops listening and takes captions down even while locked (no words to show).
- **Updates** (`refresh_captions`, after every speech event and in `restyle`): rebuilds `Captions { previous, current, style }` from the transcript and `Prefs::captions`, and writes `Live` only when it changed. Not gated by the lock, like a countdown's ticks.
- **No jump at request chaining:** `caption_lines` wraps each request's text on its own, then keeps the last `lines`. When a request ends its text becomes `previous` unchanged and `current` is empty, so the same lines stay up; the next request starts a new line. Wrapping is measured in ems (`render_captions`), so the LIVE preview breaks lines where the output does. Lines end where `layers::pieces` allows, so Chinese and Japanese wrap without spaces. Wrapped lines are kept per width (`Wrapped`): a draw with the same text wraps nothing, and text that grew at its end re-wraps only its last two lines (`kept_lines_are_the_lines`).
- **Drawing and stacking:** each line on its own dark strip (background opacity), left-aligned in a centred column 90% wide, 5% of the height from the chosen edge. An audience message band on the same edge pushes them just past it (`captions_offset`, `band_height`), so both stay readable. They never crossfade, stay up across slides, Black covers them and the test pattern hides them ([live controls](live-controls.md#output-layers); Clear all takes them down).
- **Stage display:** shown over the layout only with Settings → Sermon Listener → Captions → *Stage display* on (`style.stage`, off by default).
- **Machine-made:** the switch's tooltip, a note on the Listen tab while they are on, and the Settings help say captions are machine-made and can be wrong.
- Known limit: the last words stay up through a silence until captions or listening are turned off.

## Settings

`listener_locale`: Settings → Sermon Listener → *Language*. The menu lists only on-device locales, read when it opens (asking the system about each language is slow). Read by the operator when listening starts, not through `Prefs`. It is separate from the interface language (`ui_language`).

`listener_input`: *Microphone*, a device's name; none or empty is *System default*. The menu lists what is connected when it opens. Read when listening starts, so a change counts from the next start.

`captions` (JSON, `CaptionStyle::parse` clamps): Settings → Sermon Listener → *Captions*: lines (1–3), position (top/bottom), text size, background opacity, stage display. Through `Prefs`; a shown caption follows changes at once.

## Tests and verification

- `layers::tests`: caption style parsing, word wrapping, the last lines scrolling, chaining without a jump, stacking past a message band. `output::tests::captions_never_crossfade`. `command_url::tests::layer_commands` (`captions`).
- e2e `listener` and `listener_loaded`: `hear/<text>` ([qa.rs](../../src/qa.rs)) feeds text as a partial result to `Operator::hear`, no microphone or `SPEECH` needed; `heard` is the queue.
- `operator::listener::tests`: the converter against the kit's expected samples, 100 ms batches, the level bar's steps.
- `listener::tests`: spoken numbers, references, ranges, ordinal books, run-together digits, false positives, a sample sermon, the Bible's own names, waiting for a half-said reference, snippets, the dedup window, the on-device locale choice, the microphone choice, contextual strings; quotations over 19 King James verses in two Bibles: each found, everyday words that are like them, misheard words, a new request, verses that begin alike, a psalm read aloud as one entry.
- Unverified in the running app at the time of writing: microphone and speech permission prompts, recognition quality and request chaining over a whole sermon, the Listen tab's look, the pill, and the Settings menu. Captions too: their look on a projector, word-by-word updates over a sermon, stacking with a real message band, the stage overlay and the Settings group. The microphone choice and the level bar's movement need real hardware: a USB mixer, and unplugging it while listening. A bundled app is needed for permission; `cargo run` refuses with a notice.

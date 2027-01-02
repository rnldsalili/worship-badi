# End to end: driving the real app

Read when: trying a change in the running app, adding a scenario, reading a `FAIL` line of `QA e2e`, or running this on Windows or Linux for the first time. The driver is [app.py](app.py); the protocol it speaks (commands in, state out, the seq rule, every state field) is the comment at the top of [src/qa.rs](../../../src/qa.rs). Runs on macOS, Windows and Linux; [OS traps](#os-traps).

## Try a change by hand

```bash
qa() { python3 -I .agents/skills/quality/app.py "$@"; }   # `python -I` on Windows
qa start --seed all                      # session default: pid 4242, startup_ms 160, ready in 230 ms, scratch …
qa send "song/Amazing Grace" next        # prints only what changed:  live_ix: null -> 0   text: "" -> "Amazing grace…"
qa send output --wait outputs_open=1     # a window opening is only started by the command: wait for its field
qa send key/secondary-t "type/Welcome all" key/enter     # quick text, through its dialog
qa state text quick_text                 # named fields; no names = every field on one line
qa shot output                           # prints a PNG's path; Read it only if state can't answer
qa stop                                  # exit code, new errors.log/crash.log lines, scratch folder removed
```

| Command | Does |
|---|---|
| `start [--release] [--seed NAMES] [--library FILE] [--front]` | `cargo build` (output in `target/qa/app/build-*.log`), a fresh scratch folder and library, the app ready. `--library` starts on a copy of a library file and its `media/`, with automatic backups off |
| `send LINE… [--wait FIELD=VALUE…] [--timeout S]` | Runs the lines in order, waits for the app to take them, then for every condition after `--wait` (`FIELD!=VALUE` too; the value is JSON, else text; all that follows `--wait` is a condition, so the lines come first). A line the app counts as bad: exit 2 |
| `state [FIELD…]`, `wait FIELD=VALUE… [--timeout S]` | Read, or wait without sending (10 s unless `--timeout`) |
| `shot [operator\|output\|stage\|settings] [--out PNG] [--title TEXT] [--full]` | One window's picture, at one pixel per point unless `--full` |
| `stop [--keep]` | `quit`; kills only if it will not go, and only the process `start` made (a session whose app is already gone, after a crash or a restart, is reported as ended and cleared). Exit 1 and the scratch folder kept when the exit code isn't 0 or the logs gained lines |
| `soak [--rounds N] [--outputs 2] [--changing] [--release] [--exe PATH]` | Outputs open and close while videos start, about 2 s a round, one app at a time: a freeze or a quit that never comes ends it with exit 1. Not in `e2e`, whose `video_open_close` does 12 rounds: run it when the video backend or an output's opening and closing changed |
| `e2e [--only NAME…] [--jobs N] [--release] [--keep] [--json]` | The scripted suite (names separated by spaces or commas), several scenarios at once on macOS (`--jobs 1`: one by one). Ends `QA e2e: PASS 20/20 in 14s`; exit 0, 1 (a scenario failed), 2 (could not run) |
| `measure [--json]` | Release build: the `app_` metrics ([METRICS.md](METRICS.md)) |
| `selftest` | The driver's own logic, no app, under 2 s |

Every command but the last four takes `--session NAME`, so several apps can run at once. The suites print paths from the checkout root. Everything lives in `target/qa/app/`: `session-NAME.json`, the scratch folder `session-NAME.d/` (`library.db`, `media/`, `app.log`, `commands.txt`, `state.json`, `errors.log`), `shots/` (kept after `stop`), `e2e.log`, `measure.log`, a kept `e2e-<scenario>.d/` per failed scenario.

**Seeds** (comma-separated, `all` = every one) build a known library through the app's own import paths, in English:

| Seed | Gives |
|---|---|
| `songs` | *Amazing Grace* (3 verses), *Doxology* (1), *Lantern Road* (verse and chorus) |
| `bible` | The translation *QAV*: Genesis 1:1, Psalms 23:1–2, John 3:16–17 |
| `inbox` | `songs`, and an inbox folder with *Amazing Grace* (a fourth verse), *Newcomer* and an empty file; not in `all` |
| `auto_inbox` | An inbox folder whose files come by themselves, with *Waiting* there since before; not in `all` |
| `service` | The open service *QA Service*: 1 *Amazing Grace*, 2 *Bilingual Hymn* (with a translation), 3 *Welcome* (custom, 2 slides), 4 *QA Picture* (an image), under two headers |
| `window` | The output is an ordinary window titled *QA Output*, so `output` opens one without a second display |
| `display` | The output follows a display, titled *QA Output*: on the only display a 960×540 window |
| `video` | A looping test clip (needs `ffmpeg`) as the song theme's background; not in `all` |
| `short_video` | `video` with a half-second clip; not in `all` |
| `away_video` | `video` with its file missing: it is `away.mp4` in the scratch folder; not in `all` |
| `yellow` | A still yellow video (needs `ffmpeg`) under dark words; not in `all` |
| `colours` | Still videos (need `ffmpeg`), blue behind songs and green behind Bible passages; not in `all` |
| `photos` | Five themes, each with a 12-megapixel picture of one colour as its background (*Red photo*…); not in `all` |
| `cut_photos` | `photos` with smaller pictures and *Cut* between slides; not in `all` |
| `away_photo` | A red picture as the song theme's background, its file missing: it is `away.png` in the scratch folder; not in `all` |
| `gif` | A theme *GIF* with a moving 1280×720 GIF (needs `ffmpeg`) as its background; not in `all` |
| `zoom` | The song theme's slides come in with Zoom; not in `all` |
| `long_service` | 15 songs of four verses, *Long 00* to *Long 14*, no two lines alike; not in `all` |
| `lobby` | Two capture windows in one place: *QA Second* (Full look), then *QA Output* over it with a look that shows no media; not in `all` |
| `pair` | Two capture windows in one place: *QA Second*, then *QA Output* over it, both with the Full look; not in `all` |
| `stream` | One output window, *QA Output*, with a look that draws songs in *Lower third* and passages in *Light*, in at most two lines; not in `all` |
| `grid` | Slides as a grid of thumbnails (`slide_view`); not in `all` |
| `long_slides` | No limit on a song slide's lines (`max_lines` 0; else 4); not in `all` |
| `logo` | A logo theme, so `logo` has something to show |
| `ticker` | Audience messages scroll as a ticker; not in `all` |
| `overlay` | A corner overlay image, so `overlay` has something to show |
| `old_library` | The library as 0.2.0 left it (schema 2), with one song and a media file; not in `all` |
| `remote` | The phone and screen server on (port automatic) with the PIN *123456*; not in `all`, as it listens on the network |
| `words` | With `remote`: the switch for the words on people's phones is on; not in `all` |

## State worth knowing

`live_ix` and `text` (the live slide; the audience sees it unless `black`, `cleared`, `logo` or `test_pattern` says otherwise), `cue_ix` (what `next` shows first), `item_title`/`item`/`slides` (the loaded item), `editor` (the editor open), `live_item`, `caption` (a passage's reference), `second_text`, `black`, `cleared`, `locked`, `message`, `media`, `tab`, `outputs_open`, `stage_open`, `settings_open`, `key_window`, `bad`/`last_bad`. The whole table: [src/qa.rs](../../../src/qa.rs). `send` hides `seq` and the counters (`output_renders`, `transition_*`, `renders`, `key_*`); `state` shows them. `quiet/<ms>` stops the channel for that long, for a measurement of the idle app; `edit/<n>` opens a service item's editor (*Edit* in its row's menu): type, then `key/secondary-s`; `inbox/<file name>` imports that file of the Inbox menu (`inbox` lists them); `lines/<n>/<lines>` is *Lines per slide* in a song item's row menu; `header/<add or restart>` presses that button of the slide header; `stage_menu/<layout, text, next, language or transpose>/<value>` is that choice in the Stage menu; `general/<appearance, backdrop, tone, blur, text_size, language, add or remove>/<value>` is that choice in Settings → General, with Settings open (`add` takes a picture's path; wait for `window_settled`); `theme_background/<colour, image, own, picture or file>` is that choice in the theme editor's *Background* tab (an included picture by its key; `theme_pictures` and `theme_picture_chosen` say what it offers); `theme_long_lines/<one_row, automatic or big>` is that choice of *Long lines* in its *Text* tab; `service/<name>` opens another service and `second_bible/<name>` picks the second translation; `slow_search/<ms>` holds the answers of the song search and of the search for the closest verses that long, so a step can act while one runs. `hear/<text>` is what the speech recognizer has heard so far (send the whole grown text each time); `heard` is the Listen tab's queue. `auto_backup` runs the automatic backup check, which a driven app never makes by itself.

## What has no command

- `key/<keystrokes>` presses keys in the key window: `key/secondary-k` (the palette; `secondary-` is ⌘ or Ctrl), `key/enter`, `key/escape`; `hold/<keystroke>` presses one without letting it go. Bindings: `bind_keys` in [src/operator/mod.rs](../../../src/operator/mod.rs) and its neighbours.
- `type/<text>` types into the focused field, or as the slide keys when none is (`type/c` chorus, `type/2` verse 2, `type/.` Black, `type/l` logo).
- `action/<name>` dispatches a GPUI action: `action/operator::ToggleStage`, `action/settings::ShowSettings`. `app.py actions [TEXT]` lists every name (`actions pattern` finds `operator::ShowTestPattern`). The URL commands (`next`, `clearall`, `overlay`, `song/…`) are `UrlCommand` in [src/command_url.rs](../../../src/command_url.rs).
- `click/<left or right>/<x>/<y>` moves the pointer there and clicks, in points from the key window's top left (a `shot`'s pixels), without touching the computer's own. `double_click/<x>/<y>` is two, as Windows counts them over a title bar; `press_left` then says whether the app left the second press to the system, which on Windows zooms the window.
- `resize/<width>/<height>` makes the key window's content that large (the smallest: 980×600 for the operator, 820×560 for Settings), so a click has a known place and a layout can be looked at in its tightest. It also draws a covered window once.
- `window/settings` (or `output`, `stage`, `operator`) picks the window these go to; it is bad when that window isn't open.
- `delete_song/<title>` opens a song row's *Delete…* question (`key/enter` deletes); `restore_song/<title>` is *Undo* and Settings' *Restore*. `song_themes/<theme>` asks to give every listed song that theme (none named: the default).
- `video_times/<name>` opens *Start and end…* for that video in the Media tab, its first field focused: `type/0:12`, `key/tab`, `type/1:05`, `key/enter`; `media_details` has each row's words.
- `deck_converter/<none, ok, fail, slow, powerpoint or real>` stands in for PowerPoint and LibreOffice, which a driven app never starts but with `real`: none is there at launch, `slow` goes on until another line changes it. `adding` is what the foot of the library panel says, `adding_waiting` the files behind it; what was made shows in `media_details`. Never press *Get LibreOffice*: it opens the user's browser.
- `replace_file/<name>/<absolute path>` is *Replace file…* on that PDF in the Media tab, with the file picked.
- `check_service` opens *Check service…*; the state's `check` then holds its lines, the room's first.
- `replace/<row>` is *Replace with…* on that row of the open service, headers counted: `type/` and `key/enter` pick.
- `intel_notice/launch` is a launch of the Intel version on a Mac with Apple silicon, whichever build runs: its notice comes if it is time for it (state `intel_notice`). `intel_notice/ok` is its button.
- `add_passages` is *Add to service* in the notice after sermon notes are saved.
- `usage/<from>/<to>/<all or services>/<absolute path>` saves the song usage report of those days, without its dialog and save panel.
- `restore/<absolute path>` stands in for the file picker of *Restore…* in Settings, or of *Restore from backup…* on the screen of a library that doesn't open (`startup_restore` isn't null there, and few other lines work); `app.follow_restart(*DO_IT)` confirms and follows the app into its new process.
- `print/<run, lyrics, song, index or guide>/<absolute path>` writes that PDF, without the Print dialog.
- A dialog is driven by its keys: `key/secondary-j`, `type/the message`, `key/enter` shows an audience message; `message/hide` hides it.

## Screenshots

State answers "what is live, cued, open"; a picture costs far more tokens. Take one only for what state can't say: layout, a theme's look, whether text fits, what a dialog shows. `shot` needs Screen Recording permission for the terminal or agent app (it says so in one line when missing).

The app does not ask to come forward, so on macOS it starts **behind** your windows and on Windows its windows open **on top of** yours without taking the keyboard; on Linux (Hyprland), GPUI's backend ignores `focus: false` so a new window takes the keyboard anyway. On Windows a covered or unfocused window is still drawn and `shot` shows it as it is, cut to its visible frame. macOS stops drawing a window that another app's window covers: output and stage windows still drew when tried, the operator and Settings windows did not, and `shot` then warns that the picture may be stale. For those, `start --front` (the app comes to the front once, at launch, and takes the keyboard): nothing can bring it forward later. Scenarios and measurements that come to the front take turns across checkouts (`take_turn` in `app.py`, not on Windows): two such apps cover and redraw each other, which fails `video_*` and `cued_unseen`. Your own clicks still can. On Windows `--front` brought a debug build forward; Windows refused a release build started from a terminal, which stayed behind it.

## Read a FAIL line

`song_slides: step \`last\`: live_ix: expected 2, is 0; scratch …; log …` means: scenario `s_song_slides` in [app.py](app.py) sent the line `last` and the state then had `live_ix` 0. Read that function for the steps before it, then the command's arm in `Operator::run_command` ([commands.rs](../../../src/operator/commands.rs)) or the key's binding. `at the end:` means the app's exit code or a new `errors.log` line. The scratch folder is kept: `state.json`, `app.log` and `errors.log` are in it. Rerun one with `e2e --only song_slides`.

## Add a scenario

In [app.py](app.py), beside the other `s_` functions (search `SCENARIOS =`): write `def s_<name>(t: Run)` with a one-line docstring; every `s_` function is a scenario. A setting or file that must exist before the app starts (an overlay image, a logo theme) is a seed: add it to `SEEDS` as the existing ones are, and to the table above. `t.start('songs,window')` gives a fresh app; `t.do('line', …, wait={…}, field=value, …)` sends, waits and asserts the fields; `t.expect(field=value)` asserts without sending; `t.check(ok, 'what is wrong')` for anything else; `t.expected_log = ['piece of the line']` for an `errors.log` line the scenario causes on purpose (any other new line fails it). Assert after every step, on state only. The runner stops the app and checks exit code 0. Run it alone with `e2e --only <name>`. Others run beside it, so mark it `@alone` when its app comes to the front (without the mark it fails and says so), when it measures motion or time, or when it reads the desktop or a folder every app shares.

A new URL command needs a scenario: `qa::tests::every_url_command_has_an_e2e_scenario` reads the lines each `t.do(…)` sends (its leading string arguments) in the `s_` functions, runs them through the channel's parser, and fails until one is that `UrlCommand`; a call with `allow_bad=True` doesn't count. A command the channel can't drive goes in its `UNDRIVEN` list with the reason (`captions`: the microphone and the bundled app), and comes out once a scenario sends it.

## Traps

- **What a command only starts** (a window opening, an import) is not in the state that carries its `seq`: use `--wait` / `wait=`.
- A name that finds nothing (`song/No Such Song`, `item/9`) is not bad: the app warns and writes an `errors.log` line, which `stop` reports as a failure.
- `send` exits 2 on a bad line but the app has already counted it and gone on; lines after it in the same `send` ran.
- Each `send` is a new process (about 80 ms): put the lines of one step in one `send`. zsh does not split `$A`: use the function above.
- `song/` and `bible/` are URL commands: `%`, `?` and `#` in a title must be percent-encoded. `import/` takes the rest of the line as an absolute path, spaces included (`import/C:\Songs\My Song.txt` on Windows).
- Keys go to `key_window`. After Settings closes it is the operator again; while Settings is open, send `window/settings` before its keys.
- With `--library` the copy keeps its own language, so window titles differ: `shot --title`. It also keeps its outputs, so `output` covers the real displays they name (add `--seed window`), and its inbox folder, which the app only reads.
- The first launch a driver process makes takes about 1.5 s on macOS, later ones 0.2 s.
- `state.json` appears at the operator window's first frame. A window that is never drawn (no display, a locked screen) never reports ready: `start` times out after 30 s and names `app.log`.
- On Windows a running `worship-badi.exe` is locked: `stop` every session before a build.
- Output is UTF-8. Windows PowerShell reads what it captures (a variable, a pipe) in the console's code page: run `[Console]::OutputEncoding = [Text.Encoding]::UTF8` first, or `ñ` and `…` arrive as `├▒`. Printed to the console, and in Git Bash, it is right.

## Gaps: what the channel cannot reach or see

- **Drags,** and clicks on what moves: `click/` needs a place in the window (1280×800 at launch; `resize/` sets it), so use it only for what has no key, near the top left. A service comes from a generated `.wbservice` package (`seed_service`); media reaches the output only as a service item, a song's backing track only with a package.
- **No state for:** which dialog is open (`dialog` and `settings_dialog` say that one is) or the palette, a notification's text, how many services exist, the song editor's fields, the cued slide's text, what the stage display shows but the slide lit in *Whole song* (`stage_song`), what is heard (the volume and the background audio are there).
- **Pixels.** Few scenarios assert on drawing: `whole_letters` that a large letter is not cut off, and the `video_*` ones that a video moves (`playing`, `smooth`), and on Windows every pixel of the output (`print_window`) and every picture the desktop shows (`film`). Elsewhere `output_renders` only says the output drew.
- **System panels and devices:** file pickers, Preview, the microphone and captions (bundled app only; `hear/` stands in for what the Sermon Listener heard), a real second display, unplugging one.

## OS traps

**Windows**

- A VM without a GPU draws about 4 frames a second (GPUI draws on the compositor's tick), so `measure`'s transition numbers there describe the machine: compare them only with its own records.
- A driven app opens its windows without taking the keyboard (`qa::behind`); a window opened some other way must do the same, or it takes the keyboard from the user's window.
- A fixed sleep is too short for background work: a debug build took up to 2 s to make a video's still. Wait for the result (its file, a state field), then for the view to go quiet (`settled_renders`), as `s_video_stills` does.
- `usage` starts PowerShell (about 1 s a call), so `measure`'s idle windows run about 1 s long; the CPU time it reads steps in 1/64 s, and there is no wake-up count.

**Linux**

- `shot` finds windows by Hyprland's geometry and captures them with `grim` (X11: ImageMagick `import` by window id). On a VM without a Vulkan driver the pictures are blank: see [building on Linux](../../../docs/development.md#building-on-linux).

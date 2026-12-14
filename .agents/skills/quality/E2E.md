# End to end: driving the real app

Read when: trying a change in the running app, adding a scenario, reading a `FAIL` line of `QA e2e`, or running this on Windows or Linux for the first time. The driver is [app.py](app.py); the protocol it speaks (commands in, state out, the seq rule, every state field) is the comment at the top of [src/qa.rs](../../../src/qa.rs). Verified on macOS only.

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
| `e2e [--only NAME…] [--release] [--keep] [--json]` | The scripted suite (names separated by spaces or commas). Ends `QA e2e: PASS 20/20 in 14s`; exit 0, 1 (a scenario failed), 2 (could not run) |
| `measure [--json]` | Release build: startup, idle CPU, memory and draws, transition pacing, binary size |
| `selftest` | The driver's own logic, no app, under 2 s |

Every command but the last three takes `--session NAME`, so several apps can run at once. The suites print paths from the checkout root. Everything lives in `target/qa/app/`: `session-NAME.json`, the scratch folder `session-NAME.d/` (`library.db`, `media/`, `app.log`, `commands.txt`, `state.json`, `errors.log`), `shots/` (kept after `stop`), `e2e.log`, `measure.log`, a kept `e2e-<scenario>.d/` per failed scenario.

**Seeds** (comma-separated, `all` = every one) build a known library through the app's own import paths, in English:

| Seed | Gives |
|---|---|
| `songs` | *Amazing Grace* (3 verses), *Doxology* (1), *Lantern Road* (verse and chorus) |
| `bible` | The translation *QAV*: Genesis 1:1, Psalms 23:1–2, John 3:16–17 |
| `service` | The open service *QA Service*: 1 *Amazing Grace*, 2 *Bilingual Hymn* (with a translation), 3 *Welcome* (custom, 2 slides), 4 *QA Picture* (an image), under two headers |
| `window` | The output is an ordinary window titled *QA Output*, so `output` opens one without a second display |
| `logo` | A logo theme, so `logo` has something to show |
| `overlay` | A corner overlay image, so `overlay` has something to show |
| `remote` | The phone and screen server on (port automatic) with the PIN *123456*; not in `all`, as it listens on the network |

## State worth knowing

`live_ix` and `text` (the live slide; the audience sees it unless `black`, `cleared`, `logo` or `test_pattern` says otherwise), `cue_ix` (what `next` shows first), `item_title`/`item`/`slides` (the loaded item), `live_item`, `caption` (a passage's reference), `second_text`, `black`, `cleared`, `locked`, `message`, `media`, `tab`, `outputs_open`, `stage_open`, `settings_open`, `key_window`, `bad`/`last_bad`. The whole table: [src/qa.rs](../../../src/qa.rs). `send` hides `seq` and the frame counters (`output_renders`, `transition_*`); `state` shows them.

## What has no command

- `key/<keystrokes>` presses keys in the key window: `key/secondary-k` (the palette; `secondary-` is ⌘ or Ctrl), `key/enter`, `key/escape`. Bindings: `bind_keys` in [src/operator/mod.rs](../../../src/operator/mod.rs) and its neighbours.
- `type/<text>` types into the focused field, or as the slide keys when none is (`type/c` chorus, `type/2` verse 2, `type/.` Black, `type/l` logo).
- `action/<name>` dispatches a GPUI action: `action/operator::ToggleStage`, `action/settings::ShowSettings`. `app.py actions [TEXT]` lists every name (`actions pattern` finds `operator::ShowTestPattern`). The URL commands (`next`, `clearall`, `overlay`, `song/…`) are `UrlCommand` in [src/command_url.rs](../../../src/command_url.rs).
- `window/settings` (or `output`, `stage`, `operator`) picks the window the three above go to; it is bad when that window isn't open.
- A dialog is driven by its keys: `key/secondary-j`, `type/the message`, `key/enter` shows an audience message; `message/hide` hides it.

## Screenshots

State answers "what is live, cued, open"; a picture costs far more tokens. Take one only for what state can't say: layout, a theme's look, whether text fits, what a dialog shows. `shot` needs Screen Recording permission for the terminal or agent app (it says so in one line when missing).

The app does not ask to come forward: on macOS it starts **behind** your user's windows and never takes their keyboard (untried on Windows and Linux, where the desktop may hand a new window the keyboard anyway). macOS stops drawing a window that another app's window covers: output and stage windows still drew when tried, the operator and Settings windows did not, and `shot` then warns that the picture may be stale. For those, `start --front` (the app comes to the front once, at launch, and takes the keyboard): nothing can bring it forward later.

## Read a FAIL line

`song_slides: step \`last\`: live_ix: expected 2, is 0; scratch …; log …` means: scenario `s_song_slides` in [app.py](app.py) sent the line `last` and the state then had `live_ix` 0. Read that function for the steps before it, then the command's arm in `Operator::run_command` ([commands.rs](../../../src/operator/commands.rs)) or the key's binding. `at the end:` means the app's exit code or a new `errors.log` line. The scratch folder is kept: `state.json`, `app.log` and `errors.log` are in it. Rerun one with `e2e --only song_slides`.

## Add a scenario

In [app.py](app.py), beside the other `s_` functions (search `SCENARIOS =`): write `def s_<name>(t: Run)` with a one-line docstring and add it to `SCENARIOS`. A setting or file that must exist before the app starts (an overlay image, a logo theme) is a seed: add it to `SEEDS` as the existing ones are, and to the table above. `t.start('songs,window')` gives a fresh app; `t.do('line', …, wait={…}, field=value, …)` sends, waits and asserts the fields; `t.expect(field=value)` asserts without sending; `t.check(ok, 'what is wrong')` for anything else; `t.expected_log = ['piece of the line']` for an `errors.log` line the scenario causes on purpose (any other new line fails it). Assert after every step, on state only. The runner stops the app and checks exit code 0. Run it alone with `e2e --only <name>`.

A new URL command needs a scenario: `qa::tests::every_url_command_has_an_e2e_scenario` reads the lines each `t.do(…)` sends (its leading string arguments) in the functions `SCENARIOS` lists, runs them through the channel's parser, and fails until one is that `UrlCommand`; a call with `allow_bad=True` doesn't count. A command the channel can't drive goes in its `UNDRIVEN` list with the reason (`captions`: the microphone and the bundled app), and comes out once a scenario sends it.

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

## Gaps: what the channel cannot reach or see

- **Clicks and drags.** Adding a song to a service, reordering, right-click menus, the Media and Listen tabs (no key), picking a display, the theme editor, drag and drop. A service comes from a generated `.wbservice` package (`seed_service`); media reaches the output only as a service item.
- **No state for:** which dialog or the palette is open, a notification's text, how many services or media files exist, the song editor's fields, the cued slide's text, what the stage display shows, video and audio playback.
- **Pixels.** Nothing asserts on drawing; `output_renders` only says the output drew.
- **System panels and devices:** file pickers, Print, the Sermon Listener and captions (microphone, bundled app only), a real second display, unplugging one.

## Unverified: Windows and Linux

The driver is written for all three but has only run on macOS. On first use there, check in this order and fix [app.py](app.py)'s per-OS functions (`detached`, `alive`, `born`, `kill`, `usage`, `windows`, `capture`):

1. `selftest` passes.
2. `start` returns and the app is still running afterwards (`detached`); on Windows no console window appears.
3. `send next`, `send key/secondary-k` (Ctrl there), `import/` with a native path, `stop`: exit code 0 is reported (the supervisor's `exit_code` file) and the scratch folder is gone. `start` again at once works (Windows: nothing may still hold the folder).
4. Whether a new window takes the keyboard anyway: the app skips only its own requests (coming forward at launch; on Linux, taking the focus back after an output window opens).
5. `shot` for each window. Windows: `PrintWindow` may return black for a GPU-drawn window. Windows on a scaled display: the picture has the window's real pixels. Linux: `grim` copies the screen, so the window must be visible (a Hyprland session), else ImageMagick `import` by window id (X11).
6. `e2e`, then `measure`: `usage` reads `/proc` on Linux and `Get-Process` on Windows; the background-draw behaviour and the 30 FPS pacing below are macOS observations.

`measure`'s transition numbers come from a background app: GPUI draws it at 30 FPS (13 draws in 400 ms, longest gap 33 ms), steadily enough to compare; a foreground app on a 120 Hz display draws about 48.

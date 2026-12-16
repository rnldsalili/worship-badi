---
name: quality
description: >
  Run Worship Badi's quality gates, benchmarks and end-to-end tests in the real app, and compare the numbers
  with this machine's earlier runs. Use when asked to check quality, run the gates (tests, clippy, docs check),
  benchmark or measure performance, run the end-to-end (e2e) tests, start or drive the app to try a change in
  it, compare with earlier runs, find out whether a change slowed something down or find a regression, and
  before handing off any change.
---

# Quality

`qa.py` runs the gates, the benchmarks and the end-to-end scenarios, keeps the full logs in `target/qa/` and prints a few lines that end in one verdict line. The gates it runs are the ones [AGENTS.md](../../../AGENTS.md#verification) requires; test layers and the video test's needs: [development](../../../docs/agents/development.md#tests). Run it from anywhere inside the checkout (`python -I` on Windows, which has no `python3`):

```bash
python3 -I .agents/skills/quality/qa.py check
```

## Commands

| Command | Does |
|---|---|
| `check [--only test,clippy,docs,static]` | `cargo test`; `cargo clippy --all-targets -- -D warnings`; the docs check; static metrics: HTTP/TLS crates built for each target (a gate), counts of `unsafe`, `.unwrap()`, `.expect(`, `shortcut:`, duplicate crates and files without tests |
| `bench [--only perf,app]` | `perf`: the `perf_` benchmarks in [src/perf.rs](../../../src/perf.rs) on a generated 3,000-song, 31,102-verse library (about 30 s after a release test build of 1–2 min). `app`: the release app's startup (empty and 3,000 songs), idle CPU and wake-ups, key-to-output latency, renders per view, frame pacing, CPU with a video background and binary size; each number's meaning: [METRICS.md](METRICS.md) (about 2.5 min after a release build; three of its launches take the keyboard on macOS/Windows, and every launch does on Linux/Hyprland) |
| `e2e [--only SCENARIO,…]` | The scripted scenarios in the real app on scratch libraries (about 20 s; windows open behind yours on macOS and on top without taking focus on Windows; on Linux/Hyprland a new window takes the keyboard) |
| `compare [REF_A [REF_B]]` | No refs: the last local run of each suite against this machine's baseline. Refs: a commit (sha, branch, `HEAD~3`) or `-1`, `-2` (nth-last record); one ref is compared with the last local run |
| `history METRIC [-n N]` | The last N recorded values of one metric on this machine, with each change |
| `selftest` | The tool's own tests (no cargo, under 2 s) |

Flags: `--json` prints one JSON object and nothing else; `--record` (check, bench, e2e) appends the run to the records (refused with `--only`: a record is a whole suite); `--strict` makes a regression fail the run.

To try a change in the running app yourself (start it, send commands, read what changed, take a screenshot), to read an e2e `FAIL` line or to add a scenario: [E2E.md](E2E.md). Which suite: `check` before every handoff; `e2e` when behavior an operator sees changed, and a new feature adds its scenario ([E2E.md](E2E.md#add-a-scenario)); `bench` when the change could cost time, memory or size: `bench --only perf` for logic (parsing, queries, import, backup), `--only app` for startup, windows and drawing.

## Read the verdict

The last line is the answer: `QA check: PASS (regressions 0, improved 2) in 40s`, `QA check: FAIL test, clippy (…)`, `QA bench: no benchmarks found`. Exit 0 pass; 1 a gate failed (or a regression under `--strict`); 2 the tool could not run (no cargo, not a checkout, `--record` refused).

- `video SKIP` is not a pass: the video test needs `ffmpeg` (on Linux also GStreamer). Say so in the handoff.
- `network FAIL`: an HTTP/TLS crate is now built into the app, against the privacy rule. The printed `cargo tree … -i` command shows who pulls it in; remove the dependency.
- Regressions are reported but fail the run only under `--strict`.
- `busy machine during …`: that benchmark group's calibration ran over 5% slower than its baseline, so its timings were not judged and the run can't be recorded. Rerun when nothing else is building or running.

## On a gate failure

Act on the printed lines (failing test with its assertion, `lint file:line`, docs error). For more, read the log path it names (`target/qa/check-<step>.log`). Fix, then rerun only that step, e.g. `check --only clippy`, and finish with a full `check`.

## On a regression

1. A flagged benchmark was already run up to 3 times with each fastest time kept (`perf run 3 times`), so it is rarely noise unless the baseline is `thin` or other builds are running. An `app_` measurement is not repeated: rerun `bench --only app` once.
2. A benchmark's name is a string in [src/perf.rs](../../../src/perf.rs): find it there to see which function it times. `history <metric>` shows when it moved (its last line is your unrecorded run).
3. Find the change (check out the suspect commits, `bench` each, read the flagged line) or report the metric, its history and the commit range.

Counts (`unsafe`, unwrap, expect, `shortcut:`, duplicate crates, untested files) regress on any increase: remove what you added, or state why it is needed in the handoff.

## Recording

- A record is one JSON line in `records/<machine-id>.jsonl` beside this file, committed to git. The baseline is the per-metric median of the last 5 records of that suite on this machine.
- `--record` works only on a clean tree apart from the records (a number from uncommitted code can't be reproduced). Commit first, run with `--record`, then commit the records file alone. A run with a failed gate or a busy machine is not recorded (`not recorded: …`).
- Record when asked, on a machine's first run, and after a change that moves a metric on purpose. Without `--record` a run writes only `target/qa/` (the logs and `last-<suite>.json`) and still compares.

## A new machine or OS

- Needs cargo (rustup installs the pinned toolchain), Python 3.9 or later, `ffmpeg` for the video test, on Windows the Visual Studio Build Tools ([building on Windows](../../../docs/agents/development.md#building-on-windows)), and on Linux the build libraries and GStreamer ([building on Linux](../../../docs/agents/development.md#building-on-linux)).
- The first run says `baseline: none yet`; run `check --record` (and `bench --record`) on a clean tree and commit the file.
- The machine id is `<os>-<arch>-<6 hex>`, the hex a hash of the host name. Numbers from different machines are never compared. A record holds no host name, user name or path.
- `network` names targets cargo can't resolve offline; `cargo fetch` fetches them.

Tolerances (a benchmark's fastest iteration over 15% and 50 µs slower; sizes 2%; each app measurement its own) and which metric is which kind are the `TOLERANCE` and `CATALOG` tables at the top of `qa.py`. Renaming a benchmark, or changing the data it generates, starts its history over.

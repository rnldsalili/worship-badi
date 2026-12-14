---
name: quality
description: >
  Run Worship Badi's quality gates and benchmarks and compare the numbers with this machine's earlier runs.
  Use when asked to check quality, run the gates (tests, clippy, docs check), benchmark or measure
  performance, compare with earlier runs, find out whether a change slowed something down or find a
  regression, and before handing off any change.
---

# Quality

`qa.py` runs the gates and the benchmarks, keeps the full logs in `target/qa/` and prints a few lines that end in one verdict line. The gates it runs are the ones [AGENTS.md](../../../AGENTS.md#verification) requires; test layers and the video test's needs: [development](../../../docs/agents/development.md#tests). Run it from anywhere inside the checkout (`python -I` on Windows, which has no `python3`):

```bash
python3 -I .agents/skills/quality/qa.py check
```

## Commands

| Command | Does |
|---|---|
| `check [--only test,clippy,docs,static]` | `cargo test`; `cargo clippy --all-targets -- -D warnings`; the docs check; static metrics: HTTP/TLS crates built for each target (a gate), counts of `unsafe`, `.unwrap()`, `.expect(`, `shortcut:`, duplicate crates and files without tests |
| `bench` | The `perf_` benchmarks (`cargo test --release`, their `PERF {…}` lines) and the release binary's size when it is newer than the sources |
| `compare [REF_A [REF_B]]` | No refs: the last local run of each suite against this machine's baseline. Refs: a commit (sha, branch, `HEAD~3`) or `-1`, `-2` (nth-last record); one ref is compared with the last local run |
| `history METRIC [-n N]` | The last N recorded values of one metric on this machine, with each change |
| `selftest` | The tool's own tests (no cargo, under 2 s) |

Flags: `--json` prints one JSON object and nothing else; `--record` (check, bench) appends the run to the records; `--strict` makes a regression fail the run.

## Read the verdict

The last line is the answer: `QA check: PASS (regressions 0, improved 2) in 40s`, `QA check: FAIL test, clippy (…)`, `QA bench: no benchmarks found`. Exit 0 pass; 1 a gate failed (or a regression under `--strict`); 2 the tool could not run (no cargo, not a checkout, `--record` refused).

- `video SKIP` is not a pass: the video test needs `ffmpeg` (on Linux also GStreamer). Say so in the handoff.
- `network FAIL`: an HTTP/TLS crate is now built into the app, against the privacy rule. The printed `cargo tree … -i` command shows who pulls it in; remove the dependency.
- Regressions are reported but fail the run only under `--strict`.

## On a gate failure

Act on the printed lines (failing test with its assertion, `lint file:line`, docs error). For more, read the log path it names (`target/qa/check-<step>.log`). Fix, then rerun only that step, e.g. `check --only clippy`, and finish with a full `check`.

## On a regression

1. Rerun once: benchmark numbers are noisy.
2. Still flagged: `history <metric>` shows when it moved.
3. Find the change (check out the suspect commits, `bench` each, read the flagged line) or report the metric, its history and the commit range.

Counts (`unsafe`, unwrap, expect, `shortcut:`, duplicate crates, untested files) regress on any increase: remove what you added, or state why it is needed in the handoff.

## Recording

- A record is one JSON line in `records/<machine-id>.jsonl` beside this file, committed to git. The baseline is the per-metric median of the last 5 records of that suite on this machine.
- `--record` works only on a clean tree apart from the records (a number from uncommitted code can't be reproduced). Commit first, run with `--record`, then commit the records file alone.
- Record when asked, on a machine's first run, and after a change that moves a metric on purpose. Without `--record` a run writes only `target/qa/` (the logs and `last-<suite>.json`) and still compares.

## A new machine or OS

- Needs cargo (rustup installs the pinned toolchain), Python 3.9 or later, `ffmpeg` for the video test, and on Linux the build libraries and GStreamer ([building on Linux](../../../docs/agents/development.md#building-on-linux)).
- The first run says `baseline: none yet`; run `check --record` (and `bench --record`) on a clean tree and commit the file.
- The machine id is `<os>-<arch>-<6 hex>`, the hex a hash of the host name. Numbers from different machines are never compared. A record holds no host name, user name or path.
- `network` names targets cargo can't resolve offline; `cargo fetch` fetches them.

Tolerances (20% and 50 µs for times, 2% for sizes) and which metric is which kind are the `TOLERANCE` and `CATALOG` tables at the top of `qa.py`.

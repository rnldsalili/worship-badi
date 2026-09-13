# Manual verification

## Implemented milestone evidence

See [L01 setup, failure harness, and recorded checks](l01-verification.md). Also see [L02 historical song verification](l02-verification.md) and [current E01 checks](editor-refinement-verification.md). Presentation/media regressions do not apply until those features exist.

For current layout checks, see [compact workspace verification](compact-workspace-verification.md).

## Status vocabulary

Not started: no implementation. Ready for verification: implementer reports checks and supplies build/run steps. Passed: expected results observed. Failed: an expected result was not observed. Not run: hardware, environment or time unavailable. Never turn Not run into Passed.

## Repeatable setup

Every runnable task must document its exact Bun command and packaged launch steps. Use a disposable test library/profile, never a volunteer's actual service library. The application must support a development/test profile override before any destructive recovery tests are introduced.

Record commit/build identifier, OS, CPU, memory, Electron version, app mode (development or packaged), display resolution/refresh rate, and test asset identifiers. Disconnect networking for offline checks. Keep a known multi-slide sample song and a redistributable local video fixture. Bible tasks must supply synthetic Zefania fixtures so tests need no downloaded translation or external account.

## Evidence template

```text
Task:
Build/commit:
Date and tester:
Machine/OS:
Profile and fixtures:
Check | Expected | Observed | Passed/Failed/Not run
Automated checks and outputs:
Screenshots/logs where useful:
Known limitations and follow-up:
```

## Cross-cutting regression checks

After every task affecting output: publish a sequence, advance, blackout, navigate while black, Resume, edit source, and confirm live content stays captured. Verify text-entry keystrokes do not advance output. Confirm stale async work cannot undo blackout.

After every storage task: restart, inspect saved content, exercise a failed write in a disposable profile, and confirm the UI does not falsely show Saved. After every packaging change: load native SQLite in the packaged app, restart it, and play packaged/local media.

## Hardware and long-session checks

Physical display checks: chosen external display, unplug/replug, display rearrangement, resolution change, sleep/wake, and projector behavior. Simulated events do not replace these checks.

Measure CPU, per-process memory, cue acknowledgement latency and dropped frames during a two-hour 1080p video session with periodic editing and searching. Report first/last samples and memory trend after warm-up. Initial target: p95 cue acknowledgement below 100 ms; this is a target, not a measured result. Record any freeze, crash, unexpected unblackout or slide mutation as failure. Report sustained memory growth for investigation rather than inventing an unsupported memory budget.

macOS ARM64 packaged behavior is the first qualification target. Windows CI build/native-load checks provide early portability evidence; Windows display/media qualification requires a Windows machine. Signing/notarization and distribution are later work, not implied by a locally launched package.

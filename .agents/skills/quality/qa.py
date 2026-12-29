#!/usr/bin/env python3
"""Worship Badi's quality gates, static health metrics and benchmarks, compared with this machine's earlier runs.

Usage (from any directory inside the checkout; `python -I` on Windows):
    python3 -I .agents/skills/quality/qa.py check [--only test,clippy,static] [--full] [--record] [--strict] [--json]
    python3 -I .agents/skills/quality/qa.py bench [--only perf,app] [--record] [--strict] [--json]
    python3 -I .agents/skills/quality/qa.py e2e [--only SCENARIO,...] [--jobs N] [--record] [--strict] [--json]
    python3 -I .agents/skills/quality/qa.py compare [REF_A [REF_B]] [--strict] [--json]
    python3 -I .agents/skills/quality/qa.py history METRIC [-n N] [--json]
    python3 -I .agents/skills/quality/qa.py selftest [--json]

Exit: 0 pass, 1 a gate failed (or a regression with --strict), 2 the tool could not run.
Full logs and the last run of each suite: target/qa/. Records (committed): records/<machine-id>.jsonl beside this file.
"""

from __future__ import annotations

import argparse
import difflib
import fnmatch
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
RECORDS = HERE / 'records'
RECORDS_REL = '.agents/skills/quality/records/'
SAMPLES = HERE / 'samples'
TARGET = ROOT / os.environ.get('CARGO_TARGET_DIR', 'target')  # an absolute CARGO_TARGET_DIR replaces ROOT
QA_DIR = TARGET / 'qa'
ENV = dict(os.environ, CARGO_TERM_COLOR='never')
SCHEMA = 1
BASELINE_RECORDS = 5
PERF_RUNS = 3  # a flagged or busy benchmark run is repeated up to this many times in all, keeping each fastest time

TOLERANCE = {
    'time_rel': 0.15,  # a benchmark regressed/improved by more than 15% ...
    'time_floor_us': 50.0,  # ... and by more than 50 µs
    # Which PERF statistic is compared. Measured on a loaded machine, 6 runs: mins spread under 5%, medians up to 14%.
    'time_stat': 'min',
    'busy_rel': 0.05,  # a perf_ test whose calibration is this much slower than its baseline ran on a busy machine
    'size_rel': 0.02,  # a size regressed/improved by more than 2%
}
# Metric name (exact, or a prefix ending in '.' or '_') -> kind; anything else is 'info' (shown, never flagged).
# A number as the kind is that metric's own relative tolerance (measured spreads: app.py's worker, 6 runs).
# Other PERF metrics take their kind from their unit: TIME_UNITS -> 'time', SIZE_UNITS -> 'size'.
CALIBRATION = 'calibration_'  # src/perf.rs prints calibration_<test> first in each test: no app code, only the machine
CATALOG = {
    CALIBRATION: 'info',
    'package_write': 'info',  # mostly one fsync: it measures the drive (19% spread), backup_zip_3000 covers the code
    'app_binary_bytes': 'size',
    'app_startup_ms': 0.20,
    'app_startup_wall_ms': 0.15,
    'app_idle_memory_mb': 0.05,
    'app_service_memory_mb': 0.10,
    'app_idle_output_draws': 'ratchet',  # an idle output asks for no frames: more is a redraw loop
    'app_first_frame_ms': 0.20,
    'app_startup_3000_ms': 0.20,
    'app_first_frame_3000_ms': 0.20,
    'app_capture_transition_ms': 0.05,
    'app_capture_transition_max_gap_ms': 0.30,  # a dropped frame doubles it
    # Spreads below: two runs on a busy M-series MacBook.
    'app_idle_capture_cpu_pct': 0.30,
    'app_idle_display_cpu_pct': 0.30,
    'app_idle_capture_wakeups_per_s': 0.25,
    'app_idle_display_wakeups_per_s': 0.25,
    'app_key_to_output_ms': 0.30,  # waits for the display's next refresh: 7.5 and 9 ms
    'app_key_operator_draw_ms': 0.30,
    'app_key_to_output_first_ms': 0.30,
    'app_key_missed_refresh_pct': 'info',  # 24 keys: one key is 4 points
    'app_display_frame_p50_ms': 0.10,
    'app_display_frame_p95_ms': 0.20,
    'app_renders_next_output': 'info',  # the fade's frames: the display's refresh rate
    'app_renders_next_': 'ratchet',  # a view that renders more often per Next is a regression
    'app_renders_search_': 'ratchet',
    'app_renders_timer_': 0.25,  # 8 or 9 ticks in 3 s
    'app_video_cpu_pct': 0.30,
    'app_video_wakeups_per_s': 0.25,
    'app_video_output_draws_per_s': 0.10,
    'app_grid_video_cpu_pct': 0.30,
    'app_grid_video_center_renders_per_s': 'ratchet',  # stills: a video theme never redraws the grid
    'app_grid_video_preview_renders_per_s': 0.25,  # the LIVE preview at about 15 fps
    'deps.network': 'ratchet',
    'deps.duplicates': 'ratchet',
    'src.unsafe': 'ratchet',
    'src.unwrap': 'ratchet',
    'src.expect': 'ratchet',
    'src.shortcuts': 'ratchet',
    'src.untested_files': 'ratchet',
}
TIME_UNITS = {'ns': 0.001, 'us': 1.0, 'µs': 1.0, 'ms': 1000.0, 's': 1e6}  # factor to µs
SIZE_UNITS = {'B', 'bytes'}

# HTTP/TLS clients and their transports; any crate named like '*reqwest*' counts too. The app's one
# server (src/remote/, smol, opt-in) only accepts connections on the local network.
NETWORK_CRATES = {
    'attohttpc', 'curl', 'curl-sys', 'h2', 'h3', 'hyper', 'hyper-rustls', 'hyper-tls', 'hyper-util', 'isahc', 'minreq',
    'native-tls', 'openssl', 'openssl-sys', 'quinn', 'reqwest', 'rustls', 'rustls-native-certs', 'surf', 'tokio',
    'tokio-rustls', 'tungstenite', 'ureq', 'webpki-roots',
}
TARGETS = ('aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu',
           'aarch64-unknown-linux-gnu')
STEPS = ('test', 'clippy', 'static')
SUITES = {'check': STEPS, 'bench': ('perf', 'app'), 'e2e': ('e2e',)}
E2E_ONLY = None
E2E_JOBS = None
CHECK_FULL = False
# What tests/video.rs builds on. It plays clips in real time, about a minute, so `check` runs it only when one changed.
VIDEO_INPUTS = ('src/video*.rs', 'tests/video.rs', 'Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/config.toml')
BENCH_CMD = ['test', '--release', '--bin', 'worship-badi', '--', '--ignored', '--nocapture', '--test-threads=1', 'perf_']
SHOW = 10  # at most this many detail lines per failing gate or list of changes


class Unusable(Exception):
    """The tool itself cannot run (exit 2)."""


def cargo() -> str:
    path = shutil.which('cargo')
    if not path:
        raise Unusable('cargo not found on PATH')
    return path


def sh(cmd: list[str], merge: bool = True) -> tuple[int, str, str, float]:
    """Run cmd in the checkout: (exit code, stdout, stderr, seconds). Merged, stderr is inside stdout."""
    start = time.monotonic()
    try:
        proc = subprocess.run(cmd, cwd=ROOT, env=ENV, stdout=subprocess.PIPE, encoding='utf-8', errors='replace',
                              stderr=subprocess.STDOUT if merge else subprocess.PIPE)
    except OSError as e:
        raise Unusable(f'cannot run {Path(cmd[0]).name}: {e}') from e
    return proc.returncode, proc.stdout or '', proc.stderr or '', time.monotonic() - start


def quiet(cmd: list[str]) -> tuple[int, str]:
    """Run a cheap helper command; never raises."""
    try:
        proc = subprocess.run(cmd, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, encoding='utf-8',
                              errors='replace', timeout=20)
        return proc.returncode, proc.stdout
    except (OSError, subprocess.SubprocessError):
        return 127, ''


def write_log(name: str, text: str) -> str:
    QA_DIR.mkdir(parents=True, exist_ok=True)
    path = QA_DIR / name
    path.write_text(text, encoding='utf-8')
    return rel(path)


def rel(path: Path) -> str:
    try:
        return path.relative_to(ROOT).as_posix()
    except ValueError:
        return path.as_posix()


def clip(text: str, width: int = 160) -> str:
    return text if len(text) <= width else text[:width - 3] + '...'


def first_lines(name: str, lines: list[str]) -> str:
    """A failing test in one line: its name, where it panicked and the assertion with both sides."""
    return clip(f'{name}: ' + ' | '.join(lines[:4]).replace(': | ', ': ', 1), 240)


def parse_cargo_test(text: str) -> dict:
    """`cargo test -q --no-fail-fast` output (stdout and stderr merged)."""
    out = {'passed': 0, 'failed': 0, 'ignored': 0, 'failures': {}, 'compile_errors': [], 'results': 0}
    for passed, failed, ignored in re.findall(r'^test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored', text, re.M):
        out['passed'] += int(passed)
        out['failed'] += int(failed)
        out['ignored'] += int(ignored)
        out['results'] += 1
    lines = text.splitlines()
    names = re.findall(r'^(\S+) --- FAILED$', text, re.M) + re.findall(r'^test (\S+) \.\.\. FAILED$', text, re.M)
    current = None
    for line in lines:
        m = re.match(r'^---- (\S+) stdout ----$', line)
        if m:
            current = m.group(1)
            names.append(current)
            out['failures'][current] = []
        elif line == 'failures:' or line.startswith('test result:'):
            current = None
        elif current and line.strip() and not line.startswith('note: run with `RUST_BACKTRACE'):
            out['failures'][current].append(re.sub(r"^thread '[^']*'( \(\d+\))? ", '', line.strip()))
    for name in dict.fromkeys(names):
        out['failures'].setdefault(name, [])
    for i, line in enumerate(lines):  # rustc errors (not cargo's own summaries) and their location
        summary = re.match(r'^error: (could not compile|test failed|\d+ targets? failed)', line)
        if re.match(r'^error(\[E\d+\])?: ', line) and not summary:
            where = next((l.strip() for l in lines[i + 1:i + 3] if l.strip().startswith('-->')), '')
            out['compile_errors'].append(f'{line} {where}'.strip())
    # tests/video.rs has `harness = false`: no `test result` line, only its own `video: ...` lines and a panic on main.
    video = [line[7:] for line in lines if line.startswith('video: ')]
    panic = next((f'{l.strip()} {lines[i + 1].strip() if i + 1 < len(lines) else ""}'.strip()
                  for i, l in enumerate(lines) if re.match(r"^thread 'main'.* panicked at ", l)), '')
    # Failure first: on Linux it reruns itself and prints the children's lines, so a `skipped` can come from a child.
    failed = bool(panic) or '`--test video`' in text
    if not failed and 'ok' in video:
        out['video'] = ('pass', 'ok')
    elif not failed and any(v.startswith('skipped') for v in video):
        out['video'] = ('skip', next(v for v in video if v.startswith('skipped'))[len('skipped'):].lstrip(', '))
    elif video or failed:
        panic = re.sub(r"^thread 'main'( \(\d+\))? ", '', panic)
        out['video'] = ('fail', ' | '.join(x for x in (video[-1] if video else '', panic) if x))
    else:
        out['video'] = ('skip', 'did not run' + (' (build failed)' if out['compile_errors'] else ''))
    return out


def parse_clippy(stdout: str) -> list[dict]:
    """Distinct diagnostics from `cargo clippy --message-format=json` (the bin and its tests repeat each one)."""
    seen, out = set(), []
    for line in stdout.splitlines():
        if not line.startswith('{'):
            continue
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get('reason') != 'compiler-message':
            continue
        m = msg['message']
        spans = [s for s in m.get('spans', []) if s.get('is_primary')]
        if m.get('level') not in ('warning', 'error') or not spans:
            continue  # "aborting due to …" summaries carry no span
        span = spans[0]
        code = (m.get('code') or {}).get('code') or m['level']
        key = (code, span['file_name'], span['line_start'], span['column_start'], m['message'])
        if key not in seen:
            seen.add(key)
            out.append({'lint': code, 'at': f"{span['file_name']}:{span['line_start']}", 'message': m['message'],
                        'rendered': m.get('rendered') or ''})
    return out


def parse_perf(text: str) -> tuple[dict, list[str]]:
    """PERF {"name":…,"unit":…,"median":…,"min":…} lines -> {name: [median, min, unit]}, malformed lines."""
    metrics, bad = {}, []
    decoder = json.JSONDecoder()
    for line in text.splitlines():
        at = line.find('PERF {')  # with --nocapture libtest may print "test perf_x ... " first on the same line
        if at < 0:
            continue
        try:
            d, _ = decoder.raw_decode(line, at + 5)
            name, unit, median = d['name'], d['unit'], float(d['median'])
            low = float(d.get('min', median))
            if not (isinstance(name, str) and re.fullmatch(r'[\w.\-]+', name) and isinstance(unit, str)):
                raise ValueError
        except (ValueError, KeyError, TypeError, AttributeError):
            bad.append(clip(line[at:], 120))
            continue
        metrics[name] = [median, low, unit]
    return metrics, bad


def tree_packages(text: str) -> list[str]:
    """`cargo tree --prefix none -f {p}` lines -> 'name vX.Y.Z' (deduplicated, in order)."""
    out = []
    for line in text.splitlines():
        parts = line.split()
        if len(parts) >= 2 and parts[1].startswith('v'):
            out.append(f'{parts[0]} {parts[1]}')
    return list(dict.fromkeys(out))


def network_crates(packages: list[str]) -> list[str]:
    return [p for p in packages if p.split()[0] in NETWORK_CRATES or 'reqwest' in p.split()[0]]


def duplicate_crates(text: str) -> list[str]:
    """`cargo tree -d --depth 0` -> names built in more than one version."""
    names = [p.split()[0] for p in tree_packages(text)]
    return sorted({n for n in names if names.count(n) > 1})


def split_tests(name: str, text: str) -> tuple[str, str]:
    """(non-test code, test code): a file is cut at its first `#[cfg(test)]` that starts a `mod`; a `#[cfg(test)]`
    on a single helper fn or const above it stays in (and so does `#[cfg(test)] mod perf;`, which only names another
    file). A file named tests.rs is all tests."""
    if Path(name).stem == 'tests':
        return '', text
    m = re.search(r'^[ \t]*#\[cfg\(test\)\][ \t]*\n([ \t]*#\[[^\n]*\n)*[ \t]*(pub(\([^)]*\))? )?mod \w+[ \t]*\{', text, re.M)
    return (text[:m.start()], text[m.start():]) if m else (text, '')


def source_metrics(files: dict[str, str]) -> tuple[dict, str]:
    """Static counts over src/: the metrics and the largest file's name."""
    m = dict.fromkeys(('src.unsafe', 'src.unwrap', 'src.expect', 'src.shortcuts', 'src.lines', 'src.untested_files',
                       'tests.count'), 0)
    largest = ('', 0)
    # `#[cfg(test)] mod perf;` in main.rs: src/perf.rs is all tests
    test_only = {(Path(name).parent / f'{mod}.rs').as_posix() for name, text in files.items()
                 for mod in re.findall(r'^[ \t]*#\[cfg\(test\)\][ \t]*\n[ \t]*mod (\w+);', text, re.M)}
    for name, text in sorted(files.items()):
        code = '' if name in test_only else split_tests(name, text)[0]
        # A `//` inside a string can hide the code after it on that line; it does so every run, so the ratchet stays fair.
        lines = code.splitlines()
        bare = '\n'.join(re.sub(r'(^|\s)//.*$', '', line) for line in lines)
        m['src.unsafe'] += len(re.findall(r'\bunsafe\b', bare))
        m['src.unwrap'] += bare.count('.unwrap()')
        m['src.expect'] += bare.count('.expect(')
        m['src.shortcuts'] += sum(1 for line in lines if re.search(r'//.*\bshortcut:', line))
        count = len(text.splitlines())
        m['src.lines'] += count
        largest = max(largest, (name, count), key=lambda x: x[1])
        tests = text.count('#[test]')
        m['tests.count'] += tests
        m['src.untested_files'] += tests == 0
    m['src.largest_file'] = largest[1]
    return m, largest[0]


def machine_id(system: str, arch: str, host: str) -> str:
    """'<os>-<arch>-<6 hex>': the hex hashes the host name, which never leaves the machine."""
    os_name = {'darwin': 'macos', 'win32': 'windows'}.get(system) or re.match(r'[a-z]*', system).group() or 'unknown'
    arch = {'aarch64': 'arm64', 'amd64': 'x86_64', 'x64': 'x86_64'}.get(arch.lower(), arch.lower()) or 'unknown'
    return f"{os_name}-{arch}-{hashlib.sha256(host.strip().lower().encode('utf-8')).hexdigest()[:6]}"


def this_machine() -> str:
    host = ''
    if sys.platform == 'darwin':  # uname's node name follows the network on macOS; the local host name doesn't
        host = quiet(['scutil', '--get', 'LocalHostName'])[1].strip()
    return machine_id(sys.platform, platform.machine(), host or platform.node())


def machine_label() -> str:
    """CPU model, RAM, OS version, for people reading the records. Best effort."""
    cpu, ram, osv = '', 0, f'{platform.system()} {platform.release()}'
    try:
        if sys.platform == 'darwin':
            out = quiet(['sysctl', '-n', 'machdep.cpu.brand_string', 'hw.memsize'])[1].split('\n')
            cpu, ram, osv = out[0].strip(), int(out[1]), f'macOS {platform.mac_ver()[0]}'
        elif sys.platform == 'win32':
            import ctypes
            import winreg
            key = winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r'HARDWARE\DESCRIPTION\System\CentralProcessor\0')
            cpu = str(winreg.QueryValueEx(key, 'ProcessorNameString')[0]).strip()
            kb = ctypes.c_ulonglong()
            ctypes.windll.kernel32.GetPhysicallyInstalledSystemMemory(ctypes.byref(kb))
            ram, osv = kb.value * 1024, f'Windows {platform.release()} ({platform.version()})'
        else:
            info = Path('/proc/cpuinfo').read_text(encoding='utf-8', errors='replace')
            m = re.search(r'^(model name|Model|Hardware)\s*:\s*(.+)$', info, re.M)
            cpu = m.group(2).strip() if m else ''
            m = re.search(r'^MemTotal:\s*(\d+) kB', Path('/proc/meminfo').read_text(encoding='utf-8'), re.M)
            ram = int(m.group(1)) * 1024 if m else 0
            m = re.search(r'^PRETTY_NAME="?([^"\n]+)', Path('/etc/os-release').read_text(encoding='utf-8'), re.M)
            osv = m.group(1) if m else osv
    except Exception:  # noqa: BLE001 - a label is never worth failing a run
        pass
    return ', '.join(p for p in (cpu or platform.machine(), f'{round(ram / 2**30)} GB' if ram else '', osv) if p)


def records_file(mid: str) -> Path:
    return RECORDS / f'{mid}.jsonl'


def load_records(path: Path) -> list[dict]:
    if not path.exists():
        return []
    out = []
    for line in path.read_text(encoding='utf-8').splitlines():
        try:
            rec = json.loads(line)
        except ValueError:
            continue  # a cut line or a merge-conflict marker
        if isinstance(rec, dict) and isinstance(rec.get('metrics'), dict):
            out.append(rec)
    return out


def append_record(path: Path, rec: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    lead = '\n' if path.exists() and path.stat().st_size and not path.read_bytes().endswith(b'\n') else ''
    with path.open('a', encoding='utf-8', newline='\n') as f:
        f.write(lead + json.dumps(rec, separators=(',', ':'), ensure_ascii=False) + '\n')


def make_record(res: dict) -> dict:
    rec = {k: res[k] for k in ('time', 'commit', 'branch', 'suite', 'rustc', 'machine', 'seconds', 'gates', 'metrics')}
    rec = {'v': SCHEMA, **rec}
    if res.get('labels'):
        rec['labels'] = res['labels']
    return rec


def dirty_paths(porcelain: str) -> list[str]:
    """Paths `git status --porcelain` reports, except the records themselves and Finder's .DS_Store."""
    out = []
    for line in porcelain.splitlines():
        path = line[3:].split(' -> ')[-1].strip('"')
        if path and not path.startswith(RECORDS_REL) and Path(path).name != '.DS_Store':
            out.append(path)
    return out


def clean_tree_refusal() -> str:
    code, out = quiet(['git', 'status', '--porcelain', '--untracked-files=normal'])
    if code != 0:
        return 'git status failed (is git installed and is this a checkout?)'
    dirty = dirty_paths(out)
    if dirty:
        more = f' and {len(dirty) - 3} more' if len(dirty) > 3 else ''
        return f"uncommitted changes ({', '.join(dirty[:3])}{more}): a record must match a commit; commit first"
    return ''


def record_refusal(gates: dict, busy: bool, tree: str) -> str:
    """Why a finished run is not recorded, or ''. `tree`: clean_tree_refusal() after the run."""
    failed = [gate for gate, status in gates.items() if status == 'fail']
    if failed:
        return f"{', '.join(failed)} failed, and a failed run's numbers would skew the baseline"
    return 'the machine was busy, so these timings would skew the baseline' if busy else tree


def git_facts() -> dict:
    commit = quiet(['git', 'rev-parse', 'HEAD'])[1].strip()[:12] or 'unknown'
    branch = quiet(['git', 'rev-parse', '--abbrev-ref', 'HEAD'])[1].strip() or 'unknown'
    m = re.search(r'rustc (\S+)', quiet(['rustc', '-V'])[1])
    return {'commit': commit, 'branch': branch, 'rustc': m.group(1) if m else 'unknown'}


def kind_of(name: str, value) -> str:
    for key, kind in CATALOG.items():
        if name == key or (key[-1] in '._' and name.startswith(key)):
            return kind
    if isinstance(value, list):
        return 'time' if value[2] in TIME_UNITS else 'size' if value[2] in SIZE_UNITS else 'info'
    return 'info'


def number(value) -> float:
    """The compared number: a count as it is; a PERF metric's TOLERANCE['time_stat'], in µs for a time."""
    if not isinstance(value, list):
        return float(value)
    v = value[0] if TOLERANCE['time_stat'] == 'median' else value[1]
    return v * TIME_UNITS.get(value[2], 1.0)


def median(xs: list[float]) -> float:
    s, n = sorted(xs), len(xs)
    return s[n // 2] if n % 2 else (s[n // 2 - 1] + s[n // 2]) / 2


def fastest(a: dict, b: dict) -> dict:
    """Two runs' metrics as one: of a PERF metric ([median, min, unit]) the run with the lower min, since another
    process can only add time. Anything else stays a's."""
    return {k: b[k] if isinstance(v, list) and isinstance(b.get(k), list) and b[k][1] < v[1] else v for k, v in a.items()}


def step_of(name: str) -> str:
    """Which step makes a metric, so a step that didn't run doesn't report its metrics as gone."""
    head = re.split(r'[._]', name)[0]
    return {'test': 'test', 'video': 'test', 'clippy': 'clippy', 'deps': 'static', 'src': 'static',
            'tests': 'static', 'app': 'app', 'e2e': 'e2e'}.get(head, 'perf')


def baseline(records: list[dict], suite: str, n: int = BASELINE_RECORDS) -> tuple[int, dict]:
    """(records used, {metric: (median number, latest raw value)}) over the latest n records of a suite. Only
    the metrics of the latest record: one renamed or removed since is not reported as gone run after run."""
    recs = [r for r in records if r.get('suite') == suite][-n:]
    values: dict[str, list] = {k: [] for k in recs[-1]['metrics']} if recs else {}
    for r in recs:
        for k, v in r['metrics'].items():
            if k in values:
                values[k].append(v)
    return len(recs), {k: (median([number(v) for v in vs]), vs[-1]) for k, vs in values.items()}


def judge(kind: str, base: float, now: float) -> str:
    delta = now - base
    if kind == 'ratchet':
        return 'regressed' if delta > 0 else 'improved' if delta < 0 else ''
    if kind == 'time':
        tol, floor = TOLERANCE['time_rel'], TOLERANCE['time_floor_us']
    elif kind == 'size':
        tol, floor = TOLERANCE['size_rel'], 0.0
    elif isinstance(kind, float):
        tol, floor = kind, 0.0
    else:
        return ''
    if abs(delta) > floor and abs(delta) > tol * abs(base):
        return 'regressed' if delta > 0 else 'improved'
    return ''


def fmt(v: float) -> str:
    if float(v).is_integer():
        return str(int(v))
    return f'{v:.3g}' if abs(v) < 100 else f'{v:.0f}'


def shown(name: str, raw) -> str:
    """A raw metric value as printed: a count as it is, a PERF metric's compared statistic with its unit."""
    unit = raw[2] if isinstance(raw, list) else ''
    return fmt(number(raw) / TIME_UNITS.get(unit, 1.0)) + unit  # `number` made a time µs, whatever its kind


def change(name: str, kind: str, base: float, now: float, raw) -> dict:
    unit = raw[2] if isinstance(raw, list) else ''
    factor = TIME_UNITS.get(unit, 1.0)  # back from `number`'s µs, for an informational time too
    b, n = base / factor, now / factor
    if kind in ('ratchet', 'info') or not base:
        text = f'{name} {fmt(b)} -> {fmt(n)} ({n - b:+g})'
        delta = n - b
    else:
        delta = (n - b) / b * 100
        text = f'{name} {fmt(b)}{unit} -> {fmt(n)}{unit} ({delta:+.1f}%)'
    return {'name': name, 'kind': kind, 'base': b, 'now': n, 'unit': unit, 'change': round(delta, 2), 'text': text}


def compare(now: dict, base: dict, ran: set) -> dict:
    out: dict = {'regressed': [], 'improved': [], 'new': [], 'gone': [], 'busy': []}
    busy = False
    for name, raw in now.items():
        if name.startswith(CALIBRATION):  # the timings that follow, up to the next calibration, shared its load
            busy = name in base and number(raw) > base[name][0] * (1 + TOLERANCE['busy_rel'])
            if busy:
                out['busy'].append({'name': name[len(CALIBRATION):]})
        kind = kind_of(name, raw)
        if busy and kind == 'time':
            continue
        if name not in base:
            if kind != 'info':
                out['new'].append({'name': name, 'text': f'{name} {shown(name, raw)}'})
            continue
        verdict = judge(kind, base[name][0], number(raw))
        if verdict:
            out[verdict].append(change(name, kind, base[name][0], number(raw), raw))
    for name, (value, raw) in base.items():
        if name not in now and step_of(name) in ran and kind_of(name, raw) != 'info':
            out['gone'].append({'name': name, 'text': f'{name} (was {shown(name, raw)})'})
    return out


def change_lines(cmp: dict) -> list[str]:
    items = [f'  {verdict} {c["text"]}' for verdict in ('regressed', 'gone', 'new', 'improved') for c in cmp[verdict]]
    items = items[:SHOW] + ([f'  ... and {len(items) - SHOW} more (--json)'] if len(items) > SHOW else [])
    if cmp['busy']:
        items.append(f"  busy machine during {', '.join(c['name'] for c in cmp['busy'])}: their timings were not judged; "
                     'rerun when it is quiet')
    return items


def counts(cmp: dict) -> str:
    return ', '.join(f'{k} {len(v)}' for k, v in cmp.items() if k != 'busy')


# Each step returns {'gates', 'metrics', 'lines', 'failures', 'logs'}; another suite (e2e) adds a function.


def step(**kw) -> dict:
    return {'gates': {}, 'metrics': {}, 'lines': [], 'failures': {}, 'logs': {}, 'labels': {}, **kw}


def changed_paths() -> list[str] | None:
    """Files that differ from where this branch left origin/main, committed or not; None when git can't say."""
    code, base = quiet(['git', 'merge-base', 'HEAD', 'origin/main'])
    if code != 0:
        return None
    listings = [quiet(['git', '-c', 'core.quotePath=false', *command]) for command in (
        ('diff', '--name-only', '--no-renames', base.strip()), ('ls-files', '--others', '--exclude-standard'))]
    return None if any(code != 0 for code, _ in listings) else [path for _, out in listings for path in out.splitlines()]


def video_changed(paths: list[str] | None) -> bool:
    return paths is None or any(fnmatch.fnmatchcase(path, pattern) for path in paths for pattern in VIDEO_INPUTS)


def step_test() -> dict:
    with_video = CHECK_FULL or video_changed(changed_paths())
    others = [arg for path in sorted((ROOT / 'tests').glob('*.rs')) if path.stem != 'video' for arg in ('--test', path.stem)]
    code, out, _, secs = sh([cargo(), 'test', '-q', '--no-fail-fast', *([] if with_video else ['--bins', *others])])
    log = write_log('check-test.log', out)
    p = parse_cargo_test(out)
    if not with_video:
        p['video'] = ('skip', 'not needed: no video code changed since origin/main (`check --full` runs it)')
    s = step(metrics={'test.passed': p['passed'], 'test.failed': p['failed'], 'test.ignored': p['ignored'],
                      'test.seconds': round(secs, 1)}, logs={'test': log})
    detail = []
    for name, lines in list(p['failures'].items())[:SHOW]:
        detail.append(first_lines(name, lines))
    if len(p['failures']) > SHOW:
        detail.append(f'... and {len(p["failures"]) - SHOW} more failing tests')
    detail += [clip(e) for e in p['compile_errors'][:5]]
    unit_failed = bool(p['failures'] or p['compile_errors'] or p['failed'])
    video, why = p['video']
    if code != 0 and not unit_failed and video != 'fail':  # failed in a way the parser doesn't know: show the end
        unit_failed = True
        detail += [clip(line) for line in out.strip().splitlines()[-5:]]
    status = 'fail' if unit_failed else 'pass'
    s['gates'] = {'test': status, 'video': video}
    s['lines'].append(f"test    {status.upper()} {p['passed']} passed, {p['failed']} failed, {p['ignored']} ignored "
                      f"in {secs:.0f}s")
    s['lines'] += [f'  {d}' for d in detail] + ([f'  log: {log}'] if unit_failed else [])
    s['lines'].append(f'video   {video.upper()} {clip(why)}' + (f'\n  log: {log}' if video == 'fail' else ''))
    if unit_failed:
        s['failures']['test'] = detail
    if video == 'fail':
        s['failures']['video'] = [why]
    return s


def step_clippy() -> dict:
    code, out, err, secs = sh([cargo(), 'clippy', '--keep-going', '--all-targets', '--message-format=json', '--',
                               '-D', 'warnings'], merge=False)
    found = parse_clippy(out)
    log = write_log('check-clippy.log', ''.join(d['rendered'] for d in found) + err)
    s = step(metrics={'clippy.warnings': len(found), 'clippy.seconds': round(secs, 1)}, logs={'clippy': log})
    failed = code != 0 or bool(found)
    detail = [clip(f"{d['lint']} {d['at']} {d['message']}") for d in found[:SHOW]]
    detail += [f'... and {len(found) - SHOW} more'] if len(found) > SHOW else []
    if failed and not found:
        detail = [clip(line) for line in err.strip().splitlines()[-5:]]
    s['gates']['clippy'] = 'fail' if failed else 'pass'
    s['lines'].append(f"clippy  {'FAIL' if failed else 'PASS'} {len(found)} warning{'s' * (len(found) != 1)} in {secs:.0f}s")
    if failed:
        s['lines'] += [f'  {d}' for d in detail] + [f'  log: {log}']
        s['failures']['clippy'] = detail
    return s


def website() -> tuple[str, str]:
    """Whether the features page still says what README.md says, and the site's file names and hashes are right."""
    if sys.version_info < (3, 11):
        return 'skip', 'site/features.py needs Python 3.11'
    for name in ('features.py', 'assets.py'):
        code, out, err, _ = sh([sys.executable, '-I', str(ROOT / 'site' / name), '--check'], merge=False)
        if code:
            said = (err.strip() or out.strip()).splitlines()
            return 'fail', clip(f"{said[-1] if said else name}; run python3 -I site/features.py, then site/assets.py", 240)
    return 'pass', 'the features page matches README.md'


def step_static() -> dict:
    start, cg, log = time.monotonic(), cargo(), []
    found, unresolved = {}, []
    for triple in TARGETS:  # one listing per target: the normal (non-build, non-dev) graph the app links
        code, out, err, _ = sh([cg, 'tree', '--offline', '-e', 'normal', '--target', triple, '--prefix', 'none',
                                '-f', '{p}'], merge=False)
        log.append(f'## cargo tree --target {triple} (exit {code})\n{err}')
        if code != 0 or not out.strip():
            unresolved.append(triple)
            continue
        hits = network_crates(tree_packages(out))
        if hits:
            found[triple] = hits
    code, out, err, _ = sh([cg, 'tree', '--offline', '-d', '-e', 'normal', '--depth', '0'], merge=False)
    log.append(f'## cargo tree -d (exit {code})\n{out}{err}')
    dups = duplicate_crates(out)
    lock = (ROOT / 'Cargo.lock').read_text(encoding='utf-8') if (ROOT / 'Cargo.lock').exists() else ''
    code, out, _, _ = sh([cg, 'metadata', '--offline', '--no-deps', '--format-version', '1'], merge=False)
    try:
        meta = json.loads(out)
        pkg = next(p for p in meta['packages'] if Path(p['manifest_path']).resolve() == (ROOT / 'Cargo.toml').resolve())
        direct = len({d['name'] for d in pkg['dependencies'] if d['kind'] is None})
    except (ValueError, KeyError, StopIteration):
        direct = -1
    files = {p.relative_to(ROOT).as_posix(): p.read_text(encoding='utf-8', errors='replace')
             for p in sorted((ROOT / 'src').rglob('*.rs'))}
    src, largest = source_metrics(files)
    network = sum(len(v) for v in found.values())
    metrics = {'deps.network': network, 'deps.duplicates': len(dups), 'deps.packages': lock.count('[[package]]'),
               'deps.direct': direct, **src, 'static.seconds': round(time.monotonic() - start, 1)}
    logfile = write_log('check-static.log', '\n'.join(log) + f'\nduplicates: {" ".join(dups)}\nlargest: {largest}\n')
    s = step(metrics=metrics, logs={'static': logfile}, labels={'src.largest_file': largest})
    checked = len(TARGETS) - len(unresolved)
    status = 'fail' if network else 'skip' if not checked else 'pass'
    s['gates']['network'] = status
    note = f"; unresolved offline: {', '.join(unresolved)} (cargo fetch resolves them)" if unresolved else ''
    if network:
        detail = [f"{t}: {', '.join(h)} (why: cargo tree -e normal --target {t} -i {h[0].split()[0]})"
                  for t, h in found.items()]
        s['lines'].append(f'network FAIL HTTP/TLS crates built for the app{note}')
        s['lines'] += [f'  {clip(d, 240)}' for d in detail]
        s['failures']['network'] = detail
    else:
        s['lines'].append(f'network {status.upper()} no HTTP/TLS crates for {checked} targets{note}')
    code, _, err, _ = sh([sys.executable, '-I', str(ROOT / 'scripts' / 'licenses.py'), '--check'], merge=False)
    status = {0: 'pass', 2: 'skip'}.get(code, 'fail')
    why = clip(err.strip().splitlines()[-1], 240) if err.strip() else 'every library built into the app is credited'
    s['gates']['license'] = status
    s['lines'].append(f'license {status.upper()} {why}')
    if status == 'fail':
        s['failures']['license'] = [why]
    status, why = website()
    s['gates']['website'] = status
    s['lines'].append(f'website {status.upper()} {why}')
    if status == 'fail':
        s['failures']['website'] = [why]
    s['lines'].append(f"static  unsafe {src['src.unsafe']}, unwrap {src['src.unwrap']}, expect {src['src.expect']}, "
                      f"shortcut {src['src.shortcuts']}, dup crates {len(dups)}, untested files "
                      f"{src['src.untested_files']}, tests {src['tests.count']}")
    return s


STEP_FUNCS = {'test': step_test, 'clippy': step_clippy, 'static': step_static}


def suite_bench() -> dict:
    code, out, _, secs = sh([cargo(), *BENCH_CMD])
    log = write_log('bench.log', out)
    metrics, bad = parse_perf(out)
    s = step(metrics=dict(metrics), logs={'bench': log})
    failed = code != 0 or bool(bad)
    s['gates']['bench'] = 'fail' if failed else 'pass'
    status = 'FAIL' if failed else 'PASS' if metrics else 'NONE'
    s['lines'].append(f"perf    {status} {len(metrics)} benchmark{'s' * (len(metrics) != 1)} in {secs:.0f}s")
    if failed:
        p = parse_cargo_test(out)
        detail = [f'malformed: {b}' for b in bad[:SHOW]]
        detail += [first_lines(n, lines) for n, lines in list(p['failures'].items())[:SHOW]]
        detail += [clip(e) for e in p['compile_errors'][:5]]
        detail = detail or [clip(line) for line in out.strip().splitlines()[-5:]]
        s['lines'] += [f'  {d}' for d in detail] + [f'  log: {log}']
        s['failures']['bench'] = detail
    s['empty'] = not metrics and not failed
    return s


def driver():
    """app.py beside this file, the E2E driver; -I keeps the script's folder off sys.path."""
    sys.dont_write_bytecode = True  # no __pycache__ in the skill folder
    if str(HERE) not in sys.path:
        sys.path.insert(0, str(HERE))
    import app
    return app


def step_driver(name: str, call, summary) -> dict:
    """One of app.py's suites ({'metrics': {name: [value, unit]}, 'failures', 'log'}) as a step."""
    start = time.monotonic()
    result = call()
    secs, m = time.monotonic() - start, {k: v[0] for k, v in result['metrics'].items()}
    failed = bool(result['failures']) or not m
    s = step(metrics=m, logs={name: result['log']})
    s['gates'][name] = 'fail' if failed else 'pass'
    s['lines'].append(f"{name:<7} {'FAIL' if failed else 'PASS'} {summary(m) if m else 'could not run'} in {secs:.0f}s")
    if failed:
        s['lines'] += [f'  {clip(f, 300)}' for f in result['failures'][:SHOW]] + [f"  log: {result['log']}"]
        s['failures'][name] = result['failures']
    return s


def step_e2e() -> dict:
    return step_driver('e2e', lambda: driver().suite_e2e(only=E2E_ONLY, **({'jobs': E2E_JOBS} if E2E_JOBS else {})), lambda m: (
        f"{m['e2e_scenarios_passed']}/{m['e2e_scenarios_passed'] + m['e2e_scenarios_failed']} scenarios"))


def step_app() -> dict:
    return step_driver('app', lambda: driver().suite_app(), lambda m: (
        f"startup {m['app_startup_ms']:g} ms, idle {m['app_idle_memory_mb']:g} MB and {m['app_idle_display_cpu_pct']:g}% CPU, "
        f"binary {m['app_binary_bytes'] / 2**20:.1f} MB"))


STEP_FUNCS.update(perf=suite_bench, app=step_app, e2e=step_e2e)


def emit(args, res: dict, lines: list[str]) -> None:
    if args.json:
        print(json.dumps({k: v for k, v in res.items() if k != 'lines'}, ensure_ascii=False, default=sorted))
    else:
        print('\n'.join(lines))


def run_suite(args, suite: str, steps: list[str]) -> int:
    if args.record:
        why = '--only runs part of the suite' if getattr(args, 'only', None) else clean_tree_refusal()
        if why:
            res = {'suite': suite, 'verdict': 'NOT RUN', 'exit': 2, 'error': f'--record refused: {why}'}
            emit(args, res, [f'QA {suite}: NOT RUN, --record refused: {why}'])
            return 2
    started, wall = datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'), time.monotonic()
    res = {'suite': suite, 'time': started, **git_facts(), 'machine': machine_label(), 'gates': {}, 'metrics': {},
           'failures': {}, 'logs': {}, 'labels': {}}
    lines, ran = [], set()
    parts = [STEP_FUNCS[name]() for name in steps]
    for part in parts:
        for key in ('gates', 'metrics', 'failures', 'logs', 'labels'):
            res[key].update(part[key])
        lines += part['lines']
        ran |= part.get('ran', set(steps))
    res['seconds'] = round(time.monotonic() - wall, 1)
    secs = f"in {res['seconds']:.0f}s"
    if any(part.get('empty') for part in parts):
        log = res['logs']['bench']
        res.update(verdict='NO BENCHMARKS', exit=2)
        lines += [f'  no PERF lines from cargo {" ".join(BENCH_CMD)}', f'  log: {log}', f'QA bench: no benchmarks found {secs}']
        write_last(suite, res, ran)
        emit(args, res, lines)
        return 2

    mid = this_machine()
    path = records_file(mid)
    n, base = baseline(load_records(path), suite)
    cmp = compare(res['metrics'], base, ran) if n else None
    runs = 1
    # Noise flags a different benchmark each run; a real regression is there every time. So run again before believing one.
    while cmp and 'perf' in steps and runs < PERF_RUNS and res['gates'].get('bench') == 'pass' and (
            cmp['busy'] or any(c['kind'] == 'time' for c in cmp['regressed'])):
        res['metrics'] = fastest(res['metrics'], suite_bench()['metrics'])
        cmp, runs = compare(res['metrics'], base, ran), runs + 1
    res['seconds'] = round(time.monotonic() - wall, 1)
    secs = f"in {res['seconds']:.0f}s"
    res['compare'] = dict(cmp, records=n, perf_runs=runs) if cmp else None
    if cmp:
        thin = f', thin until {BASELINE_RECORDS}' if n < BASELINE_RECORDS else ''
        again = f'; perf run {runs} times, fastest kept' if runs > 1 else ''
        lines.append(f'vs baseline (median of {n} record{"s" * (n > 1)}{thin}{again}): {counts(cmp)}')
        lines += change_lines(cmp)
    elif not args.record:
        lines.append(f'baseline: none yet for {suite} on {mid}; create it: qa.py {suite} --record on a clean tree, '
                     f'then commit {RECORDS_REL}{mid}.jsonl')
    failed = [g for g, status in res['gates'].items() if status == 'fail']
    regressions = len(cmp['regressed']) + len(cmp['gone']) if cmp else 0
    if args.strict and regressions:
        failed.append('regressions')
    res['exit'] = 1 if failed else 0
    res['verdict'] = 'FAIL' if failed else 'PASS'

    if args.record:
        # The tree again: the run itself may have touched a tracked file (Cargo.lock).
        why = record_refusal(res['gates'], bool(cmp and cmp['busy']), clean_tree_refusal())
        if why:
            res['recorded'] = why = f'not recorded: {why}'
        else:
            append_record(path, make_record(res))
            res['recorded'] = rel(path)
        lines.append(why or f"recorded: {rel(path)}{'' if n else f' (the first {suite} record here)'}; commit it")
    summary = f'regressions {regressions}, improved {len(cmp["improved"])}' if cmp else 'no baseline'
    lines.append(f"QA {suite}: {res['verdict']}{' ' + ', '.join(failed) if failed else ''} ({summary}) {secs}")
    res['machine_id'] = mid
    write_last(suite, res, ran)
    emit(args, res, lines)
    return res['exit']


def write_last(suite: str, res: dict, ran: set) -> None:
    QA_DIR.mkdir(parents=True, exist_ok=True)
    tmp = QA_DIR / f'last-{suite}.json.tmp'
    tmp.write_text(json.dumps(dict(res, ran=sorted(ran)), ensure_ascii=False, indent=1), encoding='utf-8')
    os.replace(tmp, QA_DIR / f'last-{suite}.json')


def load_last(suite: str) -> dict | None:
    try:
        return json.loads((QA_DIR / f'last-{suite}.json').read_text(encoding='utf-8'))
    except (OSError, ValueError):
        return None


def resolve(records: list[dict], suite: str, ref: str) -> dict | None:
    recs = [r for r in records if r.get('suite') == suite]
    if re.fullmatch(r'-\d+', ref):
        k = int(ref[1:])
        return recs[-k] if 0 < k <= len(recs) else None
    full = quiet(['git', 'rev-parse', '--verify', '--quiet', f'{ref}^{{commit}}'])[1].strip()
    hits = [r for r in recs if r['commit'].startswith(ref) or (full and full.startswith(r['commit']))]
    return hits[-1] if hits else None


def describe(rec: dict) -> str:
    return f"{rec.get('commit', '?')[:12]} ({rec.get('time', '?')[:16].replace('T', ' ')})"


def cmd_compare(args) -> int:
    mid = this_machine()
    records = load_records(records_file(mid))
    if len(args.refs) > 2:
        raise Unusable('compare takes at most two refs')
    res, lines, total = {'machine_id': mid, 'suites': {}}, [], {'regressed': 0, 'improved': 0, 'gone': 0}
    for suite in SUITES:
        last = load_last(suite)
        if not args.refs:
            if not last:
                lines.append(f'{suite}: no local run yet (qa.py {suite})')
                continue
            n, base = baseline([r for r in records if r.get('time') != last.get('time')], suite)
            if not n:
                lines.append(f'{suite}: no records on {mid} to compare with')
                continue
            a_desc, b, ran = f'median of {n} records', last, set(last.get('ran', STEPS))
        else:
            a = resolve(records, suite, args.refs[0])
            b = resolve(records, suite, args.refs[1]) if len(args.refs) > 1 else last
            if not a or not b:
                missing = args.refs[0] if not a else args.refs[1] if len(args.refs) > 1 else 'a local run'
                lines.append(f'{suite}: nothing to compare ({missing} not found among {suite} records on {mid})')
                continue
            base = {k: (number(v), v) for k, v in a['metrics'].items()}
            a_desc, ran = describe(a), {step_of(k) for k in b['metrics']}
        cmp = compare(b['metrics'], base, ran)
        b_desc = describe(b) if args.refs and len(args.refs) > 1 else f'last run {describe(b)}'
        res['suites'][suite] = dict(cmp, base=a_desc, now=b_desc)
        lines.append(f'{suite}: {a_desc} -> {b_desc}: {counts(cmp)}')
        lines += change_lines(cmp)
        for k in total:
            total[k] += len(cmp[k])
    if not res['suites']:
        res.update(verdict='NOTHING TO COMPARE', exit=2)
        emit(args, res, lines + ['QA compare: nothing to compare'])
        return 2
    regressions = total['regressed'] + total['gone']
    res['exit'] = 1 if args.strict and regressions else 0
    res['verdict'] = 'FAIL' if res['exit'] else 'PASS'
    emit(args, res, lines + [f"QA compare: {res['verdict']} (regressions {regressions}, improved {total['improved']})"])
    return res['exit']


def cmd_history(args) -> int:
    mid = this_machine()
    records = load_records(records_file(mid))
    rows = [r for r in records if args.metric in r['metrics']][-args.n:]
    for last in filter(None, map(load_last, SUITES)):  # the run in question is usually not recorded yet
        if args.metric in last.get('metrics', {}) and all(r['time'] != last.get('time') for r in records):
            rows.append(dict(last, commit='local run'))
    if not rows:
        known = sorted({k for r in records for k in r['metrics']})
        close = difflib.get_close_matches(args.metric, known, n=5, cutoff=0.4)
        hint = f"; did you mean {', '.join(close)}?" if close else f'; {len(known)} metrics recorded' if known else ''
        res = {'metric': args.metric, 'machine_id': mid, 'values': [], 'exit': 2}
        emit(args, res, [f'no records of {args.metric} on {mid}{hint}'])
        return 2
    values, lines, prev = [], [f'{args.metric} on {mid}, last {len(rows)}:'], None
    for r in rows:
        raw = r['metrics'][args.metric]
        now = number(raw)
        delta = '' if prev is None else change(args.metric, kind_of(args.metric, raw), prev, now, raw)['text']
        delta = delta.rsplit(' ', 1)[-1]
        values.append({'time': r['time'], 'commit': r['commit'], 'suite': r['suite'], 'value': raw, 'change': delta})
        when = r['time'][:16].replace('T', ' ')
        lines.append(f"{when} {r['commit'][:12]} {r['suite']:<5} {shown(args.metric, raw)} {delta}".rstrip())
        prev = now
    emit(args, {'metric': args.metric, 'machine_id': mid, 'kind': kind_of(args.metric, rows[-1]['metrics'][args.metric]),
                'values': values, 'exit': 0}, lines)
    return 0


# Selftest: stdlib asserts over captured output in samples/, no cargo and no git


def sample(name: str) -> str:
    return (SAMPLES / name).read_text(encoding='utf-8')


def test_cargo_test_parser() -> None:
    p = parse_cargo_test(sample('cargo-test-pass.txt'))
    assert (p['passed'], p['failed'], p['ignored'], p['results']) == (312, 0, 0, 1), p
    assert p['video'] == ('pass', 'ok') and not p['failures'] and not p['compile_errors'], p
    p = parse_cargo_test(sample('cargo-test-fail.txt'))
    assert (p['passed'], p['failed']) == (311, 1), p
    assert list(p['failures']) == ['chords::tests::stripping_chords'], p['failures']
    first = p['failures']['chords::tests::stripping_chords']
    assert first[0].startswith('panicked at src/chords.rs:289:9'), first
    assert first_lines('t', first).endswith(
        ': assertion `left == right` failed | left: "glory to God" | right: "glory to Gods"')
    assert p['video'] == ('pass', 'ok') and not p['compile_errors'], p  # --no-fail-fast ran the video test anyway
    p = parse_cargo_test(sample('cargo-test-skip.txt'))
    assert p['video'] == ('skip', 'needs ffmpeg to make a test clip') and p['passed'] == 312, p
    # a harness = false binary alone: no `test result` line, its own lines, a panic on main
    alone = "video: first frame after 120ms\nthread 'main' (259) panicked at tests/video.rs:92:5:\nno new frames\n" \
            "error: test failed, to rerun pass `--test video`\n"
    p = parse_cargo_test(alone)
    assert p['results'] == 0 and not p['compile_errors'] and p['video'][0] == 'fail', p
    assert 'panicked at tests/video.rs:92:5: no new frames' in p['video'][1], p
    assert parse_cargo_test('video: first frame after 1ms\nvideo: ok\n')['video'] == ('pass', 'ok')
    child = "video: skipped, GStreamer can't play video here: none\nerror: test failed, to rerun pass `--test video`\n"
    assert parse_cargo_test(child)['video'][0] == 'fail'  # a Linux child's skip, then the parent failed
    broken = "error[E0425]: cannot find value `x` in this scope\n  --> src/song.rs:10:5\n   |\n" \
             "error: could not compile `worship-badi` (bin \"worship-badi\" test) due to 1 previous error\n"
    p = parse_cargo_test(broken)
    assert p['compile_errors'] == ['error[E0425]: cannot find value `x` in this scope --> src/song.rs:10:5'], p
    assert p['video'] == ('skip', 'did not run (build failed)'), p


def test_video_runs_when_its_code_changed() -> None:
    for path in ('src/video.rs', 'src/video_windows.rs', 'src/video_frame.rs', 'tests/video.rs', 'Cargo.lock'):
        assert video_changed(['README.md', path]), path
    assert not video_changed([]) and not video_changed(['src/settings/video_page.rs', 'src/song.rs', 'site/Cargo.toml'])
    assert video_changed(None)  # git can't say what changed: run it


def test_clippy_parser() -> None:
    found = parse_clippy(sample('clippy-warning.jsonl'))
    assert [(d['lint'], d['at']) for d in found] == [('clippy::clone_on_copy', 'src/chords.rs:111')], found
    assert 'clone' in found[0]['message'] and found[0]['rendered'].startswith('error: using `clone`'), found
    assert parse_clippy('{"reason":"build-finished","success":true}\nnot json\n') == []


def test_perf_parser() -> None:
    text = '\n'.join([
        'running 3 tests',
        'PERF {"name":"song_search_title_3000","unit":"us","median":412.5,"min":398.1,"p95":455.0,"n":200}',
        'test operator::perf_render ... PERF {"name":"slide_render","unit":"ms","median":2.5,"min":2.1,"p95":3,"n":50}',
        'PERF {"name":"broken","unit":"us","median":}',
        'PERF {"name":"no_median","unit":"us","min":1}',
        'PERFORMANCE is fine, PERF without braces',
        'test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 300 filtered out; finished in 9.1s',
    ])
    metrics, bad = parse_perf(text)
    assert metrics == {'song_search_title_3000': [412.5, 398.1, 'us'], 'slide_render': [2.5, 2.1, 'ms']}, metrics
    assert len(bad) == 2 and bad[0].startswith('PERF {"name":"broken"'), bad


def test_tree_and_source() -> None:
    tree = 'worship-badi v0.1.2 (/checkout)\nanyhow v1.0.105\ngpui-pre-reqwest v0.12.15\nhyper v1.13.1\nhyper v1.13.1 (*)\n'
    assert network_crates(tree_packages(tree)) == ['gpui-pre-reqwest v0.12.15', 'hyper v1.13.1']
    assert duplicate_crates('bitflags v1.3.2\n\nbitflags v2.13.2\n\ndirs v5.0.1\n\nzip v8.6.0\n') == ['bitflags']
    code = ('// unsafe in a comment, x.unwrap() too\nfn a() { unsafe { b() }.unwrap(); c.expect("x"); }\n'
            'fn unsafe_name() {} // shortcut: one pass, upgrade when it matters\n'
            '#[cfg(test)]\npub fn helper() { d.unwrap(); }\n'
            '#[cfg(test)]\n#[allow(dead_code)]\nmod tests {\n    #[test]\n    fn t() { e.unwrap(); unsafe {} }\n}\n')
    files = {'src/a.rs': code, 'src/b.rs': 'fn x() {}\n', 'src/c/tests.rs': '#[test]\nfn y() { z.unwrap(); }\n'}
    m, largest = source_metrics(files)
    assert (m['src.unsafe'], m['src.unwrap'], m['src.expect'], m['src.shortcuts']) == (1, 2, 1, 1), m
    assert (m['tests.count'], m['src.untested_files'], largest, m['src.largest_file']) == (2, 1, 'src/a.rs', 11), m
    # `#[cfg(test)] mod perf;` names a test-only file and does not cut the file that declares it
    files = {'src/main.rs': '#[cfg(test)]\nmod perf;\nfn main() { a.unwrap(); }\n', 'src/perf.rs': 'fn p() { b.unwrap(); }\n'}
    assert source_metrics(files)[0]['src.unwrap'] == 1


def test_comparison_rules() -> None:
    def verdicts(now, base_values, ran=frozenset({'perf', 'static'})):
        recs = [{'suite': 'bench', 'metrics': v} for v in base_values]
        cmp = compare(now, baseline(recs, 'bench')[1], set(ran))
        return {k: [c['name'] for c in v] for k, v in cmp.items() if v}
    us = lambda m: [m * 1.1, m, 'us']  # noqa: E731
    assert verdicts({'t': us(530)}, [{'t': us(412.5)}]) == {'regressed': ['t']}  # +28%, +117 µs
    assert verdicts({'t': us(400)}, [{'t': us(530)}]) == {'improved': ['t']}
    assert verdicts({'t': us(450)}, [{'t': us(412.5)}]) == {}  # +9%: within tolerance
    assert verdicts({'t': us(20)}, [{'t': us(10)}]) == {}  # +100% but +10 µs: below the floor
    assert verdicts({'t': [1, 200000, 'ns']}, [{'t': [1, 100000, 'ns']}]) == {'regressed': ['t']}  # 100 µs -> 200 µs
    assert verdicts({'app_binary_bytes': 1030}, [{'app_binary_bytes': 1000}]) == {'regressed': ['app_binary_bytes']}  # +3%
    assert verdicts({'app_binary_bytes': 1010}, [{'app_binary_bytes': 1000}]) == {}  # +1%
    assert verdicts({'app_binary_bytes': 950}, [{'app_binary_bytes': 1000}]) == {'improved': ['app_binary_bytes']}
    assert verdicts({'src.unwrap': 121}, [{'src.unwrap': 120}]) == {'regressed': ['src.unwrap']}
    assert verdicts({'src.unwrap': 119}, [{'src.unwrap': 120}]) == {'improved': ['src.unwrap']}
    assert verdicts({'src.unwrap': 120}, [{'src.unwrap': 120}]) == {}
    assert verdicts({'src.lines': 90000}, [{'src.lines': 100}]) == {}  # informational: never flagged
    assert verdicts({'t2': us(5), 'src.lines': 1}, [{'t': us(5)}]) == {'new': ['t2'], 'gone': ['t']}
    assert verdicts({}, [{'src.unwrap': 1}], ran={'test'}) == {}  # static didn't run: not gone
    assert verdicts({'src.unwrap': 1}, [{'src.unwrap': 1, 'docs.errors': 0}], ran=set(STEPS)) == {}  # older records
    five = [{'t': us(v)} for v in (400, 410, 4000, 405, 415)]  # one outlier: the median ignores it
    assert verdicts({'t': us(420)}, five) == {}
    assert baseline([{'suite': 'bench', 'metrics': m} for m in five], 'bench')[1]['t'][0] == 410
    assert len(five) == BASELINE_RECORDS and baseline([{'suite': 'bench', 'metrics': {}}] * 9, 'bench')[0] == 5
    cal = lambda m: {'calibration_a': us(m), 't': us(900), 'calibration_b': us(600), 'u': us(900)}  # noqa: E731
    assert verdicts(cal(600), [cal(600) | {'t': us(400), 'u': us(400)}]) == {'regressed': ['t', 'u']}
    assert verdicts(cal(700), [cal(600) | {'t': us(400), 'u': us(400)}]) == {'regressed': ['u'], 'busy': ['a']}
    assert verdicts({'app_startup_ms': 150}, [{'app_startup_ms': 120}], ran={'app'}) == {'regressed': ['app_startup_ms']}
    assert verdicts({'app_startup_ms': 130}, [{'app_startup_ms': 120}], ran={'app'}) == {}  # +8%: its tolerance is 20%
    assert verdicts({}, [{'app_startup_ms': 120}], ran={'perf'}) == {}  # bench --only perf: the app step didn't run
    assert verdicts({'package_write': us(900)}, [{'package_write': us(400)}]) == {}  # informational
    # the app's render counts: a ratchet per view, but the output's per Next is the fade's frames
    assert verdicts({'app_renders_next_center': 2}, [{'app_renders_next_center': 1}], ran={'app'}) == {'regressed': ['app_renders_next_center']}
    assert verdicts({'app_renders_next_output': 90}, [{'app_renders_next_output': 41}], ran={'app'}) == {}
    assert kind_of('app_renders_timer_stage_per_s', 1) == 0.25 and kind_of('app_idle_display_cpu_pct', 0.2) == 0.30
    # a metric renamed since: gone once, at the rename, then forgotten with the next record
    renamed = [{'old': us(5), 'kept': us(5)}] * 4
    assert verdicts({'new': us(5), 'kept': us(5)}, renamed) == {'new': ['new'], 'gone': ['old']}
    assert verdicts({'new': us(5), 'kept': us(5)}, renamed + [{'new': us(5), 'kept': us(5)}]) == {}
    assert baseline([], 'bench') == (0, {})
    assert fastest({'t': [9, 8, 'us'], 'u': [5, 4, 'us'], 'n': 3}, {'t': [7, 6, 'us'], 'u': [6, 5, 'us'], 'n': 9}) == \
        {'t': [7, 6, 'us'], 'u': [5, 4, 'us'], 'n': 3}
    assert change('t', 'time', 400.0, 530.0, us(530))['text'] == 't 400us -> 530us (+32.5%)'
    assert change('src.unwrap', 'ratchet', 120, 122, 122)['text'] == 'src.unwrap 120 -> 122 (+2)'
    # an informational time in ms is printed in ms, not in the µs it is compared in
    assert shown('package_write', [3, 2.5, 'ms']) == '2.5ms' and shown('t', [3, 2.5, 'ms']) == '2.5ms'
    assert shown('src.lines', 7) == '7' and shown('app_binary_bytes', 1030) == '1030'
    assert change('package_write', 'info', 2000.0, 3000.0, [3, 3, 'ms'])['text'] == 'package_write 2 -> 3 (+1)'
    assert change('t', 'time', 2000.0, 3000.0, [3, 3, 'ms'])['text'] == 't 2ms -> 3ms (+50.0%)'
    # a run with a failed gate is never recorded, whatever else is true; then a busy machine; then the tree
    assert record_refusal({'test': 'pass', 'video': 'skip'}, False, '') == ''
    assert record_refusal({'test': 'fail', 'app': 'fail', 'clippy': 'pass'}, True, 'dirty').startswith('test, app failed')
    assert 'busy' in record_refusal({'bench': 'pass'}, True, 'dirty') and record_refusal({}, False, 'dirty') == 'dirty'


def test_records_and_machine() -> None:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / 'records' / 'm.jsonl'
        rec = {'v': 1, 'suite': 'check', 'metrics': {'src.unwrap': 3, 't': [1.5, 1.2, 'us']}, 'gates': {'test': 'pass'}}
        append_record(path, rec)
        path.write_text(path.read_text(encoding='utf-8') + '<<<<<<< HEAD', encoding='utf-8')  # cut line, no newline
        append_record(path, dict(rec, suite='bench'))
        assert load_records(path) == [rec, dict(rec, suite='bench')], load_records(path)
    porcelain = (' M src/main.rs\n?? .agents/skills/quality/records/macos-arm64-abc123.jsonl\n'
                 ' M .agents/skills/quality/records/linux-x86_64-def456.jsonl\n?? .DS_Store\nR  a.rs -> b.rs\n')
    assert dirty_paths(porcelain) == ['src/main.rs', 'b.rs'], dirty_paths(porcelain)
    assert dirty_paths('') == [] and dirty_paths('?? .agents/skills/quality/records/\n') == []
    a = machine_id('darwin', 'arm64', 'Studio-Mac')
    assert a == machine_id('darwin', 'arm64', 'studio-mac ') and re.fullmatch(r'macos-arm64-[0-9a-f]{6}', a), a
    assert 'studio' not in a and machine_id('darwin', 'arm64', 'other') != a
    assert machine_id('win32', 'AMD64', 'pc').startswith('windows-x86_64-')
    assert machine_id('linux', 'aarch64', 'vm').startswith('linux-arm64-')
    res = {'time': 't', 'commit': 'c', 'branch': 'b', 'suite': 'check', 'rustc': 'r', 'machine': machine_label(),
           'seconds': 1, 'gates': {}, 'metrics': {}, 'labels': {'src.largest_file': 'src/db.rs'}}
    line = json.dumps(make_record(res))
    for secret in {platform.node(), str(Path.home()), str(ROOT)} - {''}:
        assert secret not in line, f'{secret!r} would be written to a public record'


def cmd_selftest(args) -> int:
    start = time.monotonic()
    tests = [f for name, f in sorted(globals().items()) if name.startswith('test_') and callable(f)]
    failures = []
    for test in tests:
        try:
            test()
        except Exception as e:  # noqa: BLE001 - report every failing test, not just the first
            failures.append(f'{test.__name__}: {type(e).__name__}: {clip(str(e), 300)}')
    secs = time.monotonic() - start
    res = {'verdict': 'FAIL' if failures else 'PASS', 'tests': len(tests), 'failures': failures,
           'seconds': round(secs, 3), 'exit': 1 if failures else 0}
    passed = len(tests) - len(failures)
    emit(args, res, failures + [f"QA selftest: {res['verdict']} ({passed}/{len(tests)} tests) in {secs:.2f}s"])
    return res['exit']


def main(argv: list[str]) -> int:
    for stream in (sys.stdout, sys.stderr):  # a Windows pipe defaults to the ANSI code page
        if hasattr(stream, 'reconfigure'):
            stream.reconfigure(encoding='utf-8', errors='replace')
    parser = argparse.ArgumentParser(prog='qa.py', description=__doc__.split('\n\n')[0])
    sub = parser.add_subparsers(dest='cmd', required=True)
    common = argparse.ArgumentParser(add_help=False)
    common.add_argument('--json', action='store_true', help='one JSON object on stdout, nothing else')
    p = sub.add_parser('check', parents=[common], help='the gates and the static health metrics')
    p.add_argument('--only', help=f"comma-separated steps: {','.join(STEPS)}")
    p.add_argument('--full', action='store_true', help='the video test too, whatever changed (--record implies it)')
    p.add_argument('--record', action='store_true', help='append the run to this machine\'s records (clean tree only)')
    p.add_argument('--strict', action='store_true', help='a regression fails the run')
    p = sub.add_parser('bench', parents=[common], help='the perf_ benchmarks and the whole-app measurements')
    p.add_argument('--only', help='comma-separated steps: perf,app')
    p.add_argument('--record', action='store_true', help='append the run to this machine\'s records (clean tree only)')
    p.add_argument('--strict', action='store_true', help='a regression fails the run')
    p = sub.add_parser('e2e', parents=[common], help='the scripted end-to-end scenarios in the real app')
    p.add_argument('--only', help='comma-separated scenario names')
    p.add_argument('--jobs', type=int, help='scenarios at a time, but for those marked alone (default: by machine)')
    p.add_argument('--record', action='store_true', help='append the run to this machine\'s records (clean tree only)')
    p.add_argument('--strict', action='store_true', help='a regression fails the run')
    p = sub.add_parser('compare', parents=[common], help='last runs vs baseline, or two records (sha, ref, -1, -2)')
    p.add_argument('refs', nargs='*')
    p.add_argument('--strict', action='store_true', help='a regression exits 1')
    p = sub.add_parser('history', parents=[common], help='the last recorded values of one metric')
    p.add_argument('metric')
    p.add_argument('-n', type=int, default=10)
    sub.add_parser('selftest', parents=[common], help="the tool's own tests")
    args = parser.parse_args(argv)
    try:
        if args.cmd == 'selftest':
            return cmd_selftest(args)
        if not (ROOT / 'Cargo.toml').exists():
            raise Unusable(f'{ROOT} is not a Worship Badi checkout')
        if args.cmd == 'e2e':
            global E2E_ONLY, E2E_JOBS
            E2E_JOBS = args.jobs
            E2E_ONLY = [s.strip() for s in args.only.split(',') if s.strip()] if args.only else None
            return run_suite(args, 'e2e', ['e2e'])
        if args.cmd in SUITES:
            global CHECK_FULL
            CHECK_FULL = args.cmd == 'check' and (args.full or args.record)
            all_steps = SUITES[args.cmd]
            steps = [s.strip() for s in (args.only or ','.join(all_steps)).split(',') if s.strip()]
            unknown = [s for s in steps if s not in all_steps]
            if unknown or not steps:
                raise Unusable(f"unknown step {', '.join(unknown) or '(none)'}; steps: {','.join(all_steps)}")
            return run_suite(args, args.cmd, [s for s in all_steps if s in steps])
        if args.cmd == 'compare':
            return cmd_compare(args)
        return cmd_history(args)
    except Unusable as e:
        if getattr(args, 'json', False):
            print(json.dumps({'verdict': 'ERROR', 'exit': 2, 'error': str(e)}))
        else:
            print(f'QA {args.cmd}: ERROR, {e}')
        return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

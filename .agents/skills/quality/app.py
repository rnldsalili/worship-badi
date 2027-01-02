#!/usr/bin/env python3
"""Drive the real Worship Badi app through its QA channel (the protocol: top of src/qa.rs).

Usage, from anywhere in the checkout (`python -I` on Windows); how to use it: E2E.md beside this file.
    python3 -I .agents/skills/quality/app.py start [--release] [--library PATH] [--seed NAMES]
    python3 -I .agents/skills/quality/app.py send LINE [LINE…] [--wait FIELD=VALUE…] [--timeout S]
    python3 -I .agents/skills/quality/app.py state [FIELD…] | wait FIELD=VALUE… [--timeout S] | shot [WINDOW] | stop [--keep]
    python3 -I .agents/skills/quality/app.py e2e [--only NAME…] [--jobs N] | measure | selftest
Every command but e2e, measure and selftest takes --session NAME. As a library: App, suite_e2e, suite_app.
"""

from __future__ import annotations

import argparse
import contextlib
import gzip
import http.client
import io
import itertools
import json
import math
import os
import random
import re
import shutil
import signal
import socket
import sqlite3
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import wave
import zipfile
import zlib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
TARGET = ROOT / os.environ.get('CARGO_TARGET_DIR', 'target')  # as qa.py: an absolute CARGO_TARGET_DIR replaces ROOT
HOME = TARGET / 'qa' / 'app'
# Fields that change on their own (frames drawn) or with every line: left out of a diff.
NOISE = ('seq', 'line_ms', 'draws_ms', 'output_renders', 'transition_frames', 'transition_ms', 'transition_max_gap_ms', 'transition_gaps_ms',
         'renders', 'key_operator_ms', 'key_render_ms', 'key_present_ms')
# Window titles, which `shot` picks by. The driver starts the app in English (`ui_language`).
TITLES = {'operator': 'Worship Badi', 'settings': 'Settings', 'stage': 'Stage display', 'output': 'QA Output'}
WINDOW_OUTPUT = json.dumps([{'name': TITLES['output'], 'target': 'window', 'enabled': True, 'look': 'Full'}])
# With one display it opens as a 960×540 window on it, with none of a capture window's extra drawing.
DISPLAY_OUTPUT = json.dumps([{'name': TITLES['output'], 'target': {'display': None}, 'enabled': True, 'look': 'Full'}])
# `grab` reads a window's pixels here. An output doesn't draw per video frame here either: the system shows the video.
PIXELS = sys.platform in ('darwin', 'win32')
# How many scenarios run at once. One where a new window comes over the others (Windows) or takes the keyboard (Linux).
JOBS = max(1, min(4, (os.cpu_count() or 1) // 2)) if sys.platform == 'darwin' else 1

# Seconds a slide of a loop stays up while its file is replaced: a debug build can take over 10 s to draw the new pages there.
OLD_SLIDE = 18 if sys.platform == 'win32' else 0
# Seconds a wait lasts: longer than such a slide.
PATIENCE = 45 if sys.platform == 'win32' else 10

class QaError(Exception):
    """The driver or the app failed; the message is what to print."""




def detached() -> dict:
    """Popen arguments for a process that outlives this one."""
    if os.name == 'nt':
        # No console of its own (a child console app would otherwise open one) and no Ctrl+C from ours.
        return {'creationflags': subprocess.CREATE_NO_WINDOW | subprocess.CREATE_NEW_PROCESS_GROUP}
    return {'start_new_session': True}


def take_turn():
    """Waits until no other run on this machine (another checkout's) has its app in front, then has the turn until the
    returned file is closed or this process ends. Two apps that come to the front cover and redraw each other."""
    if os.name == 'nt':
        return None  # no turns on Windows
    import fcntl
    turn = open(Path(tempfile.gettempdir()) / 'worship-badi-qa-front.lock', 'w')
    fcntl.flock(turn, fcntl.LOCK_EX)
    return turn


def alive(pid: int) -> bool:
    """Some process has this pid now. Whether it is the one a session started: `born`."""
    if os.name == 'nt':
        return born(pid) is not None  # os.kill(pid, 0) would end the process on Windows
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:  # someone else's process
        return True
    return True


def born(pid: int) -> str | None:
    """When process `pid` started, as text that stays the same while it runs; None when no process has that pid
    (or it has ended and waits for its parent). A pid alone does not name a process: once one ends, the OS gives
    its number to another, so a pid kept in a file is checked against this before it is waited for or killed."""
    if os.name == 'nt':
        import ctypes
        from ctypes import wintypes

        k = ctypes.WinDLL('kernel32')
        # Typed: ctypes' default int cuts a 64-bit handle short.
        k.OpenProcess.restype = wintypes.HANDLE
        k.OpenProcess.argtypes = (wintypes.DWORD, wintypes.BOOL, wintypes.DWORD)
        k.WaitForSingleObject.argtypes = (wintypes.HANDLE, wintypes.DWORD)
        k.GetProcessTimes.argtypes = (wintypes.HANDLE,) + (ctypes.POINTER(wintypes.FILETIME),) * 4
        k.CloseHandle.argtypes = (wintypes.HANDLE,)
        handle = k.OpenProcess(0x101000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION and SYNCHRONIZE
        if not handle:
            return None
        try:
            times = [wintypes.FILETIME() for _ in range(4)]
            # Not its exit code: it has one a moment before its instance pipe is gone.
            if k.WaitForSingleObject(handle, 0) != 0x102:  # WAIT_TIMEOUT
                return None
            if not k.GetProcessTimes(handle, *(ctypes.byref(t) for t in times)):
                return None
            return str(times[0].dwHighDateTime << 32 | times[0].dwLowDateTime)  # created
        finally:
            k.CloseHandle(handle)
    if sys.platform.startswith('linux'):
        try:
            # /proc/<pid>/stat after the name: the state, and as its 20th field the start in clock ticks since the boot.
            stat = Path(f'/proc/{pid}/stat').read_text(encoding='utf-8', errors='replace').rpartition(')')[2].split()
            boot = Path('/proc/sys/kernel/random/boot_id').read_text(encoding='utf-8').strip()
            return None if stat[0] == 'Z' else f'{boot} {stat[19]}'
        except (OSError, IndexError):
            return None
    try:  # macOS: `S    Mon Dec 14 10:00:00 2026`, the same text whatever the caller's language and time zone
        done = subprocess.run(['ps', '-o', 'stat=,lstart=', '-p', str(pid)], capture_output=True, text=True, timeout=10,
                              env=dict(os.environ, LC_ALL='C', TZ='UTC'))
    except (OSError, subprocess.TimeoutExpired):
        return None
    state, _, start = done.stdout.strip().partition(' ')
    return None if state.startswith('Z') else start.strip() or None


def kill(pid: int) -> None:
    """Ends one process by pid; never by name (other copies of the app belong to other people)."""
    try:
        os.kill(pid, getattr(signal, 'SIGKILL', signal.SIGTERM))  # Windows: TerminateProcess
    except OSError:
        pass


def usage(pid: int) -> tuple[float, float, float | None]:
    """(CPU seconds used so far, resident memory in MB, wake-ups so far or None), read from outside the process.
    Wake-ups: macOS counts the times its threads were woken from idle (by a timer or an interrupt); Linux has no such
    count, so it gives every thread's context switches; Windows gives none (no cheap per-process count)."""
    if os.name == 'nt':
        script = f'$p = Get-Process -Id {pid}; "$($p.TotalProcessorTime.TotalSeconds) $($p.WorkingSet64)"'
        cpu, rss = run(['powershell', '-NoProfile', '-Command', script]).replace(',', '.').split()
        return float(cpu), int(rss) / 2**20, None
    if sys.platform.startswith('linux'):
        # ps there counts CPU in whole seconds. /proc/<pid>/stat after the name: utime and stime are its 12th
        # and 13th numbers (clock ticks), rss its 22nd (pages).
        try:
            stat = Path(f'/proc/{pid}/stat').read_text(encoding='utf-8', errors='replace').rpartition(')')[2].split()
            switches = 0
            for task in Path(f'/proc/{pid}/task').iterdir():
                for line in (task / 'status').read_text(encoding='utf-8', errors='replace').splitlines():
                    if line.startswith(('voluntary_ctxt_switches:', 'nonvoluntary_ctxt_switches:')):
                        switches += int(line.split()[1])
        except OSError:
            raise QaError(f'process {pid} is gone') from None
        ticks, pages = int(stat[11]) + int(stat[12]), int(stat[21])
        return ticks / os.sysconf('SC_CLK_TCK'), pages * os.sysconf('SC_PAGE_SIZE') / 2**20, switches
    import ctypes

    timebase = (ctypes.c_uint32 * 2)()  # its times are in mach ticks (on arm64 not nanoseconds): numer, denom
    ctypes.CDLL('/usr/lib/libSystem.B.dylib').mach_timebase_info(ctypes.byref(timebase))
    user, system, idle_wakeups, interrupt_wakeups, _, _, resident, _ = rusage(pid)
    return (user + system) * timebase[0] / timebase[1] / 1e9, resident / 2**20, idle_wakeups + interrupt_wakeups


def rusage(pid: int) -> list[int]:
    """macOS: proc_pid_rusage (libproc), exact to the nanosecond where ps gives hundredths of a second. User time, system
    time, idle wake-ups, interrupt wake-ups, pageins, wired, resident and physical footprint."""
    import ctypes

    info = (ctypes.c_uint64 * 20)()  # rusage_info_v2: a 16-byte uuid, then 64-bit counters
    if ctypes.CDLL('/usr/lib/libSystem.B.dylib').proc_pid_rusage(pid, 2, ctypes.byref(info)) != 0:  # RUSAGE_INFO_V2
        raise QaError(f'process {pid} is gone')
    return info[2:10]


def footprint(pid: int) -> float:
    """Memory in MB with the graphics memory that resident memory leaves out (macOS: what Activity Monitor shows).
    Elsewhere resident memory."""
    return rusage(pid)[7] / 2**20 if sys.platform == 'darwin' else usage(pid)[1]


def windows(pid: int) -> list[dict]:
    """The app's windows as {id, title, x, y, w, h}, on macOS also `hidden` (why it may not be drawn, or
    None; a display output floats over the others); raises QaError saying what is missing."""
    if sys.platform == 'darwin':
        script = (
            "ObjC.import('CoreGraphics');"
            'const list = (on, all) => ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(on, 0))).filter(w => all || w.kCGWindowLayer == 0);'
            # On screen, front to back: the name of another app's window in front of all of `b`, if any.
            'const front = list(1), box = w => w.kCGWindowBounds;'
            'const over = (a, b) => a.X <= b.X && a.Y <= b.Y && a.X + a.Width >= b.X + b.Width && a.Y + a.Height >= b.Y + b.Height;'
            f'const cover = w => {{ if (w.kCGWindowLayer) return null; const i = front.findIndex(o => o.kCGWindowNumber == w.kCGWindowNumber);'
            f' const c = front.slice(0, i < 0 ? 0 : i).find(o => o.kCGWindowOwnerPID != {pid} && over(box(o), box(w)));'
            ' return i < 0 ? "not on screen" : c ? "covered by " + c.kCGWindowOwnerName : null; };'
            f'JSON.stringify(list(0, true).filter(w => w.kCGWindowOwnerPID == {pid}).map(w => ('
            '{id: w.kCGWindowNumber, title: w.kCGWindowName === undefined ? null : w.kCGWindowName,'
            ' x: box(w).X, y: box(w).Y, w: box(w).Width, h: box(w).Height, hidden: cover(w), layer: w.kCGWindowLayer})))'
        )
        found = json.loads(run(['osascript', '-l', 'JavaScript', '-e', script]))
        # macOS hides other apps' window titles from a process without the permission.
        if found and all(w['title'] is None for w in found):
            raise QaError(
                'no Screen Recording permission: allow the terminal or agent app that runs this in '
                'System Settings > Privacy & Security > Screen & System Audio Recording, then restart it'
            )
        return found
    if os.name == 'nt':
        return json.loads(run(['powershell', '-NoProfile', '-Command', WINDOWS_LIST.replace('PID', str(pid))]) or '[]')
    if hyprland():
        clients = json.loads(run(['hyprctl', 'clients', '-j']))
        return [
            {'id': c['address'], 'title': c['title'], 'x': c['at'][0], 'y': c['at'][1], 'w': c['size'][0], 'h': c['size'][1]}
            for c in clients
            if c['pid'] == pid
        ]
    if shutil.which('xdotool'):
        ids = run(['xdotool', 'search', '--onlyvisible', '--pid', str(pid)], ok=(0, 1)).split()  # 1: none matched
        return [{'id': i, 'title': run(['xdotool', 'getwindowname', i]).strip(), 'x': 0, 'y': 0, 'w': 0, 'h': 0} for i in ids]
    raise QaError('no way to list windows here: needs a Hyprland session with hyprctl, or xdotool (X11)')


def hidden(pid: int, which: str, title: str | None = None) -> str | None:
    """Why a window may not be drawn (`windows`): asked on macOS only, elsewhere a covered one is drawn too."""
    return pick_window(windows(pid), which, title)['hidden'] if sys.platform == 'darwin' else None


def hyprland() -> bool:
    """This is a Hyprland session (the tool being installed does not say so) and it can be asked."""
    return bool(os.environ.get('HYPRLAND_INSTANCE_SIGNATURE') and shutil.which('hyprctl'))


def capture(window: dict, out: Path) -> None:
    if sys.platform == 'darwin':
        run(['screencapture', '-x', '-o', '-l', str(window['id']), str(out)])  # no sound, no shadow
    elif os.name == 'nt':
        script = WINDOWS_SHOT.replace('HWND', str(window['id'])).replace('OUT', str(out).replace("'", "''"))
        run(['powershell', '-NoProfile', '-Command', script])
    elif hyprland():  # its window ids are addresses, which no X11 tool takes
        if not shutil.which('grim'):
            raise QaError('no screenshot tool here: a Hyprland session needs grim')
        # grim copies that part of the screen, so the window must be visible on the active workspace.
        run(['grim', '-g', f"{window['x']},{window['y']} {window['w']}x{window['h']}", str(out)])
    elif shutil.which('import'):
        run(['import', '-window', str(window['id']), str(out)])  # ImageMagick, X11
    else:
        raise QaError('no screenshot tool here: needs ImageMagick import (X11), or grim in a Hyprland session')
    if not out.is_file() or out.stat().st_size == 0:
        raise QaError(f'the screenshot tool wrote nothing to {out}')


# PowerShell for Windows. EnumWindows by pid; PrintWindow with PW_RENDERFULLCONTENT, which also draws a covered or
# unfocused window. Titles leave as UTF-8 (Windows
# PowerShell writes the OEM code page otherwise). `Aware` makes this thread see real pixels, as the
# per-monitor-aware app does: unaware, a scaled display reports a smaller window than is drawn. `Frame` is the window as seen: GetWindowRect adds the invisible border a resizable window is
# dragged by (8 pixels left, right and below at 100%), which PrintWindow draws black.
WINDOWS_API = r'''
try { [Console]::OutputEncoding = [Text.Encoding]::UTF8 } catch {}
Add-Type -ReferencedAssemblies System.Drawing @"
using System; using System.Text; using System.Runtime.InteropServices; using System.Collections.Generic;
public static class Wb {
  public delegate bool Each(IntPtr h, IntPtr l);
  [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool EnumWindows(Each e, IntPtr l);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out Rect r);
  [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr dc, uint flags);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr h, int attribute, out Rect r, int size);
  public static Rect Frame(IntPtr h) {
    Rect r; GetWindowRect(h, out r);
    Rect f; if (DwmGetWindowAttribute(h, 9, out f, 16) != 0 || f.R <= f.L || f.B <= f.T) return r;  // DWMWA_EXTENDED_FRAME_BOUNDS
    return f;
  }
  public static void Aware() {
    try { SetThreadDpiAwarenessContext(new IntPtr(-4)); }  // per monitor, v2: Windows 10 1703 and later
    catch (EntryPointNotFoundException) { SetProcessDPIAware(); }
  }
  public static List<object[]> Of(uint pid) {
    Aware();
    var found = new List<object[]>();
    EnumWindows((h, l) => {
      uint p; GetWindowThreadProcessId(h, out p);
      if (p == pid && IsWindowVisible(h)) {
        var s = new StringBuilder(512); GetWindowText(h, s, 512); Rect r = Frame(h);
        found.Add(new object[] { h.ToInt64(), s.ToString(), r.L, r.T, r.R - r.L, r.B - r.T });
      }
      return true;
    }, IntPtr.Zero);
    return found;
  }
}
"@
'''
WINDOWS_LIST = WINDOWS_API + r'''
$rows = @([Wb]::Of(PID) | ForEach-Object { @{ id = $_[0]; title = $_[1]; x = $_[2]; y = $_[3]; w = $_[4]; h = $_[5] } })
ConvertTo-Json -Compress -InputObject $rows
'''
WINDOWS_SHOT = WINDOWS_API + r'''
Add-Type -AssemblyName System.Drawing
[Wb]::Aware()
$h = [IntPtr]HWND; $r = New-Object Wb+Rect; [void][Wb]::GetWindowRect($h, [ref]$r); $f = [Wb]::Frame($h)
$bmp = New-Object System.Drawing.Bitmap ($r.R - $r.L), ($r.B - $r.T)
$g = [System.Drawing.Graphics]::FromImage($bmp); $dc = $g.GetHdc()
[void][Wb]::PrintWindow($h, $dc, 2); $g.ReleaseHdc($dc); $g.Dispose()
$seen = New-Object System.Drawing.Rectangle ($f.L - $r.L), ($f.T - $r.T), ($f.R - $f.L), ($f.B - $f.T)
$cut = $bmp.Clone($seen, $bmp.PixelFormat); $bmp.Dispose()
$cut.Save('OUT', [System.Drawing.Imaging.ImageFormat]::Png)
'''


def run(command: list[str], timeout: float = 30, ok: tuple = (0,)) -> str:
    """A helper tool's stdout; QaError with its stderr when it fails (an exit code not in `ok`)."""
    try:
        done = subprocess.run(command, capture_output=True, text=True, encoding='utf-8', errors='replace', timeout=timeout)
    except (OSError, subprocess.TimeoutExpired) as e:
        raise QaError(f'{command[0]}: {e}') from None
    if done.returncode not in ok:
        raise QaError(f'{command[0]} failed ({done.returncode}): {done.stderr.strip()[:300]}')
    return done.stdout




def cpu_seconds(text: str) -> float:
    """ps's `time`: [[dd-]hh:]mm:ss[.cc]."""
    days, _, clock = text.strip().rpartition('-')
    seconds = 0.0
    for part in clock.split(':'):
        seconds = seconds * 60 + float(part)
    return seconds + 86400 * int(days or 0)


def show(value) -> str:
    """A state value on one short line."""
    text = json.dumps(value, ensure_ascii=False)
    return text if len(text) <= 160 else text[:157] + '…' + text[0] * (text[0] == '"')


def diff(before: dict, after: dict, noise: tuple = NOISE) -> list[str]:
    """`field: old -> new` for every field that differs, in the state's order."""
    return [f'{k}: {show(before.get(k))} -> {show(v)}' for k, v in after.items() if k not in noise and before.get(k) != v]


def parse_condition(text: str) -> tuple[str, bool, object]:
    """`field=value` or `field!=value` as (field, equal, value); the value is JSON when it parses, else text."""
    field, sep, value = text.partition('=')
    equal = not field.endswith('!')
    field = field.rstrip('!').strip()
    if not sep or not field:
        raise QaError(f'not FIELD=VALUE or FIELD!=VALUE: {text}')
    try:
        return field, equal, json.loads(value)
    except ValueError:
        return field, equal, value


def unmet(conditions: list[tuple[str, bool, object]], state: dict) -> list[str]:
    """The conditions `state` does not meet, as `field: expected X, is Y`."""
    out = []
    for field, equal, value in conditions:
        if field not in state:
            raise QaError(f'no state field `{field}`; the fields: {" ".join(state)}')
        if (state[field] == value) != equal:
            out.append(f'{field}: expected {"" if equal else "not "}{show(value)}, is {show(state[field])}')
    return out


def conditions_of(expect: dict) -> list[tuple[str, bool, object]]:
    return [(field, True, value) for field, value in expect.items()]


def short(path: Path) -> str:
    """A path as the suites print it: from the checkout root when it is inside, with forward slashes."""
    try:
        return Path(path).relative_to(ROOT).as_posix()
    except ValueError:  # an absolute CARGO_TARGET_DIR
        return Path(path).as_posix()


def leave(path: Path, text: str) -> None:
    """Writes a small file whole: a reader finds the earlier one or this one, never half of it."""
    tmp = path.with_name(path.name + '.tmp')
    tmp.write_text(text, encoding='utf-8')
    for _ in range(50):
        try:
            return os.replace(tmp, path)
        except OSError:  # Windows: a reader has it open just now
            time.sleep(0.01)
    os.replace(tmp, path)


def number_in(path: Path) -> int | None:
    """The whole number a file holds (`exit_code`, `app_pid`); None when there is no such file. One that can't be
    read just now (Windows, while it is replaced) is tried again for a moment."""
    for _ in range(10):
        try:
            return int(path.read_text(encoding='utf-8'))
        except FileNotFoundError:
            return None
        except (OSError, ValueError):
            time.sleep(0.01)
    return None


def new_lines(path: Path, mark: int) -> list[str]:
    """What a log gained after its first `mark` bytes."""
    try:
        with open(path, 'rb') as f:
            f.seek(mark)
            return f.read().decode('utf-8', 'replace').splitlines()
    except OSError:
        return []


def pick_window(found: list[dict], which: str, title: str | None = None) -> dict:
    wanted = title or TITLES[which]
    exact = [w for w in found if w['title'] == wanted] or [w for w in found if wanted.lower() in (w['title'] or '').lower()]
    if not exact and which == 'output' and not title:  # macOS lists a display output (it floats) with no title
        exact = [w for w in found if w.get('layer')]
    if not exact:
        titles = ', '.join(repr(w['title']) for w in found) or 'none'
        raise QaError(f'no window titled {wanted!r} (is it open? `state {which}s_open`…); the app\'s windows: {titles}')
    return max(exact, key=lambda w: w['w'] * w['h'])


def one_page_pdf(rgb: tuple[int, int, int]) -> bytes:
    """A 400×225 pt page of one colour."""
    page = f'{" ".join(f"{c / 255:.3f}" for c in rgb)} rg 0 0 400 225 re f'
    objects = ['<</Type/Catalog/Pages 2 0 R>>', '<</Type/Pages/Kids[3 0 R]/Count 1>>',
               '<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 225]/Contents 4 0 R>>',
               f'<</Length {len(page)}>>stream\n{page}\nendstream']
    out, places = '%PDF-1.4\n', []
    for n, body in enumerate(objects, 1):
        places.append(len(out))
        out += f'{n} 0 obj\n{body}\nendobj\n'
    table = ''.join(f'{at:010} 00000 n \n' for at in places)
    return (f'{out}xref\n0 5\n0000000000 65535 f \n{table}trailer\n<</Size 5/Root 1 0 R>>\nstartxref\n{len(out)}\n%%EOF\n').encode()


def png_size(path: Path) -> tuple[int, int]:
    with open(path, 'rb') as f:
        return struct.unpack('>II', f.read(24)[16:24])


def png(width: int, height: int, rgb: tuple[int, int, int]) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))

    rows = (b'\0' + bytes(rgb) * width) * height
    header = struct.pack('>IIBBBBB', width, height, 8, 2, 0, 0, 0)
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', header) + chunk(b'IDAT', zlib.compress(rows)) + chunk(b'IEND', b'')




def build(release: bool = False) -> Path:
    """The app's binary, built first when cargo finds it missing or stale; cargo's output goes to a log."""
    exe = TARGET / ('release' if release else 'debug') / ('worship-badi' + ('.exe' if os.name == 'nt' else ''))
    cargo = shutil.which('cargo')
    if cargo:
        HOME.mkdir(parents=True, exist_ok=True)
        log = HOME / f'build-{exe.parent.name}.log'
        with open(log, 'wb') as out:
            code = subprocess.call([cargo, 'build'] + ['--release'] * release, cwd=ROOT, stdout=out, stderr=subprocess.STDOUT)
        if code:
            raise QaError(f'cargo build failed ({code}): {log} (on Windows a running session locks the .exe: stop it first)')
    if not exe.is_file():
        raise QaError(f'no binary at {exe} and no cargo on the PATH')
    return exe


def template(exe: Path) -> Path:
    """An empty library made by the app's own migrations, kept until the binary changes: a copy of it
    takes settings (sqlite3) before a launch, with no launch-quit-relaunch."""
    stat = exe.stat()
    stamp = f'{stat.st_mtime_ns} {stat.st_size}'
    db, mark = HOME / f'template-{exe.parent.name}.db', HOME / f'template-{exe.parent.name}.stamp'
    if not (db.is_file() and mark.is_file() and mark.read_text(encoding='utf-8') == stamp):
        app = App(HOME / f'template-{exe.parent.name}-{os.getpid()}.d', exe)
        app.reset()
        app.launch()
        app.stop()
        # backup(): one whole file, whatever the app left in its -wal.
        tmp = db.with_suffix(f'.{os.getpid()}.tmp')
        source, target = sqlite3.connect(app.library), sqlite3.connect(tmp)
        source.backup(target)
        source.close()
        target.close()
        os.replace(tmp, db)
        mark.write_text(stamp, encoding='utf-8')
        shutil.rmtree(app.dir, ignore_errors=True)
    return db


class App:
    """One copy of the app on a scratch library in `dir`, driven through the files in it."""

    def __init__(self, dir: Path, exe: Path, sent: int = 0, pid: int | None = None, marks: dict | None = None,
                 born: str | None = None):
        self.dir, self.exe, self.sent, self.pid = Path(dir), Path(exe), sent, pid
        self.last_hidden: str | None = None  # `hidden` of the window `shot` last took
        # `born(pid)` when the app started, and whether the pid still named that process when last asked.
        self.born, self.same = born, None
        self.library = self.dir / 'library.db'
        self.log = self.dir / 'app.log'
        # Sizes of errors.log and crash.log when the session began: anything after is this session's.
        self.marks = marks or {}
        self.proc: subprocess.Popen | None = None
        self.turn = None  # `take_turn`'s, until `stop`
        self.relaunched = False  # by itself: nobody gets its exit code
        self.wall_ms = 0.0


    @classmethod
    def start(cls, dir: Path, release: bool = False, library: Path | None = None, seed: str = '', detach: bool = False,
              exe: Path | None = None, front: bool = False, turn: bool = False) -> 'App':
        """A fresh scratch folder, a library (a copy of `library`, else empty in English), the seeds, the app
        ready: behind the windows of whoever is working on the machine unless `front`, which waits for its turn
        (`take_turn`), as `turn` alone does for an app that must stay behind the same windows."""
        app = cls(dir, exe or build(release))
        if (front or turn) and not detach:  # a detached app outlives this process, and the turn with it
            app.turn = take_turn()
        app.reset()
        names = [n for part in seed.split(',') for n in SEED_SETS.get(part.strip(), [part.strip()]) if n]
        unknown = [n for n in names if n not in SEEDS]
        if unknown:
            raise QaError(f'no seed {unknown[0]!r}; the seeds: {" ".join([*SEEDS, *SEED_SETS])}')
        if library:
            shutil.copy2(library, app.library)
            if (Path(library).parent / 'media').is_dir():
                shutil.copytree(Path(library).parent / 'media', app.dir / 'media')
            # The copy still names its owner's backup folder: an automatic backup would put the scratch library
            # there and prune a real one. (The app starts none under the channel either: src/main.rs.)
            app.settings(auto_backup='off')
        else:
            shutil.copy2(template(app.exe), app.library)
            app.settings(ui_language='en')
        for name in names:
            before = SEEDS[name][0]
            if callable(before):
                before(app)
            elif before:
                app.settings(**before)
        app.launch(detach, front)
        try:
            for name in names:
                if SEEDS[name][1]:
                    SEEDS[name][1](app)
        except BaseException:  # a seed that fails (or Ctrl+C) must not leave its app running
            app.stop(2)
            raise
        return app

    def reset(self) -> None:
        # Windows: a process that has just ended can hold its folder a moment longer.
        for _ in range(50):
            shutil.rmtree(self.dir, ignore_errors=True)
            if not self.dir.exists():
                break
            time.sleep(0.1)
        else:
            raise QaError(f'cannot remove {self.dir}: something still has it open (a running session? `app.py stop` it)')
        self.dir.mkdir(parents=True)
        self.marks = {}

    def settings(self, **values: str) -> None:
        """Writes rows of the `settings` table. Only while the app is not running: it reads them at launch, but for the
        inbox's, which it reads whenever it looks."""
        db = sqlite3.connect(self.library)
        with db:
            db.executemany('INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)', list(values.items()))
        db.close()

    def launch(self, detach: bool = False, front: bool = False, timeout: float = 30, opened: str | None = None) -> dict:
        """Starts the app on this folder's library and waits until it is ready. Also relaunches a stopped one:
        the commands start again from an empty file, the library and its logs stay. `opened` (not with `detach`):
        the link or file it is started with, as Windows and Linux do for a clicked one."""
        for name in ('commands.txt', 'state.json', 'exit_code', 'app_pid'):
            (self.dir / name).unlink(missing_ok=True)
        (self.dir / 'commands.txt').touch()
        self.sent, self.proc, self.relaunched = 0, None, False
        self._adopt(None)
        env = dict(os.environ, WORSHIP_BADI_QA=str(self.dir), WORSHIP_BADI_DB=str(self.library))
        env.pop('WORSHIP_BADI_QA_FRONT', None)
        if front:
            env['WORSHIP_BADI_QA_FRONT'] = '1'  # it takes the keyboard, and its windows are drawn
        null = subprocess.DEVNULL
        if detach:
            # A supervisor that outlives this call and records the exit code, which only a parent can read. It
            # keeps nothing of the scratch folder open (its cwd, the log): `stop` removes the folder next.
            command = [sys.executable, '-I', str(Path(__file__).resolve()), '_supervise', str(self.exe), str(self.dir)]
            started = time.monotonic()
            subprocess.Popen(command, stdin=null, stdout=null, stderr=null, cwd=self.dir.parent, env=env, **detached())
        else:
            with open(self.log, 'ab') as log:
                started = time.monotonic()
                self.proc = subprocess.Popen([str(self.exe)] + [opened] * bool(opened), stdin=null, stdout=log, stderr=log, cwd=self.dir, env=env)
        hint = (
            f'no state.json after {timeout:g} s: see {self.log}; the app writes it at its window\'s first frame, '
            'which a window that is never drawn (no display, a locked screen, fully covered) never gets'
        )
        try:
            state = self._poll(lambda s: s, timeout, hint, started=True)
        except BaseException:
            # A launch that failed leaves nothing running. An app that hangs before its first frame is known only
            # by the pid its supervisor left, fresh from this launch (a moment after starting it).
            deadline = time.monotonic() + 2
            while not self.proc and time.monotonic() < deadline and not self.pid and self.exit_code() is None:
                self._adopt(number_in(self.dir / 'app_pid'))
                time.sleep(0.01)
            self.stop(min(2, timeout))
            raise
        self.wall_ms = (time.monotonic() - started) * 1000
        self._adopt(state['pid'])
        return state

    def follow_restart(self, *lines: str, timeout: float = 15) -> dict:
        """Sends lines whose last makes the app restart itself (a restore); the first state of the new process."""
        old = self.pid
        with open(self.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as f:
            f.write(''.join(line + '\n' for line in lines))
        deadline = time.monotonic() + timeout
        while (state := self.state() or {}).get('pid', old) == old:
            if self.proc:
                self.proc.poll()  # the new one waits until the old is gone, its zombie too
            if time.monotonic() > deadline:
                raise QaError(f'no other process wrote state.json {timeout:g} s after {lines}')
            time.sleep(0.01)
        self.proc, self.sent, self.relaunched = None, 0, True
        self._adopt(state['pid'])
        return state

    def quit_and_reopen(self, after: float, timeout: float = 15) -> dict:
        """Quits, and starts another process `after` seconds later whether the first has ended or not; its first state."""
        old, before = self.pid, (self.state() or {}).get('seq', 0)
        with open(self.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as f:
            f.write('quit\n')
        # Until then a launch is rightly handed to it, and empties the file. One that quits may not write that it took it.
        deadline = time.monotonic() + 2
        while (self.state() or {}).get('seq', 0) == before and self.exit_code() is None and time.monotonic() < deadline:
            time.sleep(0.002)
        time.sleep(after)
        env = dict(os.environ, WORSHIP_BADI_QA=str(self.dir), WORSHIP_BADI_DB=str(self.library))
        env.pop('WORSHIP_BADI_QA_FRONT', None)
        with open(self.log, 'ab') as log:
            new = subprocess.Popen([str(self.exe)], stdin=subprocess.DEVNULL, stdout=log, stderr=log, cwd=self.dir, env=env)
        deadline = time.monotonic() + timeout
        while (state := self.state() or {}).get('pid', old) == old:
            self.exit_code()  # reaps the first: Linux keeps its pid until then
            if new.poll() is not None:
                raise QaError(f'opened again {after:g} s into the quit, the app ended at once with code {new.poll()}')
            if time.monotonic() > deadline:
                new.kill()
                raise QaError(f'opened again {after:g} s into the quit, the app wrote no state in {timeout:g} s')
            time.sleep(0.01)
        self.proc, self.sent = new, 0
        self._adopt(state['pid'])
        return state

    def _adopt(self, pid: int | None) -> None:
        self.pid, self.born, self.same = pid, born(pid) if pid else None, None

    def ours(self, again: bool = False) -> bool:
        """The pid still names the app this session started, not a process the OS gave the number to after a
        crash or a restart. The OS is asked once per driver process (on macOS it costs a `ps`, too slow for
        a poll), and `again` before a kill."""
        if self.pid is None or not alive(self.pid):
            return False
        if self.same is None or again:
            self.same = self.born is not None and born(self.pid) == self.born
        return self.same


    def state(self) -> dict | None:
        """state.json, or None while there is none. It is renamed into place, so a read sees a whole one;
        a reader that loses the race on Windows tries again."""
        for _ in range(50):
            try:
                return json.loads((self.dir / 'state.json').read_text(encoding='utf-8'))
            except FileNotFoundError:
                return None
            except (OSError, ValueError):
                time.sleep(0.01)
        return None

    def exit_code(self) -> int | None:
        """The exit code once the app has gone; None while it runs (-9 when it is gone without a code)."""
        if self.proc:
            return self.proc.poll()
        code = number_in(self.dir / 'exit_code')
        if code is not None or self.pid is None:
            return code
        return None if self.ours() else -9

    def _poll(self, done, timeout: float, problem, started: bool = False):
        """The first state `done` accepts. `problem` (text, or a function of the last state) says what was
        waited for when the time runs out or the app dies."""
        deadline = time.monotonic() + timeout
        while True:
            state = self.state()
            if state and done(state):
                return state
            code = self.exit_code()
            late = time.monotonic() > deadline
            if late or (code is not None and (started or self.pid is not None)):
                why = problem(state) if callable(problem) else problem
                if code is not None:
                    why = f'the app exited with code {code} ({self.log}) while waiting: {why}'
                raise QaError(why)
            time.sleep(0.01)

    def send(self, *lines: str, wait: dict | list | None = None, timeout: float = PATIENCE, allow_bad: bool = False) -> dict:
        """Appends command lines, waits until the app has taken them (the seq rule) and then for `wait`;
        returns the state. A line the app counted as bad raises, unless `allow_bad`."""
        if any('\n' in line for line in lines):
            raise QaError('a command is one line')
        before = self.state() or {}
        with open(self.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as f:
            f.write(''.join(line + '\n' for line in lines))
        self.sent += len(lines)
        seq = self.sent
        state = self._poll(lambda s: s['seq'] >= seq, timeout, lambda s: f'seq never reached {seq} (is {s and s["seq"]}) after {lines}')
        if state['bad'] > before.get('bad', 0) and not allow_bad:
            raise QaError(f'the app counted {state["bad"] - before.get("bad", 0)} bad line(s); the last: {state["last_bad"]!r}')
        return self.wait(wait, timeout) if wait else state

    def wait(self, expect: dict | list, timeout: float = PATIENCE) -> dict:
        """Waits for fields to take values: {field: value}, or parse_condition's tuples."""
        conditions = conditions_of(expect) if isinstance(expect, dict) else expect
        return self._poll(lambda s: not unmet(conditions, s), timeout, lambda s: f'after {timeout:g} s ' + '; '.join(unmet(conditions, s or {})))

    def shot(self, which: str = 'operator', out: Path | None = None, title: str | None = None, full: bool = False) -> tuple[Path, str | None]:
        """A PNG of one of the app's windows, at one pixel per point unless `full` (macOS; elsewhere as
        captured). Returns its path and, when the picture may be stale, why."""
        # Not in the scratch folder: `stop` removes that, and a picture is often looked at afterwards.
        out = Path(out) if out else HOME / 'shots' / f'{which}-{time.strftime("%H%M%S")}.png'
        out.parent.mkdir(parents=True, exist_ok=True)
        window = pick_window(windows(self.pid), which, title)
        self.last_hidden = window.get('hidden')
        capture(window, out)
        if sys.platform == 'darwin' and not full and png_size(out)[0] > window['w'] > 0:
            run(['sips', '--resampleWidth', str(int(window['w'])), str(out)])
        # Output and stage windows went on drawing while covered whenever it was tried; the others show their last frame.
        stale = which in ('operator', 'settings') and window.get('hidden') and (
            f'{window["hidden"]}: macOS does not redraw a covered window, so this may show an earlier moment '
            'for a true picture `stop`, then `start --front`'
        )
        return out, stale or None


    def stop(self, timeout: float = 10) -> dict:
        """Quits the app (killed only if it will not go: our own child, or a pid that is still the process this
        session started). Returns exit_code, killed, and the lines this session added to errors.log and
        crash.log: a clean run adds none."""
        killed = False
        if self.exit_code() is None:
            with open(self.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as f:
                f.write('quit\n')
            deadline = time.monotonic() + timeout
            while self.exit_code() is None and time.monotonic() < deadline:
                time.sleep(0.01)
            if self.exit_code() is None and (self.proc or self.ours(again=True)):
                self.proc.kill() if self.proc else kill(self.pid)
                killed = True
        if self.proc:
            try:
                self.proc.wait(5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                killed = True
                self.proc.wait(5)
        elif not self.relaunched:
            # The supervisor writes the code a moment after the app is gone.
            deadline = time.monotonic() + 3
            while not (self.dir / 'exit_code').is_file() and time.monotonic() < deadline:
                time.sleep(0.01)
        if self.turn:
            self.turn.close()
        lines = [f'{name}: {line}' for name in ('errors.log', 'crash.log') for line in new_lines(self.dir / name, self.marks.get(name, 0))]
        if os.name == 'nt':  # as the app quits, the window under the pointer gets a last mouse message, which GPUI logs
            lines = [line for line in lines if not re.search('dispatching input for window .*: app was released', line)]
        return {'exit_code': self.exit_code(), 'killed': killed, 'log_lines': lines}

    # -- kept between CLI calls --

    def save(self, name: str) -> None:
        data = {'dir': str(self.dir), 'exe': str(self.exe), 'sent': self.sent, 'pid': self.pid, 'marks': self.marks,
                'born': self.born}
        session_file(name).write_text(json.dumps(data), encoding='utf-8')

    @classmethod
    def load(cls, name: str) -> 'App':
        try:
            data = json.loads(session_file(name).read_text(encoding='utf-8'))
        except (OSError, ValueError):
            raise QaError(f'no session {name!r}: run `app.py start` first') from None
        return cls(Path(data['dir']), Path(data['exe']), data['sent'], data['pid'], data['marks'], data.get('born'))


def session_file(name: str) -> Path:
    if not name or any(c in name for c in '/\\:. '):
        raise QaError(f'a session name is one plain word, not {name!r}')
    return HOME / f'session-{name}.json'


def supervise(exe: str, dir: str) -> int:
    """`start`'s detached child: runs the app as its own child and leaves its pid, then its exit code, beside the
    library. While it waits it has nothing of the folder open (the log is the app's), so the folder can be
    removed the moment the code is there."""
    folder, app = Path(dir), None
    with open(folder / 'app.log', 'ab') as log:
        try:
            app = subprocess.Popen([exe], cwd=dir, stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        except OSError as e:
            log.write(f'cannot start {exe}: {e}\n'.encode('utf-8'))
    if app:
        leave(folder / 'app_pid', str(app.pid))
    leave(folder / 'exit_code', str(app.wait() if app else 127))
    return 0


# Invented or public-domain content only (Amazing Grace 1779, the Doxology 1674, the King James Bible).

SONGS = {
    'Amazing Grace': (
        '[Verse 1]\nAmazing grace how sweet the sound\nThat saved a wretch like me\n\n'
        '[Verse 2]\nTwas grace that taught my heart to fear\nAnd grace my fears relieved\n\n'
        '[Verse 3]\nThrough many dangers toils and snares\nI have already come'
    ),
    'Doxology': '[Verse 1]\nPraise God from whom all blessings flow\nPraise Him all creatures here below',
    'Lantern Road': '[Verse 1]\nThe lantern road runs to the sea\n\n[Chorus]\nCarry the light and walk with me',
}
# (book number, name, chapter, {verse: text}) of the seed Bible "QAV".
VERSES = [
    (1, 'Genesis', 1, {1: 'In the beginning God created the heaven and the earth.'}),
    (19, 'Psalms', 23, {1: 'The LORD is my shepherd; I shall not want.', 2: 'He maketh me to lie down in green pastures.'}),
    (43, 'John', 3, {16: 'For God so loved the world, that he gave his only begotten Son.',
                     17: 'For God sent not his Son into the world to condemn the world.'}),
    (20, 'Proverbs', 20, {9: 'Who can say, I have made my heart clean, I am pure from my sin?'}),
]


def seed_songs(app: App) -> None:
    folder = app.dir / 'seed' / 'songs'
    folder.mkdir(parents=True, exist_ok=True)
    for title, lyrics in SONGS.items():
        (folder / f'{title}.txt').write_text(f'{title}\n\n{lyrics}\n', encoding='utf-8')
    app.send(f'import/{folder}', wait={'songs': len(SONGS)})


def seed_bible(app: App, name: str = 'QAV', verses: list = VERSES) -> None:
    books = ''.join(
        f'<BIBLEBOOK bnumber="{number}" bname="{book}"><CHAPTER cnumber="{chapter}">'
        + ''.join(f'<VERS vnumber="{n}">{text}</VERS>' for n, text in texts.items())
        + '</CHAPTER></BIBLEBOOK>'
        for number, book, chapter, texts in verses
    )
    path = app.dir / 'seed' / f'{name}.xml'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'<?xml version="1.0" encoding="utf-8"?><XMLBIBLE biblename="{name}">{books}</XMLBIBLE>', encoding='utf-8')
    # The import runs in the background: a reference tried before it ends would only warn (an errors.log line).
    app.send(f'import/{path}', wait={'bibles': app.state()['bibles'] + 1})


def full_bible(app: App, name: str = 'Full Bible') -> Path:
    """The file of a Bible as long as a real one, of made-up words, with a rights line and Genesis 1:17 joined with 18.
    John 3:16 is *The sixteenth verse*. An import of it takes seconds."""
    rng = random.Random(7)
    words = [a + b + c for a in ('ba', 'ce', 'du', 'fo', 'gi', 'ha', 'jo', 'ke') for b in ('l', 'mi', 'n', 'ro', 'st') for c in ('a', 'er', 'o', 'u')]
    # As many chapters and nearly as many verses as a real one, but not the real number in each book.
    out = [f'<?xml version="1.0" encoding="utf-8"?><XMLBIBLE biblename="{name}"><INFORMATION><rights>© 2020 Somebody</rights></INFORMATION>']
    for book in range(1, 67):
        out.append(f'<BIBLEBOOK bnumber="{book}" bname="{ {1: "Genesis", 43: "John"}.get(book, f"Book {book}") }">')
        for chapter in range(1, 19):
            out.append(f'<CHAPTER cnumber="{chapter}">')
            for verse in range(1, 27):
                place = (book, chapter, verse)
                if place == (1, 1, 18):
                    continue
                text = 'The sixteenth verse' if place == (43, 3, 16) else ' '.join(rng.choices(words, k=rng.randint(12, 38)))
                last = ' e="18"' if place == (1, 1, 17) else ''
                out.append(f'<VERS vnumber="{verse}"{last}>{text}</VERS>')
            out.append('</CHAPTER>')
        out.append('</BIBLEBOOK>')
    out.append('</XMLBIBLE>')
    path = app.dir / 'seed' / f'{name}.xml.gz'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(gzip.compress(''.join(out).encode(), 1))
    return path


def seed_service(app: App) -> None:
    """A service package: two headers and four items: two songs, one with a
    translation, a custom slide and a picture."""
    songs = [
        {'id': 1, 'title': 'Amazing Grace', 'lyrics': SONGS['Amazing Grace']},
        {'id': 2, 'title': 'Bilingual Hymn', 'lyrics': '[Verse 1]\nHoly holy holy\nLord God Almighty',
         'translation': '[Verse 1]\nSanto santo santo\nSeñor Dios Todopoderoso'},
    ]
    items = [
        {'kind': 'header', 'title': 'Worship'},
        {'kind': 'song', 'song_id': 1, 'title': 'Amazing Grace'},
        {'kind': 'song', 'song_id': 2, 'title': 'Bilingual Hymn'},
        {'kind': 'header', 'title': 'Word'},
        {'kind': 'custom', 'title': 'Welcome', 'text': 'Welcome home\n\nPlease stand', 'theme_id': None},
        {'kind': 'media', 'ids': [1], 'name': 'QA Picture'},
    ]
    media = [{'id': 1, 'name': 'QA Picture', 'kind': 'image', 'file': 'QA Picture.png'}]
    path = app.dir / 'seed' / 'QA Service.wbservice'
    path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(path, 'w') as z:
        z.writestr('manifest.json', json.dumps({'format': 1, 'app_version': '0.0.0', 'exported': '2026-01-01T00:00:00'}))
        z.writestr('service.json', json.dumps({'name': 'QA Service', 'items': items, 'songs': songs, 'media': media}))
        z.writestr('media/QA Picture.png', png(64, 36, (200, 60, 40)))
    app.send(f'import/{path}', wait={'service_items': len(items) - 2})


def seed_overlay(app: App) -> None:
    media = app.dir / 'media'
    media.mkdir(parents=True, exist_ok=True)
    (media / 'QA Overlay.png').write_bytes(png(32, 32, (255, 255, 255)))


def edit_song_theme(app: App, **fields) -> None:
    """Sets fields of the default song theme's JSON (src/theme.rs). Only while the app isn't running."""
    db = sqlite3.connect(app.library)
    with db:
        (theme,) = db.execute("SELECT value FROM settings WHERE key = 'song_theme'").fetchone()
        (data,) = db.execute('SELECT data FROM themes WHERE id = ?', (int(theme),)).fetchone()
        db.execute('UPDATE themes SET data = ? WHERE id = ?', (json.dumps(json.loads(data) | fields), int(theme)))
    db.close()


def make_clip(path: Path, seconds: float, colour: str = '', sound: float = 0) -> None:
    """A 1280×720 30 fps test clip (ffmpeg's testsrc, made as tests/video.rs makes its clips), or one still `colour`,
    whose pixels can be compared. Without sound, or with `sound` seconds of silence."""
    track = ['-f', 'lavfi', '-t', str(sound), '-i', 'anullsrc'] if sound else []
    source = f'color=c={colour}:size=1280x720:rate=30' if colour else 'testsrc=size=1280x720:rate=30'
    path.parent.mkdir(parents=True, exist_ok=True)
    try:
        run(['ffmpeg', '-v', 'error', '-y', '-f', 'lavfi', '-t', str(seconds), '-i', source, *track, '-pix_fmt', 'yuv420p', str(path)],
            timeout=60)
    except QaError as e:
        raise QaError(f'the test clip needs ffmpeg: {e}') from None


def seed_video(app: App, seconds: float = 5) -> None:
    """A looping test clip, `seconds` long, as the default song theme's background."""
    media = app.dir / 'media'
    make_clip(media / 'QA Video.mp4', seconds)
    edit_song_theme(app, background={'Video': 'QA Video.mp4'})  # relative to media/ (src/theme.rs)


def seed_away_video(app: App) -> None:
    """`seed_video`, its file moved to `away.mp4` beside the library."""
    seed_video(app)
    (app.dir / 'media' / 'QA Video.mp4').rename(app.dir / 'away.mp4')


def seed_yellow(app: App) -> None:
    """A still yellow video under dark words, which are lost when they take on its colour."""
    make_clip(app.dir / 'media' / 'QA Yellow.mp4', 2, 'yellow')
    edit_song_theme(app, background={'Video': 'QA Yellow.mp4'}, text_color=0x101010, shadow=None, outline=None)


def seed_colours(app: App) -> None:
    """Still videos: blue behind songs, green behind Bible passages (preset theme 3)."""
    for name, colour in (('Blue', 'blue'), ('Green', '0x00c000')):
        make_clip(app.dir / 'media' / f'QA {name}.mp4', 2, colour)
    edit_song_theme(app, background={'Video': 'QA Blue.mp4'})
    db = sqlite3.connect(app.library)
    with db:
        db.execute("INSERT OR REPLACE INTO settings (key, value) VALUES ('bible_theme', '3')")
        (data,) = db.execute('SELECT data FROM themes WHERE id = 3').fetchone()
        db.execute('UPDATE themes SET data = ? WHERE id = 3', (json.dumps(json.loads(data) | {'background': {'Video': 'QA Green.mp4'}}),))
    db.close()


PHOTOS = {'Red photo': (190, 40, 40), 'Green photo': (40, 150, 60), 'Blue photo': (50, 70, 190), 'Gold photo': (200, 160, 40),
          'Violet photo': (130, 60, 170)}


def seed_photos(app: App, width: int = 4032, height: int = 3024) -> None:
    """A theme for each of `PHOTOS`: a picture (12 megapixels) of one colour as its background."""
    media = app.dir / 'media'
    media.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(app.library)
    with db:
        (theme,) = db.execute("SELECT value FROM settings WHERE key = 'song_theme'").fetchone()
        (data,) = db.execute('SELECT data FROM themes WHERE id = ?', (int(theme),)).fetchone()
        for name, rgb in PHOTOS.items():
            (media / f'{name}.png').write_bytes(png(width, height, rgb))
            look = json.loads(data) | {'background': {'Image': f'{name}.png'}}
            db.execute('INSERT INTO themes (name, data) VALUES (?, ?)', (name, json.dumps(look)))
    db.close()


def seed_away_photo(app: App) -> None:
    """The song theme's background is a red picture whose file is missing: it is `away.png` beside the library."""
    (app.dir / 'media').mkdir(parents=True, exist_ok=True)
    (app.dir / 'away.png').write_bytes(png(1600, 900, PHOTOS['Red photo']))
    edit_song_theme(app, background={'Image': 'QA Photo.png'})


def seed_gif(app: App) -> None:
    """A theme with a moving GIF behind the words: 60 frames of 1280×720, 211 MB decoded."""
    media = app.dir / 'media'
    media.mkdir(parents=True, exist_ok=True)
    try:
        run(['ffmpeg', '-v', 'error', '-y', '-f', 'lavfi', '-i', 'testsrc=size=1280x720:rate=10', '-t', '6', str(media / 'QA.gif')],
            timeout=60)
    except QaError as e:
        raise QaError(f'the test GIF needs ffmpeg: {e}') from None
    db = sqlite3.connect(app.library)
    with db:
        (theme,) = db.execute("SELECT value FROM settings WHERE key = 'song_theme'").fetchone()
        (data,) = db.execute('SELECT data FROM themes WHERE id = ?', (int(theme),)).fetchone()
        look = json.loads(data) | {'background': {'Image': 'QA.gif'}}
        db.execute('INSERT INTO themes (name, data) VALUES (?, ?)', ('GIF', json.dumps(look)))
    db.close()


def seed_long_service(app: App) -> None:
    """15 songs of four verses, no two lines alike, so nearly every slide sets its text at a size of its own."""
    words = ('grace holy river morning light mercy hope a the of and shepherd wonderful everlasting song sing Lord my our to in '
             'we glory').split()
    pick = random.Random(7)
    folder = app.dir / 'seed' / 'long'
    folder.mkdir(parents=True, exist_ok=True)
    line = lambda: ' '.join(pick.choices(words, k=pick.randint(4, 11)))
    for i in range(15):
        verses = ('\n'.join([f'[Verse {k}]', *(line() for _ in range(pick.randint(2, 4)))]) for k in range(1, 5))
        (folder / f'Long {i:02}.txt').write_text(f'Long {i:02}\n\n' + '\n\n'.join(verses) + '\n', encoding='utf-8')
    app.send(f'import/{folder}', wait={'songs': app.state()['songs'] + 15})


def seed_old_library(app: App) -> None:
    """The library as 0.2.0 left it: what migration 3 adds taken out again (src/db.rs),
    with a song and a file in the media folder."""
    db = sqlite3.connect(app.library)
    with db:
        for table, column in (('songs', 'changed'), ('songs', 'track_id'), ('bibles', 'copyright'), ('verses', 'last'),
                              ('media', 'volume'), ('media', 'start_ms'), ('media', 'end_ms')):
            db.execute(f'ALTER TABLE {table} DROP COLUMN {column}')
        db.execute('DROP TABLE deleted_songs')
        db.execute('DROP TABLE window_pictures')
        db.execute("INSERT INTO songs (title, lyrics) VALUES ('Old Hymn', 'Grace upon grace')")
        db.execute('PRAGMA user_version = 2')
    db.close()
    seed_overlay(app)


def write_package(path: Path, name: str, items: list, files: dict | None = None, **content) -> None:
    """A service package of `items`; `files`: the bytes of its media files by name."""
    with zipfile.ZipFile(path, 'w') as z:
        z.writestr('manifest.json', json.dumps({'format': 1, 'app_version': '0.0.0', 'exported': '2026-01-01T00:00:00'}))
        z.writestr('service.json', json.dumps({'name': name, 'items': items, 'songs': [], 'media': [], **content}))
        for file, data in (files or {}).items():
            z.writestr(f'media/{file}', data)


def seed_inbox(app: App) -> None:
    """An inbox folder with a new song, *Amazing Grace* with a fourth verse, a service with it and an empty file."""
    folder = app.dir / 'inbox'
    folder.mkdir()
    more = SONGS['Amazing Grace'] + '\n\n[Verse 4]\nPraise God'
    for name, text in (('Amazing Grace', f'Amazing Grace\n\n{more}\n'), ('Newcomer', 'Newcomer\n\nA new song\n'), ('Empty', '')):
        (folder / f'{name}.txt').write_text(text, encoding='utf-8')
    write_package(folder / 'Sunday.wbservice', 'Sunday', [{'kind': 'song', 'song_id': 7, 'title': 'Amazing Grace'}],
                  songs=[{'id': 7, 'title': 'Amazing Grace', 'lyrics': more}])
    app.settings(inbox_dir=str(folder))


def drop_in(app: App, name: str, text: str) -> None:
    """A file written into the inbox folder as Worship Badi Tools does: whole at once, under its name."""
    part = app.dir / 'inbox' / '.part'
    part.write_text(text, encoding='utf-8')
    os.replace(part, app.dir / 'inbox' / name)


def openlyrics(title: str, lyrics: str) -> str:
    """The song (`[Verse 1]` headings, a blank line between them) as Worship Badi Tools writes one."""
    verses = ''
    for part in lyrics.split('\n\n'):
        heading, *lines = part.splitlines()
        code = {'Verse': 'v', 'Chorus': 'c'}[heading.strip('[]').split()[0]] + ''.join(filter(str.isdigit, heading))
        verses += f'<verse name="{code}"><lines>{"<br/>".join(lines)}</lines></verse>'
    return ('<?xml version="1.0" encoding="UTF-8"?>\n<song xmlns="http://openlyrics.info/namespace/2009/song" version="0.9" '
            f'createdIn="Worship Badi Tools"><properties><titles><title>{title}</title></titles></properties><lyrics>{verses}</lyrics></song>\n')


def zefania(name: str, text: str) -> str:
    return (f'<?xml version="1.0" encoding="UTF-8"?>\n<!-- a note -->\n<XMLBIBLE biblename="{name}"><BIBLEBOOK bnumber="43" bname="John">'
            f'<CHAPTER cnumber="3"><VERS vnumber="16">{text}</VERS></CHAPTER></BIBLEBOOK></XMLBIBLE>\n')


def seed_auto_inbox(app: App) -> None:
    """An inbox folder whose files come by themselves (just switched on), with *Waiting* there since before."""
    (app.dir / 'inbox').mkdir()
    (app.dir / 'inbox' / 'Waiting.txt').write_text('Waiting\n\nA song from before\n', encoding='utf-8')
    app.settings(inbox_dir=str(app.dir / 'inbox'), inbox_auto='new')


# name -> (settings written before the launch, or a function run then; what to do once the app is ready)
SEEDS: dict = {
    'window': ({'outputs': WINDOW_OUTPUT}, None),
    'display': ({'outputs': DISPLAY_OUTPUT}, None),
    'video': (seed_video, None),
    'yellow': (seed_yellow, None),
    'colours': (seed_colours, None),
    'photos': (seed_photos, None),
    'away_photo': (seed_away_photo, None),
    'gif': (seed_gif, None),
    'zoom': (lambda app: edit_song_theme(app, transition_style='Zoom', transition_ms=250), None),
    # Smaller, so a debug build decodes one well within the second the output waits for it.
    'cut_photos': (lambda app: (edit_song_theme(app, transition_style='Cut'), seed_photos(app, 2400, 1800)), None),
    'long_service': (None, seed_long_service),
    'short_video': (lambda app: seed_video(app, 0.5), None),
    'away_video': (seed_away_video, None),
    # The output is opened last, so it covers QA Second.
    'lobby': ({'outputs': json.dumps([{'name': 'QA Second', 'target': 'window', 'enabled': True, 'look': 'Full'},
                                      {'name': TITLES['output'], 'target': 'window', 'enabled': True, 'look': 'Lobby'}]),
               'looks': json.dumps([{'name': 'Lobby', 'media': False}])}, None),
    'pair': ({'outputs': json.dumps([{'name': name, 'target': 'window', 'enabled': True, 'look': 'Full'}
                                     for name in ('QA Second', TITLES['output'])])}, None),
    # Preset themes 2 and 3: Lower third and Light.
    'stream': ({'outputs': json.dumps([{'name': TITLES['output'], 'target': 'window', 'enabled': True, 'look': 'Stream'}]),
                'looks': json.dumps([{'name': 'Stream', 'theme': 2, 'bible_theme': 3, 'max_lines': 2}])}, None),
    'songs': (None, seed_songs),
    'inbox': (seed_inbox, seed_songs),
    'auto_inbox': (seed_auto_inbox, None),
    'bible': (None, seed_bible),
    'service': (None, seed_service),
    'logo': ({'logo_theme': '1'}, None),
    'ticker': ({'message_style': '{"ticker":true}'}, None),
    'overlay': ({'overlay': json.dumps({'image': 'QA Overlay.png'})}, seed_overlay),
    # Not in `all`: it makes the app listen on the network.
    'remote': ({'remote': 'on', 'remote_pin': '123456'}, None),
    'words': ({'remote_words': 'on'}, None),
    'grid': ({'slide_view': 'thumbnails'}, None),
    'old_library': (seed_old_library, None),
    'long_slides': ({'max_lines': '0'}, None),
}
SEED_SETS = {'all': ['window', 'logo', 'overlay', 'songs', 'bible', 'service']}





def query(file: Path, sql: str):
    db = sqlite3.connect(file)
    try:
        return (db.execute(sql).fetchone() or [None])[0]
    finally:
        db.close()


class Failed(Exception):
    """A scenario's step did not leave the state it should."""


def alone(scenario):
    """Marks a scenario no other may run beside: its app comes to the front, or it measures motion or reads the desktop."""
    scenario.alone = True
    return scenario


class Run:
    """One scenario: its own app on a fresh scratch library, and steps that assert on the state."""

    def __init__(self, name: str, exe: Path):
        self.name, self.exe = name, exe
        self.dir = HOME / f'e2e-{name}.d'
        self.app: App | None = None
        self.step = 'start'
        # Pieces of the errors.log lines this scenario causes on purpose; any other new line fails it.
        self.expected_log: list[str] = []

    def start(self, seed: str = '', front: bool = False, turn: bool = False) -> App:
        if (front or turn) and self.name in SCENARIOS and not hasattr(SCENARIOS[self.name], 'alone'):
            raise QaError(f'mark s_{self.name} with @alone: its app takes the front')
        self.app = App.start(self.dir, seed=seed, exe=self.exe, front=front, turn=turn)
        if sys.platform.startswith('linux'):  # a Wayland desktop opens a window smaller where its screen has no room
            self.app.send('resize/1280/800')
        return self.app

    def do(self, *lines: str, wait: dict | list | None = None, allow_bad: bool = False, **expect) -> dict:
        """Sends lines, waits (the seq rule, then `wait`), and asserts `expect` on the state."""
        self.step = ' | '.join(lines)
        state = self.app.send(*lines, wait=wait, allow_bad=allow_bad)
        self.expect(state, **expect)
        return state

    def expect(self, state: dict | None = None, **expect) -> None:
        wrong = unmet(conditions_of(expect), state or self.app.state())
        if wrong:
            raise Failed('; '.join(wrong))

    def check(self, ok: bool, problem: str) -> None:
        if not ok:
            raise Failed(problem)

    def reach(self, rows: str) -> None:
        """Tab until the list of slides or the service's has the keys."""
        for _ in range(40):
            if self.do('key/tab')['rows_focus'] == rows:
                return
        raise Failed(f'40 tabs never reached the {rows}')

    def eventually(self, ok, problem: str, timeout: float = 10) -> None:
        """Waits for something the state doesn't show (a file, a row in the library)."""
        deadline = time.monotonic() + timeout
        while not ok():
            if time.monotonic() > deadline:
                raise Failed(f'after {timeout:g} s {problem}')
            time.sleep(0.02)

    def finish(self) -> list[str]:
        """Stops the app; what was wrong with how it ended."""
        if not self.app:
            return []
        result = self.app.stop()
        wrong = []
        if result['killed']:
            wrong.append('the app would not quit and was killed')
        elif result['exit_code'] != 0:
            wrong.append(f'exit code {result["exit_code"]}')
        surprises = [line for line in result['log_lines'] if not any(piece in line for piece in self.expected_log)]
        if surprises:
            wrong.append(f'{len(surprises)} new log line(s): ' + ' / '.join(line[:160] for line in surprises[:3]))
        for piece in self.expected_log:
            if not any(piece in line for line in result['log_lines']):
                wrong.append(f'errors.log never said {piece!r}')
        return wrong


VERSE = ['Amazing grace how sweet the sound\nThat saved a wretch like me',
         'Twas grace that taught my heart to fear\nAnd grace my fears relieved',
         'Through many dangers toils and snares\nI have already come']
# To a question whose act can't be taken back: Enter alone is its *Cancel*.
DO_IT = ['key/tab', 'key/enter']
# From a dialog's main button to one at the left of the footer, counted from the right, pressed: *Cancel* is between but
# on Windows, where the main button is before it.
AT_LEFT = lambda n: ['key/shift-tab'] * (n if sys.platform == 'win32' else n + 1) + ['key/enter']
# From the slide editor's title to its text: *Split into slides* is between.
TO_SLIDE_TEXT = ['key/tab'] * 2
# The name of the open service, which opens the list of them, and the "⋯" beside it.
SERVICES, SERVICE_ACTIONS = 'click/left/90/107', 'click/left/229/107'
# *Options for this service…* of the selected song in the service: Load, Edit and Replace with… are before it in the row's
# menu. A passage has no Edit.
ITEM_OPTIONS = ['key/secondary-3', 'key/shift-f10', *['key/down'] * 4, 'key/enter']
# Tab presses from the song editor's title to its lyrics box.
LYRICS_TABS = 2
DOXOLOGY = 'Praise God from whom all blessings flow\nPraise Him all creatures here below'


def s_song_slides(t: Run) -> None:
    """Imported songs: cueing shows nothing; next, previous, first and last move the live slide."""
    t.start('songs')
    t.expect(songs=3, tab='songs', live_ix=None, text='')
    t.do('song/Amazing Grace', item_title='Amazing Grace', slides=3, cue_ix=0, live_ix=None, text='')
    t.do('next', live_ix=0, cue_ix=None, text=VERSE[0], theme_name='Default')
    t.do('next', live_ix=1, text=VERSE[1])
    t.do('previous', live_ix=0, text=VERSE[0])
    t.do('previous', live_ix=0, text=VERSE[0])
    t.do('last', live_ix=2, text=VERSE[2])
    t.do('next', live_ix=2, text=VERSE[2], item_title='Amazing Grace')
    t.do('first', live_ix=0, text=VERSE[0])
    t.do('song/doxology', item_title='Doxology', cue_ix=0, live_ix=None, text=VERSE[0])
    t.do('next', live_ix=0, text=DOXOLOGY)


def s_slide_keys(t: Run) -> None:
    """Typed keys with no field focused are the slide keys: a section letter, a verse number, `.` for Black."""
    t.start('songs')
    t.do('song/Lantern Road', slides=2, cue_ix=0)
    t.do('type/c', live_ix=1, text='Carry the light and walk with me')
    t.do('type/1', live_ix=0, text='The lantern road runs to the sea')
    t.do('type/.', black=True)
    t.do('type/.', black=False)
    t.do('key/right', live_ix=1)
    t.do('key/left', live_ix=0)
    t.do('key/escape', cleared=True, text='')


def s_black_clear(t: Run) -> None:
    """Black keeps the slide under it; Clear takes the text off and puts it back; Clear all clears every group."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', text=VERSE[0], black=False, cleared=False)
    t.do('black', black=True, text=VERSE[0], live_ix=0)
    t.do('next', black=True, live_ix=1, text=VERSE[1])
    t.do('black', black=False, text=VERSE[1])
    t.do('clear', cleared=True, text='', live_ix=1)
    t.do('clear', cleared=False, text=VERSE[1])
    t.do('clearall', cleared=True, text='', hide_background=True, message=None, overlay=False, captions=False)
    t.do('clear', cleared=False, text=VERSE[1], hide_background=True)
    t.do('clearall', cleared=True, text='')
    t.do('next', cleared=False, live_ix=1, text=VERSE[1])
    t.do('next', live_ix=2, text=VERSE[2])


@alone
def s_pane_redraws(t: Run) -> None:
    """The operator's panes redraw only for what they show: Next
    redraws the centre and the preview, not the toolbar or the library; Black redraws the toolbar and the library; an
    output layer redraws the toolbar, not the centre; the seconds to a slide loop's next slide the preview. In front: a covered window draws no slide change to its end."""
    app = t.start('songs,bible', front=True)
    # Wait for initial layout/tiling animations (e.g. a tiling compositor's resize settling TabBar's spring).
    settled_renders(app)
    # A key line draws the window first, so `before` counts everything the song's loading redrew.
    before = t.do('song/Amazing Grace', 'next', 'key/right', live_ix=1)
    after = t.do('key/right', live_ix=2)
    drawn = counted(before, after)
    t.check(drawn['toolbar'] == 0 and drawn['library'] == 0, f'Next redrew the toolbar or the library: {drawn}')
    t.check(drawn['slides'] > 0 and drawn['preview'] > 0, f'Next left the slides or the preview: {drawn}')
    # Each frame of the motion is the slides' alone, not of the centre's title, buttons and key hints around them.
    before, after = after, t.do('key/right', wait={'slides_moving': False})
    drawn = counted(before, after)
    t.check(drawn['slides'] > 1 and drawn['center'] == 0, f'a slide change drew more of the centre than the slides: {drawn}')
    before, after = after, t.do('type/.', black=True)
    drawn = counted(before, after)
    t.check(drawn['toolbar'] > 0 and drawn['library'] > 0, f'Black left the toolbar or the library: {drawn}')
    # An output layer (Clear background here; caption words take the same path) redraws the toolbar, not the centre.
    before = t.do('type/.', black=False, wait={'slides_moving': False})
    after = t.do('action/operator::ToggleClearBackground', hide_background=True)
    drawn = counted(before, after)
    t.check(drawn['toolbar'] > 0 and drawn['center'] + drawn['slides'] == 0, f'a layer redrew the centre or left the toolbar: {drawn}')
    # Typing redraws what shows the text: the library for a tab's search, no pane under ⌘K (where the caret of the
    # field left behind may still draw the library).
    for where, open_it in (('Bible', 'key/secondary-2'), ('Media', 'key/secondary-5'), ('⌘K', 'key/secondary-k')):
        t.do(open_it, 'type/j')
        before = settled_renders(app, 'center')
        t.do('type/o')
        drawn = counted(before, settled_renders(app, 'center'))
        others = [drawn[pane] for pane in ('toolbar', 'center', 'slides', 'preview')]
        t.check(others == [0, 0, 0, 0], f'a letter in {where} redrew more than it changed: {drawn}')
        t.check(drawn['library'] > 0 or where == '⌘K', f'a letter in {where} left the library: {drawn}')
    # Slides that advance by themselves count down under LIVE: each second is the preview's alone.
    import_service(t, 'Loop', [{**custom('Notices', 'One\n\nTwo'), 'advance': 60}])
    t.do('item/1', 'next', text='One')
    time.sleep(1.0)
    before = settled_renders(t.app, 'center')
    time.sleep(2.5)
    drawn = counted(before, t.app.state())
    t.check(drawn['preview'] >= 2, f'the time to the next slide stands still: {drawn}')
    t.check(drawn['center'] + drawn['slides'] + drawn['toolbar'] == 0, f'each second to the next slide redrew more than the preview: {drawn}')


@alone
def s_ahead_once(t: Run) -> None:
    """The slides to come (the one after NEXT, the first two of the item after this one) are laid out once the slide
    shown is up, and only once: then the operator window is quiet, at an item's start, at its end and with the next one
    loaded. In front: a covered window draws nothing by itself."""
    app = t.start('service', front=True)
    t.do('item/1', 'next', live_ix=0)
    for step in ('last', 'action/operator::NextItem', 'next'):
        before = t.do(step)
        settled = settled_renders(app, 'preview', quiet=1.0, timeout=10)
        drawn = counted(before, settled)
        t.check(drawn['preview'] <= 4, f'{step}: the preview drew again and again: {drawn}')


@alone
def s_video_stills(t: Run) -> None:
    """A video background in the grid view: the thumbnails and NEXT show a still, so
    the centre never redraws for the video, and the LIVE preview plays: on macOS on a layer, so its pane draws only to
    keep the player, elsewhere at about 15 frames a second. Comes to the front
    (takes the keyboard): macOS draws no covered operator window, so behind it nothing would redraw either way."""
    had = stills()
    app = t.start('window,songs,video,grid', front=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', live_ix=0)
    # The still is made off the main thread, in over 2 s on a slow PC, with the centre quiet meanwhile: wait for its
    # file, then for the centre to draw it (once as it lands, once more as its picture is decoded).
    app._poll(lambda _: stills() - had, 20, 'no still of the video was made')
    before = settled_renders(app, 'slides', quiet=1.0, timeout=10)
    time.sleep(2.0)
    drawn = counted(before, app.state())
    # One redraw of the whole window now and then is none of the video's: it would make about 30.
    t.check(drawn['slides'] <= 1, f'the grid redrew for the video: {drawn}')
    if sys.platform == 'darwin':
        t.check(1 <= drawn['preview'] <= 6, f'the LIVE preview is not drawn about once a second (2 in 2 s): {drawn}')
    else:
        t.check(10 <= drawn['preview'] <= 40, f'the LIVE preview did not play at about 15 fps (30 frames in 2 s): {drawn}')
    live_plays(t, 'a video background in LIVE')


@alone
def s_editor_stills(t: Run) -> None:
    """The slide cards of the song editor, the item editor and a song's options show a still of a video background: the
    centre does not redraw for the video while the LIVE preview plays it. In front, as `video_stills`."""
    had = stills()
    app = t.start('window,songs,service,video', front=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.do('action/operator::EditSlide', editor='song')
    app._poll(lambda _: stills() - had, 20, 'no still of the video was made')

    def still(what: str) -> None:
        time.sleep(1.5)  # the still's own redraws
        before = app.state()
        time.sleep(2.0)
        drawn = counted(before, app.state())
        # The cursor blinks in a field; the video would make about 60.
        t.check(drawn['center'] <= 10, f'{what} redrew for the video: {drawn}')
        t.check(sys.platform == 'darwin' or drawn['preview'] >= 10, f'the LIVE preview did not play beside {what}: {drawn}')
        live_plays(t, f'LIVE beside {what}')

    still('the song editor')
    t.do('key/secondary-s', editor=None)
    t.do('edit/3', editor='item')
    still('the item editor')
    t.do('key/secondary-s', editor=None)
    t.do('item/1', *ITEM_OPTIONS, editor='item')
    still("a song's options")


@alone
def s_ticker(t: Run) -> None:
    """A ticker scrolls on the output at its display's rate and in the LIVE preview at about 15 frames a second; hidden,
    neither draws. In front, as `video_stills`."""
    app = t.start('window,songs,ticker', front=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.do('key/secondary-j', 'type/Car AB 123 is blocking the gate', 'key/enter', message='Car AB 123 is blocking the gate')

    def drew(seconds: float) -> dict:
        time.sleep(1.0)  # the dialog closing, the message's fade
        before = app.state()
        time.sleep(seconds)
        return counted(before, app.state())

    drawn = drew(2.0)
    t.check(4 <= drawn['preview'] <= 40, f'the LIVE preview did not scroll at about 15 frames a second (30 in 2 s): {drawn}')
    t.check(drawn['output'] >= drawn['preview'], f'the output scrolled no smoother than the preview: {drawn}')
    t.do('message/hide', message=None)
    drawn = drew(2.0)
    t.check(drawn['preview'] <= 2 and drawn['output'] <= 2, f'a hidden ticker still draws: {drawn}')


def stills() -> set[Path]:
    """The stills made of the `video` seed's clips (src/media.rs, `cached_poster`), in the user's cache folder as
    Rust's `dirs::cache_dir` finds it. Each run's clip is a new file, so it gets a new one."""
    if os.name == 'nt':
        cache = Path(os.environ['LOCALAPPDATA'])
    elif sys.platform == 'darwin':
        cache = Path.home() / 'Library' / 'Caches'
    else:
        cache = Path(os.environ.get('XDG_CACHE_HOME') or Path.home() / '.cache')
    return set((cache / 'worship-badi' / 'video-stills').glob('QA Video-*.png'))


def win32() -> tuple:
    """Windows' user32 and gdi32, for this thread in real pixels, as the app draws. A handle goes in as a c_void_p."""
    import ctypes

    user, gdi = ctypes.WinDLL('user32'), ctypes.WinDLL('gdi32')
    for function in (user.FindWindowExW, user.CreateWindowExW, user.GetDC, gdi.CreateCompatibleDC, gdi.CreateCompatibleBitmap,
                     gdi.SelectObject):
        function.restype = ctypes.c_void_p
    user.SetThreadDpiAwarenessContext(ctypes.c_void_p(-4))  # per monitor, v2
    return user, gdi


def window_handle(pid: int, title: str) -> int:
    """Windows: the app's window with that title. `windows` takes a second, for PowerShell to start."""
    import ctypes

    user, owner, found = win32()[0], ctypes.c_uint32(), None
    while owner.value != pid:
        found = user.FindWindowExW(None, ctypes.c_void_p(found), None, title)
        if not found:
            raise QaError(f'no window titled {title!r}')
        user.GetWindowThreadProcessId(ctypes.c_void_p(found), ctypes.byref(owner))
    return found


def print_window(pid: int, title: str, size: tuple | None = (64, 36)) -> list[bytes]:
    """Windows: a window's content shrunk to `size` (None: every pixel), 3 bytes a pixel, rows from the top. PrintWindow
    with full content gives what a window capture records: also a video on a swap chain, and a window under others."""
    import ctypes

    user, gdi = win32()
    handle, box = ctypes.c_void_p, (ctypes.c_int32 * 4)()
    window = handle(window_handle(pid, title))
    user.GetClientRect(window, box)
    width, height = size or (box[2], box[3])
    pitch = (width * 3 + 3) & ~3
    screen = handle(user.GetDC(None))
    dcs = [handle(gdi.CreateCompatibleDC(screen)) for _ in range(2)]
    bitmaps = [handle(gdi.CreateCompatibleBitmap(screen, *size)) for size in ((box[2], box[3]), (width, height))]
    before = [handle(gdi.SelectObject(dc, bitmap)) for dc, bitmap in zip(dcs, bitmaps)]
    drawn = user.PrintWindow(window, dcs[0], 3)  # PW_CLIENTONLY | PW_RENDERFULLCONTENT
    gdi.SetStretchBltMode(dcs[1], 4)  # HALFTONE: the mean of the pixels that become one
    gdi.StretchBlt(dcs[1], 0, 0, width, height, dcs[0], 0, 0, box[2], box[3], 0x00CC0020)  # SRCCOPY
    for dc, bitmap in zip(dcs, before):
        gdi.SelectObject(dc, bitmap)
    pixels = ctypes.create_string_buffer(height * pitch)
    header = ctypes.create_string_buffer(struct.pack('<IiiHHIIiiII', 40, width, -height, 1, 24, 0, 0, 0, 0, 0, 0))
    read = gdi.GetDIBits(screen, bitmaps[1], 0, height, pixels, header, 0)
    for dc, bitmap in zip(dcs, bitmaps):
        gdi.DeleteDC(dc)
        gdi.DeleteObject(bitmap)
    user.ReleaseDC(None, screen)
    if not drawn or read != height:
        raise QaError(f'{title!r} could not be read')
    raw = pixels.raw
    return [raw[y * pitch:y * pitch + width * 3] for y in range(height)]


def film(t: Run, seconds: float, act) -> list[tuple]:
    """Windows: the mean colour (red, green, blue) of the top of the output, above the text, in every picture the desktop
    shows while `act` runs and after it, `seconds` in all (ffmpeg's `ddagrab`, 60 a second)."""
    import ctypes

    user, window = win32()[0], ctypes.c_void_p(window_handle(t.app.pid, TITLES['output']))
    box, corner = (ctypes.c_int32 * 4)(), (ctypes.c_int32 * 2)()
    user.SetWindowPos(window, ctypes.c_void_p(-1), 0, 0, 0, 0, 0x13)  # HWND_TOPMOST; NOSIZE | NOMOVE | NOACTIVATE
    user.GetClientRect(window, box)
    user.ClientToScreen(window, corner)
    source = f'offset_x={corner[0]}:offset_y={corner[1]}:video_size={box[2] & ~1}x{box[3] // 10 * 2}'
    picture = 8 * 2 * 3
    try:
        camera = subprocess.Popen(['ffmpeg', '-v', 'error', '-f', 'lavfi', '-i', f'ddagrab=framerate=60:draw_mouse=0:{source}',
                                   '-vf', 'hwdownload,format=bgra,scale=8:2:flags=area,format=rgb24', '-t', str(seconds),
                                   '-f', 'rawvideo', '-'], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    except OSError as e:
        raise QaError(f'filming the output needs ffmpeg: {e}') from None
    try:
        shown = camera.stdout.read(picture)  # it films now
        if shown:
            act()
        rest, said = camera.communicate(timeout=seconds + 10)
    finally:
        camera.kill()
    shown += rest
    if len(shown) < picture * 30:
        raise QaError(f'the output could not be filmed: {said.decode(errors="replace")[:200]}')
    return [tuple(sum(shown[i + c:i + picture:3]) / 16 for c in range(3)) for i in range(0, len(shown) - picture + 1, picture)]


def end_session(pid: int) -> None:
    """Windows: tells the app alone that the session ends, as Windows does at a sign-out or a shutdown."""
    import ctypes

    user, owner, found = win32()[0], ctypes.c_uint32(), None
    while owner.value != pid:  # GPUI's hidden window, which answers for the app
        found = user.FindWindowExW(None, ctypes.c_void_p(found), 'Zed::PlatformWindow', None)
        if not found:
            raise QaError('the app has no window to tell that the session ends')
        user.GetWindowThreadProcessId(ctypes.c_void_p(found), ctypes.byref(owner))
    for message in (0x11, 0x16):  # WM_QUERYENDSESSION, WM_ENDSESSION; SMTO_ABORTIFHUNG
        user.SendMessageTimeoutW(ctypes.c_void_p(found), message, ctypes.c_size_t(1), ctypes.c_ssize_t(0), 2, 5000, None)


@contextlib.contextmanager
def cover(pid: int, title: str):
    """Windows: a window of this process over all of that one, as another app's would be."""
    import ctypes

    user, box = win32()[0], (ctypes.c_int32 * 4)()
    user.GetWindowRect(ctypes.c_void_p(window_handle(pid, title)), box)
    x, y, right, bottom = box
    # WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, WS_POPUP | WS_VISIBLE
    over = ctypes.c_void_p(user.CreateWindowExW(0x08000088, 'STATIC', 'QA cover', 0x90000000, x, y, right - x, bottom - y,
                                                None, None, None, None))
    user.UpdateWindow(over)  # its first paint, which it would else wait for: this thread takes no messages
    try:
        yield
    finally:
        user.DestroyWindow(over)


def grab(app: App, name: str, title: str | None = None, window: str = 'output', size: tuple = (64, 36)) -> list[bytes]:
    """A window (the one with that title, if given) shrunk to `size`, 3 bytes a pixel, as rows from the top (Windows:
    `print_window`; macOS: `screencapture` through `shot`, then `sips`, whose BMP gives each pixel 3 or 4 bytes, rows
    bottom-up unless its height is negative)."""
    if sys.platform == 'win32':
        return print_window(app.pid, title or TITLES[window], size)
    png, _ = app.shot(window, out=HOME / 'shots' / f'{name}.png', title=title)
    bmp = png.with_suffix('.bmp')
    run(['sips', '-s', 'format', 'bmp', '-z', str(size[1]), str(size[0]), str(png), '--out', str(bmp)])
    data = bmp.read_bytes()
    start, bpp = int.from_bytes(data[10:14], 'little'), data[28] // 8
    height = int.from_bytes(data[22:26], 'little', signed=True)
    width = size[0] * bpp + (-size[0] * bpp) % 4
    rows = [bytearray(data[start + r * width:][:size[0] * bpp]) for r in range(size[1])]
    if bpp == 4:
        for row in rows:
            del row[3::4]  # the opacity: always 255, so black would have a mean of 64
    return [bytes(row) for row in (rows if height < 0 else rows[::-1])]


def playing(t: Run, what: str, wait: float = 0.3, title: str | None = None) -> None:
    """The output shows the video and it moves: the top of the picture (above the slide text) isn't black, and two
    grabs `wait` apart differ. Where there are no `PIXELS` nothing is checked."""
    if not PIXELS:
        return
    grabs, seen = [], []
    for n in (1, 2):
        if n == 2:
            time.sleep(wait)
        grabs.append(grab(t.app, f'video-{n}', title))
        seen.append((t.app.last_hidden or 'in view', t.app.state()['background_at']))
    first, second = grabs
    top = b''.join(first[2:8])  # under a capture window's title bar, above the text
    t.check(sum(top) / len(top) > 30, f'{what}: the output is black above the text, not the video')
    apart = lambda a, b: sum(abs(x - y) for a, b in zip(a, b) for x, y in zip(a, b)) / sum(map(len, a))
    moved = apart(first, second)
    if moved > 0.1:
        return
    # Whether the player stopped, or plays on under a window that shows none of it: covered, or its layer stuck.
    time.sleep(1.0)
    later, state = apart(second, grab(t.app, 'video-3', title)), t.app.state()
    seen.append((t.app.last_hidden or 'in view', state['background_at']))
    windows_at = ', '.join(f'{where}, background at {at} s' for where, at in seen)
    t.check(False, f'{what}: two grabs {wait:g} s apart are the same (mean change {moved:.2f}): the video stands still; '
                   f'at each grab and 1 s on: {windows_at}; the last differs by {later:.2f}; media {state["media"]!r}, '
                   f'{state["media_times"]!r}')


def live_plays(t: Run, what: str) -> None:
    """LIVE's video moves in the operator window: its right third changes between two grabs. `PIXELS` only."""
    if not PIXELS or hidden(t.app.pid, 'operator'):
        return
    grabs = []
    for i in range(2):
        grabs.append(b''.join(row[len(row) * 2 // 3:] for row in grab(t.app, f'live-{i}', window='operator')))
        time.sleep(0.3)
    moved = sum(abs(x - y) for x, y in zip(*grabs)) / len(grabs[0])
    t.check(moved > 0.1, f'{what}: two grabs of the operator window are the same (mean change {moved:.2f}): LIVE stands still')


def smooth(t: Run, what: str, grabs: int = 30, every: float = 0.) -> None:
    """The output's video never stands still: grabs about 0.2 s apart, or `every` so many seconds, all differ.
    `PIXELS` only."""
    if not PIXELS:
        return
    due = time.monotonic() + every
    last = b''.join(grab(t.app, 'smooth-0'))
    for i in range(1, grabs + 1):
        time.sleep(max(0., due - time.monotonic()))
        due = time.monotonic() + every
        if sys.platform == 'win32':  # a grab takes that long on macOS, here a few ms
            time.sleep(0.2)
        now = b''.join(grab(t.app, f'smooth-{i % 2}'))
        moved = sum(abs(x - y) for x, y in zip(last, now)) / len(now)
        t.check(moved > 0.1, f'{what}, grab {i}: the same picture as the grab before (mean change {moved:.2f})')
        last = now


@alone
def s_video_background(t: Run) -> None:
    """A video background under the slide text, Black over it and a background change (Clear background) on an
    output: it shows and moves (grabs of the window), and it plays on the system's layer or swap chain under the
    output's text (`video::video_plane`), so the output draws about once a second, not per video frame (on macOS unless
    another app covers it: `video_covered`). On Linux neither is checked. In front."""
    app = t.start('window,songs,video', front=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0], black=False)

    def draws(what: str) -> None:
        time.sleep(1.0)  # past the fade
        before = app.state()['output_renders']
        time.sleep(3.0)
        n = app.state()['output_renders'] - before
        t.check(n > 0, f'{what}: the output stopped drawing, so its player would be dropped')
        # Covered by another app's window after all, macOS draws it per frame on purpose (`video_covered`).
        if PIXELS and not hidden(app.pid, 'output'):
            t.check(n <= 8, f'{what}: the output drew {n} times in 3 s: it draws the video per frame')

    draws('a video background under text')
    playing(t, 'a video background under text')
    t.do('black', black=True)
    draws('Black over the video')
    time.sleep(6.0)  # Black held past the idle sweep (3 s, twice)
    t.do('black', black=False, text=VERSE[0])
    time.sleep(0.45)  # Black's fade (400 ms)
    playing(t, 'the video as Black lifts')
    draws('the video after Black')
    t.do('action/operator::ToggleClearBackground', hide_background=True)
    time.sleep(6.0)
    t.do('action/operator::ToggleClearBackground', hide_background=False)
    draws('the video background back after Clear background')
    playing(t, 'the video background back after Clear background')


@alone
def s_video_returns(t: Run) -> None:
    """A video background whose file is missing is black and logged once, however often its slides are shown. Once the
    file is there, the next slide plays it (`video_frame.rs`, `Failed`). In front."""
    app = t.start('window,songs,away_video', front=True)
    t.expected_log = ["can't play video", "can't make a thumbnail"]
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0], black=False)
    for step in ('next', 'previous'):
        time.sleep(3.5)  # it may be tried again
        t.do(step)
    time.sleep(1.0)
    if PIXELS:
        top = b''.join(grab(app, 'missing')[2:8])
        t.check(sum(top) / len(top) < 10, 'the output shows something behind the words, with no video there')
    logged = (app.dir / 'errors.log').read_text(encoding='utf-8').count("can't play video")
    t.check(logged == 1, f'a missing video was logged {logged} times')
    (app.dir / 'away.mp4').rename(app.dir / 'media' / 'QA Video.mp4')
    time.sleep(3.5)
    t.do('next')
    time.sleep(1.5)
    playing(t, 'a video that is back')


@alone
def s_video_item(t: Run) -> None:
    """A video as a service item plays once on the output and in LIVE, keeps its last picture at its end, under Black and
    in an output opened then, and plays from the start again. On macOS it is on a layer (`video::video_plane`), so
    neither draws per frame, and on Windows the output's is on a swap chain, so only LIVE does, at about 15 a second. A
    part of a video (its own start) plays too; macOS draws it per frame. In front."""
    app = t.start('songs,window', front=True)
    clip = app.dir / 'seed' / 'clip.mp4'
    make_clip(clip, 8.5, sound=9)  # many files' sound is the longer: at their end there is no picture
    import_service(t, 'Videos', [{'kind': 'media', 'ids': [n], 'name': name} for n, name in ((1, 'Whole'), (2, 'Part'))],
                   files={'clip.mp4': clip.read_bytes()},
                   media=[{'id': 1, 'name': 'Whole', 'kind': 'video', 'file': 'clip.mp4'},
                          {'id': 2, 'name': 'Part', 'kind': 'video', 'file': 'clip.mp4', 'clip': {'start_ms': 4000}}])
    t.do('output', wait={'outputs_open': 1})

    def held(what: str) -> None:
        """The picture there doesn't change, and isn't black."""
        if not PIXELS:
            return
        first = b''.join(grab(app, 'held-1')[2:])
        time.sleep(0.3)
        second = b''.join(grab(app, 'held-2')[2:])
        t.check(sum(first) / len(first) > 30, f'{what}: the output is black')
        t.check(first == second, f'{what}: the picture still changes')

    t.do('item/1', 'quiet/500', cue_ix=0)
    t.do('next', live_item=1, wait={'media_times': 'Video 0:08 left'})
    before = app.state()
    time.sleep(3.0)
    drawn = counted(before, app.state())
    if PIXELS and not any(hidden(app.pid, w) for w in ('output', 'operator')):
        live = range(1, 13) if sys.platform == 'darwin' else range(15, 61)
        t.check(1 <= drawn['output'] <= 8, f'the output draws a video item per frame: {drawn} in 3 s')
        t.check(drawn['preview'] in live, f'LIVE drew a video item {drawn["preview"]} times in 3 s, not {live}')
    playing(t, 'a video item')
    live_plays(t, 'a video item in LIVE')
    app.wait({'media_times': 'Video 0:00 left'}, 15)
    time.sleep(1.0)  # rounded, it says so from half a second before the end
    held('a video at its end')
    t.do('black', black=True)
    time.sleep(6.0)  # past the idle sweep (3 s, twice)
    t.do('black', black=False)
    time.sleep(0.6)
    held('a video at its end after Black')
    last = b''.join(grab(app, 'ended')[2:]) if PIXELS else b''
    t.do('output', wait={'outputs_open': 0})
    t.do('output', wait={'outputs_open': 1})
    time.sleep(1.5)
    held('a video at its end in an output opened then')
    if last:
        again = b''.join(grab(app, 'ended-again')[2:])
        apart = sum(abs(x - y) for x, y in zip(last, again)) / len(last)
        t.check(apart < 2, f'an output opened after the end shows another picture (mean change {apart:.1f})')
    t.do('item/1', 'next', live_item=1, wait={'media_times': 'Video 0:08 left'})
    playing(t, 'the video played again')
    t.do('item/2', 'next', live_item=2, wait={'media_times': 'Video 0:04 left'})
    playing(t, 'a part of a video')


def show_photos(app: App) -> None:
    """Gives every song each photo theme in turn, and shows a slide of it."""
    for name in PHOTOS:
        app.send(f'song_themes/{name}')
        app.send('song/Amazing Grace', 'next', wait={'output_themes': [name]})
        time.sleep(0.7)  # its decode and the fade


def s_photo_backgrounds(t: Run) -> None:
    """Five themes with a 12-megapixel photo behind the words: the output shows each (macOS: a grab of the window), the
    first again after the others, and memory stays far under the five photos whole (49 MB each, twice: decoded and in
    the output window's graphics memory)."""
    app = t.start('window,songs,photos')

    def shows(rgb: tuple[int, int, int]) -> bool:
        row = grab(app, 'photo')[4]  # above the text
        bgr = row[len(row) // 2 // 4 * 4:][:3]
        return max(abs(a - b) for a, b in zip(bgr[::-1], rgb)) < 40

    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    time.sleep(1.0)
    before = footprint(app.pid)
    show_photos(app)
    for name in [list(PHOTOS)[-1], list(PHOTOS)[0]]:
        if app.state()['output_themes'] != [name]:
            t.do(f'song_themes/{name}')
            t.do('song/Amazing Grace', 'next', wait={'output_themes': [name]})
        if sys.platform == 'darwin':
            app._poll(lambda _: shows(PHOTOS[name]), 20, f'{name}: the output does not show {PHOTOS[name]} behind the words')
    grew = footprint(app.pid) - before
    t.check(grew < 250, f'five photo backgrounds took {grew:.0f} MB more')


def s_theme_pictures(t: Run) -> None:
    """The theme editor's *Image* offers the included pictures and changes nothing until one is picked. The live slide
    then has it at once, a second theme shares its file, a file of the user's is a tile of its own, and all of it is
    known after a restart, also under another file name."""
    app = t.start('window,songs')
    presets = ['indigo', 'dusk', 'mist', 'sea', 'night', 'rose', 'ember', 'graphite']
    hills = app.dir / 'Hills.png'
    hills.write_bytes(png(2400, 1350, (90, 140, 60)))
    media = app.dir / 'media'

    def backgrounds() -> list:
        with contextlib.closing(sqlite3.connect(app.library)) as db:
            return [json.loads(data)['background'] for data, in db.execute('SELECT data FROM themes ORDER BY id')]

    def files() -> list[str]:
        return sorted(file.name for file in media.iterdir()) if media.is_dir() else []

    before = backgrounds()
    background = THEME_TABS[4]
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0], theme_picture=None)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/123', FIRST_THEME, background, settings_tab=4, theme_pictures=None)
    t.do('theme_background/image', theme_pictures=presets, theme_picture_chosen=None, theme_picture=None)
    t.check(backgrounds() == before, 'Image alone changed the theme')
    t.do('theme_background/colour', theme_pictures=None)
    t.do('theme_background/image', ALL_THEMES, FIRST_THEME, settings_tab=4, theme_pictures=None)
    t.check(backgrounds() == before and not files(), f'a theme left without a choice changed, or there are files: {files()}')
    t.do('theme_background/image', 'theme_background/dusk', wait={'theme_picture': 'dusk.jpg', 'theme_picture_chosen': 'dusk'})
    t.check(files() == ['dusk.jpg'], f'the media folder has {files()}')

    def sky(what: str) -> None:
        def blue_at_its_top() -> bool:
            row = grab(app, 'theme-pictures')[4]
            blue, green, red = row[len(row) // 2 // 3 * 3:][:3]
            return blue > red and blue > green
        if PIXELS:
            t.eventually(blue_at_its_top, f'the output does not show {what}')

    sky('the evening sky')
    t.do('theme_background/sea', wait={'theme_picture': 'sea.jpg', 'theme_picture_chosen': 'sea'})
    t.do('theme_background/dusk', wait={'theme_picture': 'dusk.jpg', 'theme_picture_chosen': 'dusk'})
    t.do(ALL_THEMES, 'click/left/590/140', settings_tab=4)
    t.do('theme_background/image', 'theme_background/dusk', wait={'theme_picture_chosen': 'dusk'})
    t.check([b == {'Image': 'dusk.jpg'} for b in backgrounds()[:2]] == [True, True], f'the themes have {backgrounds()}')
    t.check(files() == ['dusk.jpg', 'sea.jpg'], f'the media folder has {files()}')
    t.do(f'theme_background/{hills}', wait={'theme_pictures': [*presets, 'Hills.png'], 'theme_picture_chosen': 'Hills.png'})
    # Another one is tried, and the own one is still there to go back to.
    t.do('theme_background/mist', wait={'theme_picture_chosen': 'mist'}, theme_pictures=[*presets, 'Hills.png'])
    t.do('theme_background/own', wait={'theme_picture_chosen': 'Hills.png'}, theme_picture='dusk.jpg')
    own = {'theme_pictures': [*presets, 'Hills.png'], 'theme_picture_chosen': 'Hills.png'}
    t.do(ALL_THEMES, 'click/left/590/140', 'resize/970/680', wait=own, settings_tab=4)
    app.stop()
    (media / 'dusk.jpg').rename(media / 'Evening.jpg')
    edit_song_theme(app, background={'Image': 'Evening.jpg'})
    (media / 'Hills.png').rename(app.dir / 'away.png')
    t.expected_log = ["can't show the picture"]
    app.launch()
    t.step = 'after a restart'
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/123', FIRST_THEME, background, 'resize/970/680',
         wait={'theme_picture_chosen': 'dusk'}, theme_pictures=presets)
    missing = 'Hills.png (missing)'
    t.do(ALL_THEMES, 'click/left/590/140', background, 'resize/960/680', wait={'theme_picture_chosen': missing}, theme_pictures=[*presets, missing])
    (app.dir / 'away.png').rename(media / 'Hills.png')
    t.do('resize/970/680', wait={'theme_picture_chosen': 'Hills.png'})
    # One that is gone is not offered again once another is chosen.
    (media / 'Hills.png').unlink()
    t.do('resize/960/680', wait={'theme_picture_chosen': missing})
    t.do('theme_background/rose', wait={'theme_picture_chosen': 'rose'}, theme_pictures=presets)
    # Leaving a choice open ends with *Revert*.
    t.do('theme_background/colour', 'theme_background/image', theme_picture_chosen=None)
    t.do(f'click/left/{at_right(836)}/28', wait={'theme_picture_chosen': 'Hills.png (missing)'})
    # The live theme's picture is gone: the included one of that name brings it back.
    app.stop()
    edit_song_theme(app, background={'Image': 'dusk.jpg'})
    app.launch()
    t.step = 'with the picture gone'
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0], theme_picture='dusk.jpg')
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/123', FIRST_THEME, background, 'resize/970/680',
         wait={'theme_picture_chosen': 'dusk.jpg (missing)'})
    t.do('theme_background/dusk', wait={'theme_picture_chosen': 'dusk'}, theme_pictures=presets)
    sky('the picture that is back')
    # An included one that takes the name of a file that is gone is not drawn as that file.
    green = app.dir / 'night.jpg'
    green.write_bytes(png(2400, 1350, (90, 140, 60)))
    t.do(f'theme_background/{green}', wait={'theme_picture_chosen': 'night.jpg'}, theme_picture='night.jpg')
    if PIXELS:
        t.eventually(lambda: grab(app, 'theme-pictures')[4][1] > 100, 'the output does not show the own, green picture')
    t.do('theme_background/dusk', wait={'theme_picture_chosen': 'dusk'})
    (media / 'night.jpg').unlink()
    t.do('theme_background/own', theme_pictures=presets, theme_picture_chosen='dusk')
    t.do('theme_background/night', wait={'theme_picture_chosen': 'night'}, theme_picture='night.jpg')
    sky('the night sky')


@alone
def s_photo_waits(t: Run) -> None:
    """A cut to a photo that wasn't cued, so not decoded: the output goes from the old one to the new, never through
    black (macOS: grabs of the window)."""
    app = t.start('window,songs,cut_photos')
    t.do('output', wait={'outputs_open': 1})
    for name in list(PHOTOS)[:4]:
        t.do(f'song_themes/{name}', 'song/Amazing Grace', 'next', wait={'output_themes': [name]})
        if sys.platform != 'darwin':
            continue
        seen = [grab(app, 'photo-waits')[4] for _ in range(5)]  # above the text
        colours = [tuple(row[len(row) // 2 // 4 * 4:][:3][::-1]) for row in seen]
        t.check(name == list(PHOTOS)[0] or all(max(rgb) > 60 for rgb in colours), f'{name}: the output went black: {colours}')
        t.check(max(abs(a - b) for a, b in zip(colours[-1], PHOTOS[name])) < 40, f'{name}: the output shows {colours}')


def s_photo_returns(t: Run) -> None:
    """A picture background whose file is missing is black and logged once, however often its slides are shown. Once the
    file is there, the next slide shows it (`media.rs`, `Picture.failed`). On Linux only the log is checked."""
    app = t.start('window,songs,away_photo')
    t.expected_log = ["can't show the picture"]

    def behind() -> tuple[int, ...]:
        row = grab(app, 'photo-returns')[4]  # above the text
        return tuple(row[len(row) // 2 // 3 * 3:][:3][::-1])

    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0], black=False)
    for step in ('next', 'previous'):
        time.sleep(3.5)  # it may be tried again
        t.do(step)
    time.sleep(1.0)
    if PIXELS:
        rgb = behind()
        t.check(max(rgb) < 10, f'the output shows {rgb} behind the words, with no picture there')
    logged = (app.dir / 'errors.log').read_text(encoding='utf-8').count("can't show the picture")
    t.check(logged == 1, f'a missing picture was logged {logged} times')
    (app.dir / 'away.png').rename(app.dir / 'media' / 'QA Photo.png')
    time.sleep(3.5)
    t.do('next')
    if PIXELS:
        red = PHOTOS['Red photo']
        t.eventually(lambda: max(abs(a - b) for a, b in zip(behind(), red)) < 40, 'the picture that is back is not behind the words')


def click_tab(mac: int, other: int) -> str:
    """A click on a tab in the title bar: on macOS they start past the traffic lights, and *Listen* is there too."""
    return f'click/left/{mac if sys.platform == "darwin" else other}/37'


@alone
def s_media_returns(t: Run) -> None:
    """The media list's thumbnails, a PDF's page and the corner overlay, their files missing as the app starts, show once
    the files are there and something draws them again (`media.rs`, `Failure`). Drawn on macOS and Windows only; the log
    names each once. In front."""
    app = t.start('window,overlay', front=True)
    red, green = (200, 40, 40), (30, 170, 60)
    import_service(t, 'Away', [{'kind': 'media', 'ids': [1], 'name': 'QA Red'}, {'kind': 'media', 'ids': [2], 'name': 'QA Green'}],
                   files={'QA Red.png': png(1280, 720, red), 'QA Green.pdf': one_page_pdf(green)},
                   media=[{'id': 1, 'name': 'QA Red', 'kind': 'image', 'file': 'QA Red.png'},
                          {'id': 2, 'name': 'QA Green', 'kind': 'pdf', 'file': 'QA Green.pdf', 'pages': 1}])
    app.stop()
    (app.dir / 'media').rename(app.dir / 'away')
    app.launch(front=True)
    t.expected_log = missing = ["can't show the picture", "can't show PDF", "can't make a thumbnail"]

    def shown() -> dict[str, bool]:
        """What is there: the thumbnails by their colour in the media list, on the left of the operator window under its
        buttons and tabs."""
        rows = [row[:75 * 3] for row in grab(app, 'returns-operator', window='operator', size=(320, 200))[25:]]
        listed = [tuple(row[x:x + 3][::-1]) for row in rows for x in range(0, len(row), 3)]
        output = grab(app, 'returns-output')
        middle, corner = output[18][32 * 3:][:3][::-1], max(max(row) for row in output[26:])
        near = lambda a, b: max(abs(x - y) for x, y in zip(a, b)) < 45
        return {'thumbnail': any(near(rgb, red) for rgb in listed), 'PDF thumbnail': any(near(rgb, green) for rgb in listed),
                'PDF page': near(middle, green), 'overlay': corner > 185}

    t.do('overlay', 'item/2', 'next', live_item=2, overlay=True)
    t.do(click_tab(535, 353), tab='media')  # no key opens it
    t.do('output', wait={'outputs_open': 1})
    for _ in range(2):
        time.sleep(3.5)  # they may be tried again
        t.do('black', 'black')
    time.sleep(1.0)
    if PIXELS:
        t.check(not any(shown().values()), f'their files are missing, and the windows show {shown()}')
    (app.dir / 'media').mkdir(exist_ok=True)
    seen = {}

    def back(*names: str) -> bool:
        seen.update(shown())
        return all(seen[name] for name in names)

    # The overlay alone: only the operator window is drawn, and the output must hear that it is there.
    (app.dir / 'away' / 'QA Overlay.png').rename(app.dir / 'media' / 'QA Overlay.png')
    time.sleep(3.5)
    t.do('window/operator', 'resize/1270/790')
    if PIXELS:
        t.eventually(lambda: back('overlay'), 'the overlay that is back is not on the output')
    for file in (app.dir / 'away').iterdir():
        file.rename(app.dir / 'media' / file.name)
    time.sleep(3.5)
    t.do('black', 'black')
    if PIXELS:
        deadline = time.monotonic() + 15
        while not back(*seen) and time.monotonic() < deadline:
            time.sleep(0.2)
        t.check(all(seen.values()), f'the files are back, and still missing: {[what for what, there in seen.items() if not there]}')
    # Without the time: the picture is missing in two places, the preview of the first item and the overlay.
    log = [line.split(' UTC ', 1)[-1] for line in (app.dir / 'errors.log').read_text(encoding='utf-8').splitlines()]
    t.check(len(log) == len(set(log)), f'errors.log names a file twice: {log}')
    for what in missing:
        t.check(any(what in line for line in log), f'errors.log never says "{what}"')


@alone
def s_video_still_returns(t: Run) -> None:
    """A video background whose file was missing, in the grid view: once it is back, its still is made (`media.rs`,
    `made`). In front, as `video_stills`."""
    had = stills()
    app = t.start('window,songs,away_video,grid', front=True)
    t.expected_log = ["can't play video", "can't make a thumbnail"]
    t.do('song/Amazing Grace', 'next', live_ix=0)
    time.sleep(3.5)
    t.do('next', live_ix=1)
    (app.dir / 'away.mp4').rename(app.dir / 'media' / 'QA Video.mp4')
    time.sleep(3.5)
    t.do('next', live_ix=2)
    app._poll(lambda _: stills() - had, 20, 'no still of the video that is back was made')


def s_gif_background(t: Run) -> None:
    """A GIF behind the words shows its first frame (macOS: a grab of the window) without keeping all 60 decoded."""
    app = t.start('window,songs,gif')
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    time.sleep(1.0)
    before = footprint(app.pid)
    t.do('song_themes/GIF')
    t.do('song/Amazing Grace', 'next', wait={'output_themes': ['GIF']})
    if sys.platform == 'darwin':
        app._poll(lambda _: max(grab(app, 'gif')[4]) > 60, 20, 'the output shows no GIF behind the words')
    time.sleep(1.0)
    grew = footprint(app.pid) - before
    t.check(grew < 100, f'a GIF background took {grew:.0f} MB more')


@alone
def s_two_video_outputs(t: Run) -> None:
    """Two outputs that both show, with one video background: each has a layer or swap chain of its own on the one
    player (`video::video_plane`), and both show it moving, on the next slide and after Black too. `PIXELS` only. In
    front."""
    if not PIXELS:
        return
    app = t.start('pair,songs,video', front=True)
    t.do('output', wait={'outputs_open': 2})
    # QA Second opens first, under QA Output and in its place: larger, it shows around it.
    t.do('window/output', 'resize/1280/760', 'window/operator')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    titles = ('QA Second', TITLES['output'])

    def both(what: str) -> None:
        time.sleep(1.5)  # past the fade
        before, start = app.state()['output_renders'], time.monotonic()
        for title in titles:
            playing(t, f'{what}, {title}', title=title)
        rate = (app.state()['output_renders'] - before) / (time.monotonic() - start)
        if not any(hidden(app.pid, 'output', title) for title in titles):
            t.check(rate <= 8, f'{what}: the outputs drew {rate:.0f} times a second: they draw the video per frame')

    both('two outputs')
    t.do('next', text=VERSE[1])
    both('two outputs, the next slide')
    t.do('black', black=True)
    time.sleep(4.0)  # held past the idle sweep (3 s)
    t.do('black', black=False)
    both('two outputs after Black')
    t.do('action/operator::ToggleClearBackground', hide_background=True)
    time.sleep(1.0)
    t.do('action/operator::ToggleClearBackground', hide_background=False)
    both('two outputs after Clear background')


@alone
def s_cued_unseen(t: Run) -> None:
    """The slide Go shows next is laid out on the output ahead, unseen (`output::cue`): the
    output with a slide cued is pixel for pixel the output with nothing cued, and differs once the cued slide is
    live. And nothing is laid out while a slide comes in: the preview draws once for it, and again for the slide after
    NEXT only past the transition, and only if it never drew that one. macOS only (`sips`); elsewhere nothing is
    checked. In front, so the operator's preview sets the cue."""
    if sys.platform != 'darwin':
        return
    app = t.start('window', front=True)
    folder = app.dir / 'seed' / 'cued'
    folder.mkdir(parents=True, exist_ok=True)
    (folder / 'Cue None.txt').write_text(f'Cue None\n\n[Verse 1]\n{VERSE[0]}\n', encoding='utf-8')
    (folder / 'Cue One.txt').write_text(f'Cue One\n\n[Verse 1]\n{VERSE[0]}\n\n[Verse 2]\nMMMM WWWW\n', encoding='utf-8')
    verses = '\n\n'.join(f'[Verse {n}]\nLine {n} of its own' for n in range(1, 5))
    (folder / 'Cue Long.txt').write_text(f'Cue Long\n\n{verses}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 3})
    t.do('output', wait={'outputs_open': 1})

    def pixels(name: str) -> bytes:
        time.sleep(1.5)  # past the 0.4 s fade and the beat after it, when the cue is laid out
        png, _ = app.shot('output', out=HOME / 'shots' / f'{name}.png', full=True)
        bmp = png.with_suffix('.bmp')
        run(['sips', '-s', 'format', 'bmp', str(png), '--out', str(bmp)])
        data = bmp.read_bytes()
        return data[int.from_bytes(data[10:14], 'little'):]

    t.do('song/Cue None', 'next', text=VERSE[0], live_ix=0, cue_ix=None)
    alone = pixels('cued-none')
    t.do('song/Cue One', 'next', text=VERSE[0], live_ix=0)
    cued = pixels('cued-one')
    t.check(alone == cued, 'the output with a slide cued differs from the output with nothing cued: the cue shows')
    t.do('next', text='MMMM WWWW', live_ix=1)
    t.check(pixels('cued-live') != alone, 'the grab does not see the slide text, so the check above proves nothing')

    t.do('song/Cue Long', 'next', live_ix=0)
    time.sleep(1.5)
    before, start = app.state(), time.monotonic()
    t.do('next', live_ix=1)
    time.sleep(0.2)
    drawn = counted(before, app.state())
    if time.monotonic() - start < 0.4:  # a slow machine may be past the fade by now
        t.check(drawn['preview'] == 1, f'the preview drew something more than the new slide in its fade: {drawn}')
    time.sleep(1.5)
    after = app.state()
    drawn = counted(before, after)
    t.check(drawn['preview'] == 2, f'the slide after NEXT was not laid out once, past the fade: {drawn}')
    t.do('previous', live_ix=0)
    time.sleep(1.5)
    drawn = counted(after, app.state())
    t.check(drawn['preview'] == 1, f'the preview drew again for a slide it had drawn before: {drawn}')


@alone
def s_video_under_media(t: Run) -> None:
    """A lobby output (its look shows no media) keeps playing the video background while a picture is live on
    another output (QA Second, under it), which only keeps the player: it must not pause it between its own draws (`Hold`)."""
    t.start('lobby,service,video', front=True)
    t.do('output', wait={'outputs_open': 2})
    t.do('item/4', 'next', live_item_title='QA Picture', text='')
    time.sleep(2.0)
    playing(t, 'the lobby output under a live picture')
    smooth(t, 'the lobby output under a live picture')


def video_items(t: Run, *colours: str) -> None:
    """A service of still videos, one item for each colour."""
    for colour in colours:
        make_clip(t.app.dir / 'seed' / f'{colour}.mp4', 2, colour)
    import_service(t, 'QA Videos', [{'kind': 'media', 'ids': [n], 'name': f'QA {colour}', 'repeat': True} for n, colour in enumerate(colours, 1)],
                   files={f'{colour}.mp4': (t.app.dir / 'seed' / f'{colour}.mp4').read_bytes() for colour in colours},
                   media=[{'id': n, 'name': f'QA {colour}', 'kind': 'video', 'file': f'{colour}.mp4'} for n, colour in enumerate(colours, 1)])


@alone
def s_video_words(t: Run) -> None:
    """Words and an audience message over a video background are the same, pixel by pixel, whatever was shown before
    them: Black, Clear background, or the message alone on black. Windows only: a window there could turn transparent
    for its video after its words were drawn for a black one."""
    if sys.platform != 'win32':
        return
    app = t.start('window,songs,yellow')
    t.do('output', wait={'outputs_open': 1})

    def shown() -> bytes:
        time.sleep(1.5)  # past the fade
        return b''.join(print_window(app.pid, TITLES['output'], None))

    def same(what: str, before: bytes) -> None:
        now = shown()
        t.check(len(now) == len(before), f'{what}: the output has another size')
        wrong = sum(max(abs(now[i + c] - before[i + c]) for c in range(3)) > 24 for i in range(0, len(now), 3)) if now != before else 0
        t.check(not wrong, f'{what}: {wrong} of {len(now) // 3} pixels are not what they were')

    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.do('key/secondary-j', 'type/Car AB 123 is blocking the gate', 'key/enter', message='Car AB 123 is blocking the gate')
    first = shown()
    t.do('next', text=VERSE[1])
    second = shown()
    t.check(first != second, 'the two slides look the same')
    t.do('black', black=True)
    time.sleep(4.5)  # the video goes from the window meanwhile
    t.do('black', black=False)
    same('after Black', second)
    t.do('action/operator::ToggleClearBackground', hide_background=True)
    time.sleep(4.5)
    t.do('previous', text=VERSE[0])
    t.do('action/operator::ToggleClearBackground', hide_background=False)
    same('a new slide, then the background back', first)
    t.do('clear', 'action/operator::ToggleClearBackground', hide_background=True, message='Car AB 123 is blocking the gate')
    time.sleep(4.5)
    t.do('action/operator::ToggleClearBackground', 'song/Amazing Grace', 'next', hide_background=False, text=VERSE[0])
    same('the message on black, then a slide with a video', first)


@alone
def s_video_changes(t: Run) -> None:
    """From one video to another (items and backgrounds, with the fade, through Black and through Clear all), in every
    picture the desktop shows: the old video never comes back once it began to go, nor does the new one go again.
    Windows only: elsewhere nothing here gives every picture shown."""
    if sys.platform != 'win32':
        return
    app = t.start('window,songs,bible,colours')
    video_items(t, 'red', 'blue')
    t.do('output', wait={'outputs_open': 1})
    red, green, blue = 0, 1, 2
    song, verse = ('song/Amazing Grace', 'next'), ('bible/jn 3:16', 'next')
    t.do(*song, live_ix=0)
    time.sleep(1.5)

    def change(what: str, old: int, new: int, *lines, through: tuple = (), end: tuple = ()) -> None:
        def act() -> None:
            for part in (through, lines, end):
                if part:
                    t.do(*part)
                    time.sleep(0.6 if part is not lines or end else 0)  # past Black's fade

        seen = film(t, 3.0 if through else 1.5, act)
        least, most = 255.0, 0.0
        for n, picture in enumerate(seen):
            t.check(picture[old] < least + 40, f'{what}: the old video is back in picture {n}: {story(seen)}')
            t.check(picture[new] > most - 40, f'{what}: the new video goes again in picture {n}: {story(seen)}')
            least, most = min(least, picture[old]), max(most, picture[new])
        t.check(least < 40 and most > 100, f'{what}: it never changed: {story(seen)}')

    def story(seen: list) -> str:
        runs = []
        for picture in seen:
            colour = '/'.join(f'{c:.0f}' for c in picture)
            if not runs or runs[-1][0] != colour:
                runs.append([colour, 0])
            runs[-1][1] += 1
        return ' '.join(f'{colour} x{n}' for colour, n in runs)

    for n in range(5):  # an item that ends in a theme's video, the change that showed the old one again, more often
        change('a background to an item', blue, red, 'item/1', 'next')
        change('an item to a background', red, green if n % 2 else blue, *(verse if n % 2 else song))
        if n % 2:
            change('a background to a background', green, blue, *song)
    change('a background to a background', blue, green, *verse)
    change('a background to an item', green, red, 'item/1', 'next')
    change('an item to an item', red, blue, 'item/2', 'next')
    change('an item to an item', blue, red, 'item/1', 'next')
    black = ('black',)
    change('an item to a background through Black', red, green, *verse, through=black, end=black)
    change('a background to a background through Black', green, blue, *song, through=black, end=black)
    change('a background to an item through Black', blue, red, 'item/1', 'next', through=black, end=black)
    # Clear all hides the background until it is asked for again.
    change('an item to a background through Clear all', red, blue, *song, through=('clearall',),
           end=('action/operator::ToggleClearBackground',))


def open_and_close(t: Run, rounds: int, outputs: int = 1, changing: bool = False) -> None:
    """Opens the outputs, shows a video (an item, then a song's background), closes them, over and over, with pauses of
    0 to 0.8 s; `changing`: the video changes too while they open and close. An app that no longer answers fails it, and
    so does one that won't quit after it."""
    item, song = ('item/1', 'next'), ('song/Amazing Grace', 'next')
    for n in range(rounds):
        video, other = (item, song) if n % 2 else (song, item)
        t.do('output', wait={'outputs_open': outputs})
        t.do(*video)
        time.sleep((0.05, 0.3, 0.8, 0)[n % 4])
        if changing:
            t.do(*other)
            time.sleep((0, 0.1, 0.45)[n % 3])
            t.do(*video)
        t.do('output', wait={'outputs_open': 0})
        if changing and n % 2:
            t.do(*(song if n % 4 == 1 else item))
        time.sleep((0, 0.2, 0.7)[n % 3])


def s_video_open_close(t: Run) -> None:
    """Outputs open and close while videos start on them. `app.py soak` does it for longer."""
    t.start('window,songs,video')
    video_items(t, 'red')
    open_and_close(t, 12)


@alone
def s_video_covered(t: Run) -> None:
    """A capture window covered by another app's window (OBS in front) plays its video background smoothly, as window
    capture records it: macOS draws it in the app there, not on a layer the window server then updates only now and then
    (`video::video_plane`). Grabs about 0.2 s apart all differ. On Windows a window of the driver covers it; on macOS it
    is checked only when another app's window covers the whole app (which starts behind whoever works on the machine)."""
    if not PIXELS:
        return
    app = t.start('window,songs,video', turn=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    time.sleep(1.0)
    if sys.platform == 'win32':
        with cover(app.pid, TITLES['output']):
            playing(t, 'the covered output')
            smooth(t, 'the covered output')
    elif (hidden(app.pid, 'output') or '').startswith('covered'):
        smooth(t, 'the covered output')


@alone
def s_video_short_loop(t: Run) -> None:
    """A half-second looping background on an output that shows (a display output, over everything) while the
    operator, minimised, draws no LIVE preview: on macOS the output polls its player often enough to keep the two queued
    copies coming (`video::video_plane`), so its layer never runs dry and shows black. There it is checked only when the
    operator could be minimised, which takes the Accessibility permission for System Events."""
    if not PIXELS:
        return
    app = t.start('display,songs,short_video')
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    if sys.platform == 'win32':
        import ctypes

        win32()[0].ShowWindow(ctypes.c_void_p(window_handle(app.pid, TITLES['operator'])), 7)  # SW_SHOWMINNOACTIVE
        minimised = True
    else:
        minimise = (f'tell application "System Events" to set value of attribute "AXMinimized" of (first window whose '
                    f'name is "{TITLES["operator"]}") of (first process whose unix id is {app.pid}) to true')
        minimised = subprocess.run(['osascript', '-e', minimise], capture_output=True).returncode == 0
    time.sleep(1.5)
    if minimised and not hidden(app.pid, 'output'):
        # On macOS a grab takes about as long as the loop, which then shows the same picture again.
        smooth(t, 'a half-second loop', every=.65 if sys.platform == 'darwin' else 0.)


def s_song_use(t: Run) -> None:
    """A song's slide on an open output is recorded for the CCLI report: a moment after
    the slide, once a day, and at quit when the app quits at once."""
    app = t.start('window,songs')
    t.do('output', wait={'outputs_open': 1})

    def uses() -> list[str]:
        db = sqlite3.connect(app.library)
        try:
            return [title for (title,) in db.execute('SELECT title FROM song_usage ORDER BY title')]
        finally:
            db.close()

    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.step = 'the write after the slide'
    deadline = time.monotonic() + 5
    while uses() != ['Amazing Grace'] and time.monotonic() < deadline:
        time.sleep(0.02)
    t.check(uses() == ['Amazing Grace'], f'song_usage: {uses()}')
    t.do('next', live_ix=1)
    t.do('song/Doxology', item_title='Doxology', cue_ix=0)
    # The channel takes a line every 30 ms, so `quit` comes well inside the write's 100 ms.
    t.step = 'quit at once'
    with open(app.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as f:
        f.write('next\nquit\n')
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'quit ended with {result}')
    t.check(uses() == ['Amazing Grace', 'Doxology'], f'song_usage: {uses()}')


def s_usage_report(t: Run) -> None:
    """The song usage report: a song shown on an output is in it once with its days; with the filter, only the days
    a service is dated."""
    app = t.start('window,songs')
    today, year = time.strftime('%Y-%m-%d'), time.strftime('%Y')

    def report(days: str) -> list[str]:
        path = app.dir / f'{days}.csv'
        path.unlink(missing_ok=True)
        t.do(f'usage/{year}-01-01/{year}-12-31/{days}/{path}')
        t.eventually(lambda: path.is_file() and path.read_text(encoding='utf-8').endswith('\n'), f'no {path.name}')
        return path.read_text(encoding='utf-8').splitlines()[1:]

    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', 'next', live_ix=1)
    t.eventually(lambda: query(app.library, 'SELECT COUNT(*) FROM song_usage') == 1, 'the use was not recorded')
    row = f'Amazing Grace,,,,1,{today},{today}'
    t.check(report('all') == [row], f'the report holds {report("all")}')
    t.check(report('services') == [], f'with no service that day it holds {report("services")}')
    db = sqlite3.connect(app.library, timeout=5)
    with db:
        db.execute("INSERT INTO services (name, date) VALUES ('Sunday', ?)", (today,))
    db.close()
    t.check(report('services') == [row], f'with a service that day it holds {report("services")}')


def s_bible_passage(t: Run) -> None:
    """A reference loads its chapter cued at the verse; live, the caption is the reference and translation."""
    t.start('bible')
    t.do('bible/jn 3:16', item_title='John 3', slides=2, cue_ix=0, live_ix=None, caption='')
    t.do('next', live_ix=0, caption='John 3:16 (QAV)', text='For God so loved the world, that he gave his only begotten Son.')
    t.do('next', live_ix=1, caption='John 3:17 (QAV)')
    t.do('bible/ps 23:2', item_title='Psalms 23', cue_ix=1, live_ix=None, caption='John 3:17 (QAV)')
    t.do('next', live_ix=1, caption='Psalms 23:2 (QAV)', text='He maketh me to lie down in green pastures.', second_text=None)
    t.do('key/secondary-2', 'type/jn 3:16', live_ix=1, item_title='Psalms 23',
         bible_hint='↵  John 3:16 · For God so loved the world, that he gave his only begotten Son.')
    t.do('type/0', bible_hint='John 3 has no verse 160')
    t.do('key/secondary-a', 'type/zzqx vvv', bible_hint='↵  Search for "zzqx vvv"')
    t.do('key/enter', wait={'bible_hint': 'No verse matches "zzqx vvv"'}, live_ix=1)
    t.do('type/v', bible_hint='↵  Search for "zzqx vvvv"')
    t.do('key/secondary-a', 'key/backspace', bible_hint='')
    t.expected_log = ["isn't a reference"]
    t.do('bible/not a book 9', item_title='Psalms 23', live_ix=1, bad=0)


KOREAN = [
    (29, '요엘', 3, {16: 'Joel'}), (43, '요한복음', 3, {16: 'John'}), (45, '로마서', 8, {28: 'Romans'}),
    (46, '고린도전서', 13, {4: 'Corinthians'}), (62, '요한일서', 4, {8: 'First John'}),
]


def s_bible_korean(t: Run) -> None:
    """With a Korean Bible the usual short names open their own books, on the phone too: 요 is John, not Joel, whose
    name begins with it."""
    t.start('remote')
    seed_bible(t.app, '개역', KOREAN)
    t.do('key/secondary-2', 'type/요 3:16', bible_hint='↵  요한복음 3:16 · John')
    t.do('key/enter', 'next', caption='요한복음 3:16 (개역)', text='John')
    for typed, caption, text in (('롬 8:28', '로마서 8:28', 'Romans'), ('고전 13:4', '고린도전서 13:4', 'Corinthians'),
                                 ('요1 4:8', '요한일서 4:8', 'First John'), ('요엘 3:16', '요엘 3:16', 'Joel')):
        t.do(f'bible/{typed}', 'next', caption=f'{caption} (개역)', text=text)
    address = remote_address(t)
    with phone_stream(address) as signed_in:
        bible = until(t, events(signed_in), 'bible', lambda b: b['id'] is not None)['id']
    status, answer = phone(address, {'cmd': 'find_verses', 'bible': bible, 'text': '요 3:16'})
    found = answer.get('data', {}).get('reference') or {}
    t.check(found.get('label') == '요한복음 3:16', f'{status} {answer}')


GOSPEL = [
    (43, 'John', 3, {15: 'Fifteen', 16: 'Sixteen', 17: 'Seventeen', 18: 'Eighteen', 19: 'Nineteen', 36: 'Thirty-six'}),
    (43, 'John', 4, {1: 'One', 2: 'Two', 3: 'Three'}),
]


def s_bible_suggestion(t: Run) -> None:
    """A misspelled book name is answered with the passage it must mean, which a second Enter cues once there was time
    to read it, or a click; editing the text takes it away. The palette and the phone offer it too; a link never does."""
    t.start('songs,bible,remote')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    here = {'item_title': 'Amazing Grace', 'live_ix': 0, 'text': VERSE[0]}
    t.do('key/secondary-2', 'type/Jhon 3:17', bible_suggestion=None, bible_hint='↵  Search for "Jhon 3:17"', **here)
    # Two Enters in a row, as by habit: the second is no answer.
    t.do('key/enter', 'key/enter', bible_suggestion='John 3:17', bible_hint='↵  Did you mean John 3:17?', **here)
    # Enter held down: it opens nothing however long.
    t.do('type/x', 'key/backspace', 'hold/enter', bible_suggestion='John 3:17', **here)
    time.sleep(0.8)
    t.do('hold/enter', 'hold/enter', bible_suggestion='John 3:17', **here)
    t.do('type/8', bible_suggestion=None, bible_hint='↵  Search for "Jhon 3:178"', **here)
    t.do('key/enter', bible_suggestion=None, verse_hits=0, **here)
    t.do('key/backspace', 'key/enter', bible_suggestion='John 3:17', **here)
    time.sleep(0.8)
    t.do('key/enter', bible_suggestion=None, item_title='John 3', cue_ix=1, live_ix=None, text=VERSE[0])
    t.do('song/Amazing Grace', 'next', 'key/secondary-2', 'type/Jhon 3:16', 'key/enter', bible_suggestion='John 3:16', **here)
    t.do('click/left/100/280', bible_suggestion=None, item_title='John 3', cue_ix=0, live_ix=None, text=VERSE[0])
    # What this Bible doesn't have, an everyday word with a number, and no number.
    for typed in ('Jhon 4', 'Jhon 3:99', 'dark 3', 'Jhon'):
        t.do('key/secondary-2', f'type/{typed}', 'key/enter', bible_suggestion=None, item_title='John 3', cue_ix=0)
    # The palette: two fast Enters, or one held down, open nothing; the row stays, and a later Enter takes it.
    waits = {'palette_guess': 'John 3:17', 'item_title': 'Doxology'}
    t.do('song/Doxology', 'key/secondary-k', 'type/Jhon 3:17', palette_again=False, **waits)
    t.do('key/enter', 'key/enter', palette_again=True, **waits)
    time.sleep(0.8)
    t.do('key/enter', palette_guess=None, item_title='John 3', cue_ix=1, live_ix=None, text=VERSE[0])
    t.do('song/Doxology', 'key/secondary-k', 'type/Jhon 3:17', palette_again=False, **waits)
    time.sleep(0.8)
    # An Enter that asks for nothing is no first one.
    t.do('key/shift-enter', palette_again=False, **waits)
    t.do('hold/enter', 'hold/enter', palette_again=True, **waits)
    t.do('type/6', palette_guess=None, item_title='Doxology')
    t.do('key/backspace', palette_again=False, **waits)
    # A click takes it at once.
    t.do('click/left/640/234', palette_guess=None, item_title='John 3', cue_ix=1, live_ix=None)
    # Two mistakes in a long name.
    t.do('song/Doxology', 'key/secondary-k', 'type/Proverbbz 20:9', palette_guess='Proverbs 20:9', item_title='Doxology')
    t.do('key/escape', 'key/escape', palette_guess=None)
    # One letter wrong and no verse: the chapter waits for a second Enter too.
    t.do('song/Doxology', 'key/secondary-k', 'type/johm 3', 'key/enter', palette_guess='John 3', palette_again=True, item_title='Doxology')
    t.do('key/escape', 'key/escape', palette_guess=None)
    t.expected_log = ['"Jhon 3:16" isn\'t a reference']
    t.do('song/Doxology', 'bible/Jhon 3:16', item_title='Doxology')
    address = remote_address(t)
    with phone_stream(address) as signed_in:
        bible = until(t, events(signed_in), 'bible', lambda b: b['id'] is not None)['id']
    status, answer = phone(address, {'cmd': 'find_verses', 'bible': bible, 'text': 'Jhon 3:16'})
    found = answer.get('data', {})
    t.check(found.get('verses') == [] and (found.get('suggestion') or {}).get('label') == 'John 3:16', f'{status} {answer}')
    t.expect(item_title='Doxology', text=VERSE[0])


def s_bible_close_words(t: Run) -> None:
    """Words no verse has are answered with the closest that one has, in the tab, the palette and the phone, and with the
    words the Bibles have now, not those of one replaced or gone. An answer that comes late never lands on other words."""
    app = t.start('songs,bible,remote')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    here = {'item_title': 'Amazing Grace', 'live_ix': 0, 'text': VERSE[0]}
    t.do('key/secondary-2', 'type/shepherd', 'key/enter', verse_hits=1, verse_hits_for=None, **here)
    t.do('key/secondary-2', 'type/the lord is my shephard', 'key/enter', wait={'verse_hits_for': 'the lord is my shepherd'},
         verse_hits=1, **here)
    t.do('click/left/100/272', item_title='Psalms 23', cue_ix=0, live_ix=None, text=VERSE[0])
    # Nothing near, a word the Bible has beside one it hasn't, and a short word.
    for typed in ('zebra', 'shephard zebra', 'teh'):
        t.do('key/secondary-2', f'type/{typed}', 'key/enter', verse_hits=0)
        time.sleep(0.3)
        t.expect(verse_hits=0, verse_hits_for=None)
    # An answer that comes when another text is typed is not shown.
    t.do('slow_search/800', 'key/secondary-2', 'type/shephard', 'key/enter', 'type/s', verse_hits=0)
    time.sleep(1.2)
    t.expect(verse_hits=0, verse_hits_for=None)

    # The palette: Enter opens nothing before the closest verses are there, as they come, or twice in a row.
    waits = {'palette_guess': 'Psalms 23:1', 'item_title': 'Doxology'}
    t.do('slow_search/600', 'song/Doxology', 'key/secondary-k', 'type/shephard', 'hold/enter', palette_guess=None, item_title='Doxology')
    t.do(wait={'palette_guess': 'Psalms 23:1'}, item_title='Doxology')
    t.do('hold/enter', palette_again=True, **waits)
    t.do('key/enter', 'key/enter', palette_again=True, **waits)
    time.sleep(0.8)
    t.do('key/enter', palette_guess=None, item_title='Psalms 23', cue_ix=0, live_ix=None, text=VERSE[0])
    # An answer for "shephard" that comes once "shephard zebra" is typed adds no row; exact rows are there at once.
    t.do('song/Doxology', 'slow_search/800', 'key/secondary-k', 'type/shephard', 'type/ zebra')
    time.sleep(1.8)
    t.do('key/enter', 'key/escape', 'key/escape', item_title='Doxology')
    t.do('key/secondary-k', 'type/shepherd', 'key/enter', item_title='Psalms 23', cue_ix=0)
    seed_bible(app, 'Second', [(19, 'Psalms', 24, {1: 'A saviour and a shepherd'})])
    t.expect(bible='Second')
    t.do('song/Doxology', 'key/secondary-k', 'type/savior', wait={'palette_guess': 'Psalms 24:1'})
    t.do('key/enter', palette_again=True, item_title='Doxology')
    time.sleep(0.8)
    t.do('key/enter', item_title='Psalms 24', cue_ix=0, live_ix=None, text=VERSE[0])

    # Replaced by one with other words, then removed.
    t.do('slow_search/0', 'key/secondary-2', 'type/savior', 'key/enter', wait={'verse_hits_for': 'saviour'}, verse_hits=1)
    path = app.dir / 'seed' / 'Second.xml'
    path.write_text(path.read_text(encoding='utf-8').replace('saviour', 'redeemer'), encoding='utf-8')
    t.do(f'import/{path}', wait={'verse_hits': 0}, bibles=2, bible='Second')
    t.do('key/secondary-2', 'type/redeemar', 'key/enter', wait={'verse_hits_for': 'redeemer'}, verse_hits=1)
    t.do('key/secondary-2', 'type/savior', 'key/enter', verse_hits=0)
    time.sleep(0.3)
    t.expect(verse_hits=0, verse_hits_for=None)
    address = remote_address(t)
    with phone_stream(address) as signed_in:
        bible = until(t, events(signed_in), 'bible', lambda b: b['id'] is not None)['id']
    for typed, close, found in (('redeemar', 'redeemer', 1), ('savior', None, 0), ('redeemer', None, 1)):
        status, answer = phone(address, {'cmd': 'find_verses', 'bible': bible, 'text': typed})
        data = answer.get('data', {})
        t.check(data.get('close') == close and len(data.get('verses', [])) == found, f'{typed}: {status} {answer}')
    t.do('key/secondary-2', 'click/left/60/106', 'key/up', 'key/enter', dialog=True, bibles=2)
    t.do(*DO_IT, wait={'bibles': 1, 'bible': 'QAV'}, dialog=False)
    t.do('key/secondary-2', 'type/redeemar', 'key/enter', verse_hits=0)
    time.sleep(0.3)
    t.expect(verse_hits=0, verse_hits_for=None)
    t.do('key/secondary-2', 'type/shephard', 'key/enter', wait={'verse_hits_for': 'shepherd'}, verse_hits=1, text=VERSE[0])


def s_bible_parts(t: Run) -> None:
    """A list of verses and a range over chapters: Next goes from one part to the next, each
    with its own caption, + and - grow the list at its ends, and in a service the item ends with it, as NEXT said. A part this
    Bible lacks loads nothing."""
    t.start('remote')
    seed_bible(t.app, 'QAG', GOSPEL)
    t.do('bible/jn 3:16,18', item_title='John 3:16, 18', cue_ix=1, live_ix=None)
    t.do('next', caption='John 3:16 (QAG)', text='Sixteen')
    t.check(stage_next(t) == 'Eighteen', f'NEXT is {stage_next(t)!r}, not the next part')
    t.do('next', caption='John 3:18 (QAG)', text='Eighteen')
    t.do('previous', 'type/+', item_title='John 3:16, 18–19', caption='John 3:18–19 (QAG)', text='¹⁸ Eighteen ¹⁹ Nineteen')
    # The verse before the list, grown: a passage of its own, with the verses the list left out.
    t.do('first', caption='John 3:15 (QAG)')
    t.do('type/+', 'type/+', item_title='John 3', caption='John 3:15–17 (QAG)', text='¹⁵ Fifteen ¹⁶ Sixteen ¹⁷ Seventeen')
    # - adds the verse before, to a list before its first part; not past the chapter's start, nor while locked.
    t.do('bible/jn 3:17', 'next', 'type/-', item_title='John 3', caption='John 3:16–17 (QAG)', text='¹⁶ Sixteen ¹⁷ Seventeen')
    t.do('lock', 'type/-', caption='John 3:16–17 (QAG)')
    t.do('lock', 'type/-', 'type/-', caption='John 3:15–17 (QAG)')
    t.do('bible/jn 3:16,18', 'next', 'next', 'type/-', item_title='John 3:15–16, 18', caption='John 3:15–16 (QAG)')
    t.do('bible/jn 3:18-99, 4:2', item_title='John 3:18–36; 4:2')
    t.do('bible/jn 3:36-4:2', item_title='John 3:36–4:2')
    t.do('next', caption='John 3:36 (QAG)', text='Thirty-six')
    t.do('next', caption='John 4:1–2 (QAG)', text='¹ One ² Two')
    # The Sermon Listener goes on from the chapter on screen, not the one the passage starts in.
    t.do('hear/and the next verse says', heard=['John 4:3'])
    t.do('next', caption='John 4:3 (QAG)')
    t.expected_log = ["isn't a reference"]
    t.do('bible/jn 3:16, 20', 'bible/jn 3:18,16', item_title='John 3:36–4:2', caption='John 4:3 (QAG)')
    parts = {'kind': 'passage', 'bible_id': 1, 'book': 43, 'chapter': 3, 'verse_start': 16, 'verse_end': 17,
             'label': 'John 3:16–17; 4:2', 'more': [[4, 2, 2]]}
    import_service(t, 'Parts', [parts, custom('Welcome', 'Welcome home')], passages=[{'item': 0, 'translation': 'QAG', 'verses': []}])
    t.do('item/1', 'next', item_title='John 3:16–17; 4:2', caption='John 3:16–17 (QAG)')
    t.do('next', caption='John 4:2 (QAG)', text='Two')
    t.check(stage_next(t) == 'Welcome home', f'NEXT is {stage_next(t)!r}, not the next item')
    t.do('next', item=2, cue_ix=0, text='Two')
    t.do('key/[', item=1, cue_ix=1)


def s_listener(t: Run) -> None:
    """Words the recognizer heard queue their references, newest first; nothing is cued or shown until one is loaded."""
    t.start('bible')
    t.do('hear/Turn with me to John three', heard=[])
    t.do('hear/Turn with me to John three sixteen please', heard=['John 3:16'], item_title='', cue_ix=None, live_ix=None)
    t.do('hear/Turn with me to John three sixteen please and Psalm 23 verse 2 says', heard=['Psalms 23:2', 'John 3:16'])
    t.do('action/operator::ShowListener', tab='listen')
    t.do('key/enter', item_title='Psalms 23', cue_ix=1, live_ix=None, text='')
    t.do('next', caption='Psalms 23:2 (QAV)')
    # "Verse 17" follows the last reference heard, "next verse" only to a verse that is there.
    text = 'Turn with me to John three sixteen please and Psalm 23 verse 2 says. Back to John 3 16 and verse 17 says'
    t.do(f'hear/{text}', heard=['John 3:17', 'Psalms 23:2', 'John 3:16'], caption='Psalms 23:2 (QAV)')
    t.do(f'hear/{text} so, and the next verse says', heard=['John 3:17', 'Psalms 23:2', 'John 3:16'])
    # The bin over the list.
    t.do('click/left/260/260', heard=[], caption='Psalms 23:2 (QAV)')
    t.do('key/secondary-z', heard=['John 3:17', 'Psalms 23:2', 'John 3:16'])


def s_listener_loaded(t: Run) -> None:
    """The loaded passage is where "next verse" starts; a verse quoted without its reference queues, marked, unshown."""
    t.start('songs,bible')
    t.do('bible/jn 3:16', 'hear/and the next verse says', heard=['John 3:17'], item_title='John 3', cue_ix=0, live_ix=None)
    t.do('hear/For God so loved the world, that he gave his only begotten Son, amen', heard=['John 3:17'])
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    # Seven of its words; the last one heard may still change.
    t.do('hear/As it is written, he maketh me to lie down in', heard=['John 3:17'])
    t.do('hear/As it is written, he maketh me to lie down in green', heard=['Psalms 23:2 (quoted)', 'John 3:17'],
         item_title='Amazing Grace', live_ix=0, text=VERSE[0])
    t.do('action/operator::ShowListener', 'key/enter', item_title='Psalms 23', cue_ix=1, live_ix=None, text=VERSE[0])


def s_look_themes(t: Run) -> None:
    """An output's look draws songs in its theme and passages in its Bible theme, whose background stays when the
    passage is cleared, also from under the logo."""
    t.start('stream,songs,bible,logo')
    t.do('output', wait={'outputs_open': 1}, output_themes=['Lower third'])
    passage, song = ['Light'], ['Lower third']
    t.do('bible/jn 3:16', 'next', live_ix=0, theme_name='Default', output_themes=passage)
    t.do('key/escape', cleared=True, output_themes=passage)
    t.do('next', cleared=False, output_themes=passage)
    t.do('logo', logo=True, output_themes=song)
    t.do('key/escape', logo=False, cleared=True, output_themes=passage)
    t.do('next', 'clearall', cleared=True, output_themes=passage)
    t.do('song/Amazing Grace', output_themes=passage)
    t.do('next', live_ix=0, text=VERSE[0], output_themes=song)
    t.do('key/escape', cleared=True, output_themes=song)


def s_look_lines(t: Run) -> None:
    """An output's look keeps it to two lines: a longer slide's lines are joined there, a line and its translation as
    one, with no more keys to press; passages and slides short enough stay as they are, and so does the shared slide."""
    app = t.start('stream,songs,bible')
    folder = app.dir / 'seed' / 'lines'
    folder.mkdir(parents=True, exist_ok=True)
    four, two = ['One one', 'Two two', 'Three three', 'Four four'], ['Five', 'Six']
    (folder / 'Four Lines.txt').write_text('Four Lines\n\n' + '\n\n'.join('\n'.join(v) for v in (four, two)) + '\n', encoding='utf-8')
    second = [f'Salin {n}' for n in range(1, 5)]
    verse = lambda lang, lines: f'<verse name="v1" lang="{lang}"><lines>{"<br/>".join(lines)}</lines></verse>'
    (folder / 'Two Languages.xml').write_text(
        '<?xml version="1.0" encoding="UTF-8"?><song xmlns="http://openlyrics.info/namespace/2009/song" version="0.9">'
        '<properties><titles><title>Two Languages</title></titles></properties>'
        f'<lyrics>{verse("en", four)}{verse("fil", second)}</lyrics></song>', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': len(SONGS) + 2})
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Four Lines', slides=2)
    t.do('next', live_ix=0, text='\n'.join(four), output_texts=['One one / Two two\nThree three / Four four'])
    t.do('next', live_ix=1, output_texts=['Five\nSix'])
    t.do('previous', live_ix=0, output_texts=['One one / Two two\nThree three / Four four'])
    t.do('song/Two Languages', 'next', live_ix=0, second_text='\n'.join(second), output_texts=[
        'One one / Two two\nSalin 1 / Salin 2\nThree three / Four four\nSalin 3 / Salin 4'])
    t.do('bible/jn 3:16', 'next', live_ix=0, output_texts=[VERSES[2][3][16]])


def s_small_text(t: Run) -> None:
    """A slide with so much text that it is drawn small carries the warning, alone in its item; short ones and a Bible
    passage don't."""
    app = t.start('songs,bible')
    folder = app.dir / 'seed' / 'small'
    folder.mkdir(parents=True, exist_ok=True)
    # One long line: Lines per slide would split several.
    long = ' '.join([VERSE[1].replace('\n', ' ')] * 20)
    (folder / 'Small Text.txt').write_text(f'Small Text\n\n{VERSE[0]}\n\n{long}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': len(SONGS) + 1})
    t.do('song/Small Text', slides=2, small_slides=1)
    t.do('song/Amazing Grace', slides=3, small_slides=0)
    t.do('bible/jn 3:16', slides=2, small_slides=0)


def s_bible_zip(t: Run) -> None:
    """A Bible zip as eBible.org makes them (USFX) imports with its name and licence line, and a verse joined with the
    one before is found by its own number, also late in a chapter; one in a heading's paragraph is there too."""
    app = t.start('bible')
    text = ('<?xml version="1.0" encoding="utf-8"?><usfx><languageCode>xxx</languageCode><book id="JHN"><h>Juan</h><c id="3"/>'
            '<s style="s1">A heading</s><p><v id="16"/>First words<f caller="+"><ft>a note</ft></f>.<ve/>'
            '<v id="17-18"/>Joined words.<ve/><v id="19"/>Next words.<ve/><v id="20-21"/>Last words.<ve/></p>'
            '<p sfm="qa">BETH. <v id="22"/>Words in a heading,<ve/></p><p sfm="qm">and their last line.</p></book></usfx>')
    details = ('<?xml version="1.0"?><DBLMetadata><identification><name>Test Bible</name></identification><copyright><statement><p>'
               'Copyright © 2026 Nobody</p></statement></copyright><x>http://creativecommons.org/licenses/by/4.0/</x></DBLMetadata>')
    path = app.dir / 'seed' / 'test_usfx.zip'
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        z.writestr('test_usfx.xml', text)
        z.writestr('testmetadata.xml', details)
    t.do(f'import/{path}', wait={'bibles': 2}, bible='Test Bible', bible_copyright='Copyright © 2026 Nobody, CC BY 4.0')
    t.do('bible/jn 3:18', item_title='Juan 3', slides=5, cue_ix=1)
    t.do('next', live_ix=1, text='Joined words.', caption='Juan 3:17–18 (Test Bible)')
    t.do('bible/jn 3:21', 'next', live_ix=3, text='Last words.', caption='Juan 3:20–21 (Test Bible)')
    t.do('bible/jn 3:22', 'next', live_ix=4, text='Words in a heading, and their last line.')
    t.do(f'import/{path}', wait={'bible': 'Test Bible'}, bibles=2)


def s_rename_bible(t: Run) -> None:
    """*Rename…* in the translation menu changes the caption on screen at once, behind another item with the next slide,
    and a service's passage still loads. No name, or another Bible's, changes nothing
    and leaves the dialog open."""
    app = t.start('service,bible')
    rename = ['key/secondary-2', 'click/left/60/106', 'key/up', 'key/up', 'key/enter']
    t.do('bible/jn 3:16', 'header/add', 'next', service_items=5, caption='John 3:16 (QAV)')
    t.do(*rename, dialog=True, bible='QAV')
    t.do('type/Short', 'key/enter', dialog=False, bible='Short', live_ix=0, caption='John 3:16 (Short)')
    t.do(*rename, 'key/backspace', 'key/enter', dialog=True, bible='Short')
    t.do('key/escape', dialog=False)
    t.do('item/1', 'next', caption='')
    t.do('item/5', 'next', item_title='John 3', live_ix=0, caption='John 3:16 (Short)', text=VERSES[2][3][16])
    seed_bible(app, 'Other', [(43, 'John', 3, {16: 'Other sixteen', 17: 'Other seventeen'})])
    t.do(*rename, 'type/Short', 'key/enter', dialog=True, bible='Other', bibles=2)
    t.do('key/escape', dialog=False)
    time.sleep(0.5)  # a dialog fading out still takes the clicks
    t.do('second_bible/Short', 'bible/jn 3:16', 'next', caption='John 3:16 (Other / Short)')
    t.do(*rename, 'type/New', 'key/enter', bible='New', caption='John 3:16 (New / Short)')
    t.do('song/Amazing Grace', *rename, 'type/Newer', 'key/enter', bible='Newer', caption='John 3:16 (New / Short)')
    t.do('previous', 'next', live_ix=1, caption='John 3:17 (Newer / Short)')


def s_remove_bible(t: Run) -> None:
    """*Remove…* in the translation menu takes the chosen Bible away in the background: the words on screen stay, the
    next Bible is chosen, and its verses are found."""
    app = t.start('bible')
    seed_bible(app, 'Second', [(43, 'John', 3, {16: 'Second sixteen'})])
    t.do(f'import/{app.dir / "seed" / "Second.xml"}', wait={'bibles': 2}, bible='Second')
    t.do('bible/jn 3:16', 'next', caption='John 3:16 (Second)', text='Second sixteen')
    # The Enter that brought the question up, held down, doesn't answer it. The next one is *Cancel*, and Tab goes to *Remove*.
    t.do('key/secondary-2', 'click/left/60/106', 'key/up', 'hold/enter', 'hold/enter', 'hold/enter', dialog=True, bibles=2)
    t.do('key/enter', dialog=True, bibles=2)
    t.do('key/enter', dialog=False, bibles=2, bible='Second')
    t.do('key/secondary-2', 'click/left/60/106', 'key/up', 'key/enter', dialog=True)
    t.do(*DO_IT, wait={'bibles': 1, 'bible': 'QAV'}, dialog=False, text='Second sixteen')
    t.do('bible/jn 3:16', 'next', caption='John 3:16 (QAV)', text=VERSES[2][3][16])
    left = query(app.library, 'SELECT COUNT(*) FROM verses JOIN bibles ON bibles.id = bible_id WHERE text LIKE \'Second%\'')
    t.check(left == 0, f'{left} of its verses are still in the library')

    # A whole Bible takes a moment to go: one chosen meanwhile stays, with the verses found in it.
    seed_bible(app, 'Third', [(43, 'John', 3, {16: 'Third sixteen'})])
    t.do(f'import/{app.dir / "seed" / "Third.xml"}', wait={'bibles': 2})
    t.do(f'import/{full_bible(app)}', wait={'bibles': 3}, bible='Full Bible')
    t.do('key/secondary-2', 'click/left/60/106', 'key/up', 'key/enter', *DO_IT, 'click/left/60/106', 'key/down', 'key/down',
         'key/enter', 'key/secondary-2', 'type/loved', 'key/enter', bible='QAV', verse_hits=1)
    t.do(wait={'bibles': 2}, bible='QAV', verse_hits=1)


def s_song_files(t: Run) -> None:
    """A folder of other apps' song files imports every song it can read: a VideoPsalm songbook (bare keys, raw line
    breaks) brings its sections, chords and order, and an OnSong file its own section labels, also one letter long."""
    app = t.start('songs')
    folder = app.dir / 'seed' / 'files'
    folder.mkdir(parents=True, exist_ok=True)
    (folder / 'Book.json').write_text(
        '{Songs:[{ID:1,Author:"Ana Cruz",Sequence:"V1 C1 V2 C1",Verses:[{Text:"First [G]verse"},{ID:2,\nText:"The chorus,\nits second line"},'
        '{ID:3,Text:"Second verse"}],\nText:"Songbook Song"},{Verses:[{Text:"Only verse"}],Text:"Other Song"}],Text:"Book"}', encoding='utf-8')
    (folder / 'Chart.onsong').write_text('OnSong Song\nAna Cruz\nKey: G\n\nRefrein:\n[G]Sung words\n\nC:\nThe chorus\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 6})
    t.do('song/OnSong Song', 'next', slides=2, live_ix=0, text='Sung words')
    t.do('song/Songbook Song', 'next', slides=4, live_ix=0, text='First verse')
    t.do('next', text='The chorus,\nits second line')
    t.do('last', live_ix=3, text='The chorus,\nits second line')


def s_bilingual_song(t: Run) -> None:
    """A song with a translation shows its second-language lines under the first."""
    t.start('service')
    t.do('song/Bilingual Hymn', item_title='Bilingual Hymn', slides=1, second_text=None)
    t.do('next', text='Holy holy holy\nLord God Almighty', second_text='Santo santo santo\nSeñor Dios Todopoderoso')
    t.do('song/Amazing Grace', 'next', text=VERSE[0], second_text=None)


def custom(title: str, text: str) -> dict:
    """A custom slide, for `import_service`."""
    return {'kind': 'custom', 'title': title, 'text': text, 'theme_id': None}


def import_service(t: Run, name: str, items: list, files: dict | None = None, answer: tuple = (), **content) -> None:
    """Opens a new service of `items`, through a package as a user would import it. `files`: the bytes
    of its media files by name. `answer`: the keys for the question about its songs, when it must ask one."""
    path = t.app.dir / 'seed' / f'{name}.wbservice'
    path.parent.mkdir(parents=True, exist_ok=True)
    write_package(path, name, items, files, **content)
    # The count alone may be the open service's too.
    shown = [('service_id', False, t.app.state()['service_id']),
             ('service_items', True, sum(item['kind'] != 'header' for item in items))]
    if answer:
        t.do(f'import/{path}', wait={'dialog': True})
        t.do(*answer, wait=shown, dialog=False)
    else:
        t.do(f'import/{path}', wait=shown)


def s_service_items(t: Run) -> None:
    """A service of several items: item/<n>, item/next, and Next at an item's end loading the next one cued."""
    t.start('service')
    t.expect(tab='service', service_items=4, item=None, live_item=None)
    t.do('item/1', item=1, item_title='Amazing Grace', slides=3, cue_ix=0, live_ix=None, live_item=None)
    t.do('next', 'next', 'next', live_ix=2, live_item=1, live_item_title='Amazing Grace', text=VERSE[2])
    # At the item's end Next loads the following item cued: nothing new is shown until the press after.
    t.do('next', item=2, item_title='Bilingual Hymn', cue_ix=0, live_ix=None, live_item=1, text=VERSE[2])
    t.do('next', live_ix=0, live_item=2, live_item_title='Bilingual Hymn', text='Holy holy holy\nLord God Almighty')
    t.do('item/next', item=3, item_title='Welcome', slides=2, cue_ix=0, live_item=2)
    t.do('item/previous', item=2, item_title='Bilingual Hymn')
    t.do('item/4', item=4, item_title='QA Picture')
    t.do('item/next', item=4)
    t.do('item/3', 'next', 'next', item=3, live_ix=1, live_item=3, text='Please stand')
    t.do('next', 'next', item=4, live_ix=0, live_item=4)
    t.do('next', item=4, live_ix=0, live_item=4)
    t.expected_log = ['The service has no item 9']
    t.do('item/9', item=4, bad=0)


def s_check_service(t: Run) -> None:
    """*Check service…* names what is wrong in the room (a hidden output, missing displays and fonts, an old backup)
    before what is wrong in the items, and says nothing about a room that is ready."""
    app = t.start('window,service')

    def check() -> list[str]:
        t.do('check_service')
        t.eventually(lambda: app.state()['check'] is not None, 'the check never came')
        return app.state()['check']

    items = ['2 songs have no CCLI number or copyright line: Amazing Grace, Bilingual Hymn']
    t.expect(check=None)
    found = check()
    t.check(found == ['Not projecting', 'No backup has been made yet'] + items, f'found {found}')
    # Space, the next slide's key, doesn't press the first row's *Show output*.
    t.do('key/space', 'quiet/300', dialog=True, outputs_open=0)
    t.do('key/escape')
    t.do('output', wait={'outputs_open': 1})
    # Closed and checked again after a backup: only the items are left.
    t.do('auto_backup')
    t.eventually(lambda: query(app.library, "SELECT value FROM settings WHERE key = 'last_backup'"), 'last_backup is not set')
    t.do('check_service', wait={'check': items})
    t.step = 'another room'
    app.stop()
    gone = [{'name': 'Main', 'target': 'window', 'enabled': True, 'look': 'Full'},
            {'name': 'Foyer', 'target': {'display': 'gone'}, 'enabled': True, 'look': 'Full'}]
    app.settings(outputs=json.dumps(gone), stage_display='gone', last_backup='2020-01-01')
    db = sqlite3.connect(app.library)
    with db:
        db.execute("UPDATE themes SET data = json_set(data, '$.font_family', 'No Such Font') WHERE id = 1")
    db.close()
    app.launch()
    # The words in the pane are about what the audience sees, not about the other display that is missing.
    t.do('item/1', 'output', 'next', wait={'outputs_open': 1}, status='On the screen')
    t.do('output', outputs_open=0, status='Not projecting')
    found = check()
    t.check(found[:4] == ['No display for "Foyer": its projector or screen isn\'t connected',
                          'Stage display disconnected. It comes back when the display reconnects.', 'Not projecting',
                          'The font "No Such Font" of theme "Default" isn\'t on this computer: another font shows instead'],
            f'found {found}')
    t.check(found[4].startswith('Last backup was ') and found[5:] == items, f'found {found}')


def s_public_domain(t: Run) -> None:
    """*Check service…* asks no CCLI number of a song nobody owns."""
    t.start()
    song = lambda id, title, rights: {'id': id, 'title': title, 'lyrics': '[Verse 1]\nHoly', 'copyright': rights}
    songs = [song(1, 'Old Hymn', 'Public domain'), song(2, 'New Song', '© 2004 Someone')]
    import_service(t, 'Rights', [{'kind': 'song', 'song_id': s['id'], 'title': s['title']} for s in songs], songs=songs)
    t.do('check_service')
    t.eventually(lambda: t.app.state()['check'] is not None, 'the check never came')
    found = t.app.state()['check']
    t.check(found[-1] == '1 song has no CCLI number or copyright line: New Song', f'found {found}')


def s_only_other_display_missing(t: Run) -> None:
    """The projector's output is off and the other one's display isn't connected: nothing is said about a projector."""
    app = t.start('songs')
    app.stop()
    app.settings(outputs=json.dumps([
        {'name': 'Main', 'target': 'window', 'enabled': False, 'look': 'Full'},
        {'name': 'Foyer', 'target': {'display': 'gone'}, 'enabled': True, 'look': 'Full'}]))
    app.launch()
    t.do('song/Amazing Grace', 'next', status='Not projecting')
    t.do('output', outputs_open=0, status='No display connected')
    t.do('output', status='Not projecting')


def s_print(t: Run) -> None:
    """Every choice of the Print dialog writes a PDF; the guide is one page also when the text is set to the largest.
    Chords above the words take room on a song's sheet, and none on one without chords."""
    app = t.start('service')
    folder = app.dir / 'chords'
    folder.mkdir()
    # 16 lines at 24 pt fill most of a page; with a row of chords over each they need two.
    (folder / 'Chorded.txt').write_text('Chorded\n\n[Verse 1]\n' + '[G]Amazing [C]grace\n' * 16, encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': app.state()['songs'] + 1})
    app.stop()
    app.settings(print_text='24')
    app.launch()

    def pages(what: str, name: str = '') -> int | None:
        path = app.dir / f'{name or what}.pdf'
        t.do(f'print/{what}/{path}')
        t.eventually(lambda: path.is_file() and path.read_bytes().rstrip().endswith(b'%%EOF'), f'no {path.name}')
        pdf = path.read_bytes()
        t.check(pdf.startswith(b'%PDF'), f'{path.name} is no PDF')
        count = re.search(rb'/Count (\d+)', pdf)  # in the clear in Core Text's PDFs
        return int(count[1]) if count else None

    t.do('item/1')
    found = {what: pages(what) for what in ('run', 'lyrics', 'song', 'index', 'guide')}
    t.check(found['guide'] in (1, None), f'the guide is not one page: {found}')
    t.do('song/Chorded', item_title='Chorded')
    plain = pages('song', 'plain')
    app.stop()
    app.settings(print_chords='on')
    app.launch()
    t.do('item/1')
    t.check(pages('song', 'no-chords') == found['song'], 'a song without chords got longer')
    t.do('song/Chorded', item_title='Chorded')
    chorded = pages('song', 'chorded')
    t.check((plain, chorded) in ((1, 2), (None, None)), f'{plain} pages without chords, {chorded} with')
    pages('lyrics', 'chorded-service')
    t.do('edit/1', *['type/[G] [C]', 'key/enter'] * 20, editor='song')
    unsaved = pages('song', 'unsaved')
    t.check((found['song'], unsaved) in ((1, 2), (None, None)), f'{found["song"]} pages saved, {unsaved} with the typed chords')
    t.do('key/escape', 'quiet/300')


def s_overshoot(t: Run) -> None:
    """Previous after one Next too many, or after loading anything else, goes back to the item and slide on air. The
    screen keeps its words until a press that shows a slide."""
    t.start('service,bible')
    on_air = dict(item=1, item_title='Amazing Grace', slides=3, live_ix=2, cue_ix=None, live_item=1, text=VERSE[2])
    t.do('item/1', 'next', 'next', 'next', 'next', item=2, cue_ix=0, live_ix=None, live_item=1, text=VERSE[2])
    t.do('previous', **on_air)
    t.do('next', item=2, cue_ix=0, live_ix=None, text=VERSE[2])
    t.do('previous', 'previous', live_ix=1, text=VERSE[1])
    t.do('next', live_ix=2)
    t.do('song/Amazing Grace', item=None, cue_ix=0, live_ix=None, live_item=1, text=VERSE[2])
    t.do('bible/ps 23:2', item_title='Psalms 23', live_ix=None, text=VERSE[2])
    t.do('item/1', item=1, live_ix=None, text=VERSE[2])
    t.do('previous', **on_air)
    # Cleared, it goes back without bringing the words back; the press after does.
    t.do('item/3', 'clear', cleared=True, text='')
    t.do('previous', **{**on_air, 'cleared': True, 'text': ''})
    t.do('previous', **on_air, cleared=False)
    # Once the other item has shown a slide, Previous is about that one.
    t.do('song/Amazing Grace', 'next', 'next', item=None, live_ix=1, live_item=None, text=VERSE[1])
    t.do('previous', item=None, live_ix=0, text=VERSE[0])
    # Next at its end, item 2 loaded: back to the song, and `]` still goes on to item 2.
    t.do('item/next', item=2, live_ix=None, text=VERSE[0])
    t.do('previous', item=None, item_title='Amazing Grace', live_ix=0)
    t.do('item/next', 'next', item=2, live_item=2)
    # Taken out of the service while on air: it comes back as no item of it, and `]` goes on to what followed it.
    t.do('key/backspace', service_items=3, item=None, live_ix=0)
    t.do('item/2', item_title='Welcome', live_ix=None)
    t.do('previous', item=None, item_title='Bilingual Hymn', live_ix=0, text='Holy holy holy\nLord God Almighty')
    t.do('item/next', item=2, item_title='Welcome')


def s_previous_item(t: Run) -> None:
    """Previous on an item's first slide loads the item before with its last slide ready, and the screen keeps its words:
    Previous again shows that slide, Next returns to the item on air. Nothing before the first item; a passage starts at
    its own verses; a slide picked with the arrows is what Next shows again."""
    t.start('service,bible')
    hymn = 'Holy holy holy\nLord God Almighty'
    on_air = dict(item=2, live_item=2, live_ix=0, cue_ix=None, text=hymn)
    t.do('item/2', 'next', **on_air)
    ready = dict(item=1, item_title='Amazing Grace', cue_ix=2, live_ix=None, live_item=2, text=hymn)
    t.do('previous', **ready)
    t.do('next', **on_air)
    t.do('previous', **ready)
    t.do('previous', item=1, live_item=1, live_ix=2, cue_ix=None, text=VERSE[2])
    t.do('next', item=2, cue_ix=0, live_ix=None, text=VERSE[2])
    t.do('previous', item=1, live_ix=2, text=VERSE[2])
    t.do('first', 'previous', item=1, live_ix=0, text=VERSE[0])
    # Cleared words come back before anything moves on.
    t.do('item/2', 'next', 'clear', cleared=True, text='')
    t.do('previous', **on_air, cleared=False)
    # Loaded with `[`, the way back is still Previous.
    t.do('item/previous', item=1, cue_ix=0, live_ix=None)
    t.do('previous', **on_air)
    # The operator picks another slide of the item gone back to.
    t.do('previous', **ready)
    t.reach('slides')
    t.do('key/up', cue_ix=1, text=hymn)
    t.do('next', item=1, live_item=1, live_ix=1, text=VERSE[1])
    passage = {'kind': 'passage', 'bible_id': 1, 'book': 43, 'chapter': 3, 'verse_start': 17, 'verse_end': 17, 'label': 'John 3:17'}
    import_service(t, 'Reading', [custom('Notice', 'Please sit'), passage, custom('Thanks', 'Thank you')],
                   passages=[{'item': 1, 'translation': 'QAV', 'verses': []}])
    verse = t.do('item/2', 'next', item=2, live_item=2)
    t.do('previous', item=1, cue_ix=0, live_ix=None, live_item=2, text=verse['text'])
    t.do('item/3', 'next', item=3, text='Thank you')
    t.do('previous', item=2, cue_ix=verse['live_ix'], live_ix=None, text='Thank you')
    t.do('previous', live_item=2, live_ix=verse['live_ix'], text=verse['text'])


def s_edit_live_song(t: Run) -> None:
    """Saving an edit to the song on screen puts the corrected words up at once and keeps its slide, also when the edit
    adds slides, when another item is loaded by then, and, on unlocking, while the output is locked."""
    t.start('service')
    t.do('item/1', 'next', 'next', live_ix=1, text=VERSE[1])
    t.do('edit/1', 'type/[Intro]', 'key/enter', 'type/Oh', 'key/enter', editor='song', text=VERSE[1])
    t.do('key/secondary-s', editor=None, item=1, slides=4, live_ix=2, live_item=1, text=VERSE[1])
    t.do('previous', live_ix=1, text=VERSE[0])
    t.do('previous', live_ix=0, text='Oh')
    t.do('edit/1', 'key/down', 'type/Ah ', 'key/secondary-s', live_ix=0, text='Ah Oh')
    t.do('next', live_ix=1, text=VERSE[0])
    t.do('previous', 'lock', 'edit/1', 'key/down', 'type/La ', 'key/secondary-s', locked=True, live_ix=0, text='Ah Oh')
    t.do('lock', locked=False, live_ix=0, text='La Ah Oh')
    # Another item is loaded, its first slide next: the song on screen is still corrected, and the press after shows
    # that slide.
    t.do('last', 'next', item=2, cue_ix=0, live_ix=None, text=VERSE[2])
    t.do('edit/1', *['key/down'] * 12, 'key/end', 'type/ ok', 'key/secondary-s', item=2, cue_ix=0, live_ix=None,
         live_item=1, text=VERSE[2] + ' ok')
    t.do('previous', item=1, live_ix=3, text=VERSE[2] + ' ok')
    t.do('edit/2', 'key/down', 'type/Very ', 'key/secondary-s', item=1, live_ix=3, text=VERSE[2] + ' ok')
    t.do('next', 'next', item=2, live_ix=0, text='Very Holy holy holy\nLord God Almighty')


def s_edit_live_slide(t: Run) -> None:
    """Saving an edit to the custom slide on screen does the same; cleared words stay cleared."""
    t.start('service')
    t.do('item/3', 'next', 'next', live_ix=1, text='Please stand')
    t.do('edit/3', *TO_SLIDE_TEXT, 'type/Hello', 'key/enter', 'key/enter', editor='item', text='Please stand')
    t.do('key/secondary-s', editor=None, item=3, slides=3, live_ix=2, text='Please stand')
    t.do('first', 'edit/3', *TO_SLIDE_TEXT, 'type/Oh ', 'key/secondary-s', live_ix=0, text='Oh Hello')
    t.do('clear', 'edit/3', *TO_SLIDE_TEXT, 'type/Well ', 'key/secondary-s', cleared=True, text='')
    t.do('next', cleared=False, live_ix=0, text='Well Oh Hello')


def s_edit_this_slide(t: Run) -> None:
    """*Edit this slide* opens the editor with the cursor where that slide starts: by a right click on any slide, and by
    its action on the live one. The live slide stays up, and a passage's slides have no such menu."""
    t.start('service,bible')
    t.do('item/1', 'next', 'click/right/600/320', 'key/down', 'key/enter', editor='song', live_ix=0, text=VERSE[0])
    t.do('type/Oh ', 'key/secondary-s', editor=None, live_ix=0, text=VERSE[0])
    t.do('last', live_ix=2, text='Oh ' + VERSE[2])
    t.do('item/3', 'last', 'action/operator::EditSlide', editor='item', live_ix=1, text='Please stand')
    t.do('type/Now ', 'key/secondary-s', editor=None, live_ix=1, text='Now Please stand')
    t.do('bible/jn 3:16', 'next', live_ix=0)
    t.do('click/right/600/160', 'key/down', 'action/operator::EditSlide', editor=None, live_ix=1)


def s_next_keeps_draft(t: Run) -> None:
    """Next at an item's end loads the next item while a song or slide is being edited: the editor stays open with what
    was typed, and no question stops the press after it."""
    t.start('service,bible')
    t.do('item/1', 'last', 'edit/1', 'key/down', 'type/Oh ', editor='song')
    t.do('next', item=2, cue_ix=0, live_ix=None, editor='song', text=VERSE[2])
    t.do('next', item=2, live_ix=0, editor='song', text='Holy holy holy\nLord God Almighty')
    t.do('next', item=3, editor='song')
    t.do('key/secondary-s', editor=None, item=3, live_ix=None, text='Holy holy holy\nLord God Almighty')
    t.do('item/1', 'next', text='Oh ' + VERSE[0])
    passage = {'kind': 'passage', 'bible_id': 1, 'book': 43, 'chapter': 3, 'verse_start': 16, 'verse_end': 17, 'label': 'John 3:16'}
    import_service(t, 'Reading', [custom('Notice', 'Please sit'), passage],
                   passages=[{'item': 1, 'translation': 'QAV', 'verses': []}])
    t.do('item/1', 'next', 'edit/1', *TO_SLIDE_TEXT, 'type/Now ', editor='item')
    t.do('next', item=2, item_title='John 3', editor='item', text='Please sit')
    t.do('key/secondary-s', editor=None, item=2, cue_ix=0, live_item=1, text='Now Please sit')


def s_reopen_place(t: Run) -> None:
    """A custom slide or passage loaded again during a service is cued at the slide it showed last, as NEXT said, and
    starts over once it was through; a song starts at its top. Hiding the outputs forgets it all: a rehearsal doesn't
    set where the service starts."""
    t.start('service,window,remote')
    seed_bible(t.app, 'Psalter', [(19, 'Psalms', 117, {1: 'O praise the LORD, all ye nations:', 2: 'For his merciful kindness is great toward us:',
                                                     3: 'and the truth of the LORD endureth for ever.'})])
    song = {'id': 1, 'title': 'Amazing Grace', 'lyrics': SONGS['Amazing Grace']}
    psalm = {'kind': 'passage', 'bible_id': 1, 'book': 19, 'chapter': 117, 'verse_start': None, 'verse_end': None, 'label': 'Psalms 117'}
    items = [custom('Opening', 'Hello'), custom('Points', 'One\n\nTwo\n\nThree'),
             {'kind': 'song', 'song_id': 1, 'title': 'Amazing Grace'}, psalm]
    import_service(t, 'Places', items, songs=[song], passages=[{'item': 3, 'translation': 'Psalter', 'verses': []}])
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', 'next', text='Hello')
    t.check(stage_next(t) == 'One', f'NEXT is {stage_next(t)!r}, not the first slide')
    t.do('next', 'next', 'next', item=2, text='Two')
    t.do('item/3', 'next', 'next', text=VERSE[1])
    t.do('item/4', item_title='Psalms 117', slides=3, cue_ix=0)
    t.do('next', 'next', live_ix=1)
    t.do('item/1', 'next', text='Hello')
    t.check(stage_next(t) == 'Two', f'NEXT is {stage_next(t)!r}, not the slide shown last')
    t.do('next', item=2, cue_ix=1, live_ix=None, text='Hello')
    t.do('next', text='Two')
    t.do('item/3', cue_ix=0)
    t.do('item/4', cue_ix=1, live_ix=None, text='Two')
    t.do('edit/2', *TO_SLIDE_TEXT, 'type/Zero', 'key/enter', 'key/enter', 'key/secondary-s', 'item/2', slides=4, cue_ix=2)
    t.do('next', 'next', live_ix=3, text='Three')
    t.do('item/3', 'item/2', cue_ix=0)
    # The outputs are hidden: nothing is kept, nor recorded while they are.
    t.do('next', 'next', live_ix=1)
    t.do('output', wait={'outputs_open': 0})
    t.do('item/3', 'item/2', cue_ix=0)
    t.do('next', 'next', live_ix=1)
    t.do('output', wait={'outputs_open': 1})
    t.do('item/3', 'item/2', cue_ix=0)
    t.do('item/4', cue_ix=0)


JOHN_316 = 'For God so loved the world, that he gave his only begotten Son.'


def s_go_back(t: Run) -> None:
    """r goes back to what was on screen before, its slide cued and the screen unchanged: to an item of the service,
    which ] then goes on from, or to a passage as it had grown; as Previous while the loaded item hasn't shown; and
    ⌘K opens on it. Also under the lock, and never to a deleted song."""
    t.start('songs,service,bible')
    t.do('type/r', item=None, item_title='')
    t.do('item/1', 'next', 'next', live_ix=1, text=VERSE[1])
    t.do('bible/John 3:16', 'next', text=JOHN_316, live_item=None)
    t.do('type/r', item=1, cue_ix=1, live_ix=None, live_item=None, text=JOHN_316)
    # What is loaded hasn't shown: r and Previous both go back to the passage on screen.
    live = t.do('type/r', item=None, item_title='John 3', cue_ix=None, text=JOHN_316)['live_ix']
    t.do('type/r', 'previous', item_title='John 3', live_ix=live, text=JOHN_316)
    t.do('song/Doxology', 'type/r', item_title='John 3', live_ix=live)
    t.do('type/r', 'key/]', item=2, cue_ix=0, text=JOHN_316)
    t.do('lock', 'key/[', 'next', item=1, live_ix=None, text=JOHN_316)
    t.do('type/r', item_title='John 3', live_ix=live, locked=True, text=JOHN_316)
    grown = t.do('lock', 'type/+', live_ix=live)['text']
    t.check(grown != JOHN_316, f'+ added nothing to {grown!r}')
    t.do('song/Doxology', 'next', text=DOXOLOGY)
    # The palette, before anything is typed: the same first, then what was there before it.
    t.do('key/secondary-k', 'key/enter', item_title='John 3', cue_ix=live, live_ix=None, text=DOXOLOGY)
    t.do('next', text=grown)
    t.do('key/secondary-k', 'key/down', 'key/enter', item=1, cue_ix=1, text=grown)
    t.do('next', text=VERSE[1])
    t.do('song/Doxology', 'next', 'song/Bilingual Hymn', 'next', 'delete_song/Doxology', 'key/enter', songs=3)
    t.do('type/r', item=1, cue_ix=1)
    t.do('type/r', 'restore_song/Doxology', 'type/r', item_title='Doxology', cue_ix=0)
    t.do('key/secondary-2', 'key/tab', 'key/enter', 'key/down', 'key/enter', item_title='John 3', cue_ix=live, live_ix=None)


def s_go_back_gone(t: Run) -> None:
    """r to an item taken out of the service: its slides, as no item of it, with the words it was corrected to on
    screen; also when its service isn't open. What is shown in practice is nowhere to go back to: r after it is what
    really was on screen, at its slide, and r at its start what was on screen before that."""
    t.start('songs,service')
    t.do('key/secondary-3', 'item/1', 'next', 'next', 'item/3', 'next', live_item=3)
    # Its place follows its words when it is split another way meanwhile.
    t.do('lines/1/1', 'type/r', item=1, cue_ix=2, live_ix=None, live_item=3)
    t.do('lines/1/4', cue_ix=1)
    t.do('item/1', 'key/backspace', service_items=3)
    t.do('type/r', 'type/r', item=None, item_title='Amazing Grace', cue_ix=1, live_ix=None, text='Welcome home')
    t.do('next', 'item/2', 'next', text='Welcome home', live_item=2)
    toggle = 'action/operator::TogglePractice'
    t.do(toggle, 'type/r', practice=True, item=None, item_title='Amazing Grace', cue_ix=1)
    t.do('item/1', 'next', practice=True, live_item=1)
    t.do('type/r', item=2, cue_ix=0, live_ix=None)
    t.do(toggle, practice=False, item=None, live_item=None, text='')
    t.do('type/r', item=2, cue_ix=0, live_ix=None, text='')
    t.do('key/secondary-k', 'key/down', 'key/enter', item=None, item_title='Amazing Grace', cue_ix=1)
    import_service(t, 'Other', [custom('Other', 'Other words')])
    t.do('service/QA Service', 'item/2', 'next', live_item=2, text='Welcome home')
    t.do('edit/2', *TO_SLIDE_TEXT, 'key/secondary-a', 'type/Corrected', 'key/secondary-s', text='Corrected')
    t.do('service/Other', 'item/1', 'next', text='Other words')
    t.do('type/r', 'next', item=None, item_title='Welcome', text='Corrected')
    t.do('service/QA Service', 'item/2', 'key/backspace', service_items=2)
    t.do('item/1', 'next', 'type/r', 'next', item=None, item_title='Welcome', text='Corrected')


def stage_next(t: Run) -> str:
    """The words the wireless stage display shows as next, as the operator's NEXT does."""
    with socket.create_connection(remote_address(t), timeout=10) as screen:
        screen.sendall(b'GET /events HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n')
        stage = next(json.loads(data) for name, data in events(screen) if name == 'stage')
    return '\n'.join(line for line, _ in stage['next_slide']['lines'])


def s_deleted_song(t: Run) -> None:
    """A deleted song leaves the screen alone and the library; its service item never shows the song added next,
    and shows its own again once it is restored."""
    app = t.start('songs,service')
    t.do('item/2', 'next', songs=4, live_ix=0, text='Holy holy holy\nLord God Almighty')
    t.do('key/secondary-1', 'delete_song/Bilingual Hymn', songs=4)
    t.do('key/escape', songs=4, item_title='Bilingual Hymn')
    # The question opens on *Delete*, which Enter presses and Space, before Tab, does not. Tab goes round to *Cancel*.
    t.do('delete_song/Bilingual Hymn', 'key/space', dialog=True, songs=4, item_title='Bilingual Hymn')
    t.do('key/tab', 'key/enter', dialog=False, songs=4, item_title='Bilingual Hymn')
    t.do('delete_song/Bilingual Hymn', 'key/tab', 'key/space', dialog=False, songs=4, item_title='Bilingual Hymn')
    # A Tab that leaves the focus where it is answers nothing; Shift+Tab goes to *Cancel* as Tab does.
    for key in ('key/ctrl-tab', 'key/ctrl-shift-tab', 'key/alt-tab', 'key/cmd-tab'):
        t.do('delete_song/Bilingual Hymn', key, 'key/space', dialog=True, songs=4, item_title='Bilingual Hymn')
        t.do('key/escape', dialog=False, songs=4)
    t.do('delete_song/Bilingual Hymn', 'key/shift-tab', 'key/space', dialog=False, songs=4, item_title='Bilingual Hymn')
    # Another question over it, closed again, changes neither: Space does nothing, and *Cancel* reached with Tab cancels.
    t.do('delete_song/Bilingual Hymn', 'delete_song/Amazing Grace', 'key/escape', 'key/space', dialog=True, songs=4)
    t.do('key/tab', 'delete_song/Amazing Grace', 'key/tab', 'key/enter', dialog=True, songs=4)
    t.do('key/enter', dialog=False, songs=4, item_title='Bilingual Hymn')
    t.do('delete_song/Bilingual Hymn', 'key/enter', songs=3, item_title='', slides=0, live_ix=None, text='Holy holy holy\nLord God Almighty')
    song = app.dir / 'seed' / 'Newcomer.txt'
    song.write_text('Newcomer\n\n[Verse 1]\nA new song\n', encoding='utf-8')
    t.do(f'import/{song}', wait={'songs': 4})
    t.do('item/2', item_title='Bilingual Hymn', slides=0)
    t.do('restore_song/Bilingual Hymn', songs=5, text='Holy holy holy\nLord God Almighty', bad=0)
    t.do('item/2', 'next', item_title='Bilingual Hymn', slides=1, live_ix=0, live_item=2)
    t.do('restore_song/Bilingual Hymn', allow_bad=True, bad=1, songs=5)


def s_restored_song(t: Run) -> None:
    """Undo (or Restore) of a song deleted while on screen: its item is loaded again at the slide on screen and Next
    goes on from there; also when its item was pressed meanwhile, or another item was loaded before the deletion. An
    item loaded while its song was deleted gets its slides."""
    t.start('service')
    delete = ('delete_song/Amazing Grace', 'key/enter')
    on_air = dict(item=1, item_title='Amazing Grace', slides=3, live_ix=1, cue_ix=None, live_item=1, text=VERSE[1])
    t.do('item/1', 'next', 'next', *delete, item=None, item_title='', slides=0, live_ix=None, text=VERSE[1])
    t.do('restore_song/Amazing Grace', **on_air)
    t.do('next', live_ix=2, text=VERSE[2])
    t.do('previous', *delete, 'item/1', item=1, slides=0, text=VERSE[1])
    t.do('restore_song/Amazing Grace', **on_air)
    t.do('item/3', *delete, 'restore_song/Amazing Grace', item=3, live_ix=None, cue_ix=0, text=VERSE[1])
    t.do('previous', **on_air)
    t.do(*delete, 'item/3', 'next', live_ix=0, text='Welcome home')
    t.do('restore_song/Amazing Grace', item=3, live_ix=0, text='Welcome home')
    t.do('previous', item=2, live_ix=None, text='Welcome home')
    t.do('next', item=3, live_ix=0)
    t.do(*delete, 'item/1', slides=0, cue_ix=None, text='Welcome home')
    t.do('restore_song/Amazing Grace', item=1, slides=3, cue_ix=0, live_ix=None, text='Welcome home')
    t.do('next', live_ix=0, text=VERSE[0])
    # Cleared while the song is gone: its words are taken away for good, until it is back.
    t.do(*delete, 'key/escape', cleared=True, text='')
    t.do('key/escape', cleared=True, text='')
    t.do('restore_song/Amazing Grace', item=1, live_ix=0, cleared=True, text='')
    t.do('key/escape', cleared=False, live_ix=0, text=VERSE[0])


def corrected(t: Run, word: str = 'TAUGHT', name: str = 'Amazing Grace') -> str:
    """The line that imports Amazing Grace with that word for "taught" and a fourth verse."""
    path = t.app.dir / 'seed' / word / f'{name}.txt'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(f'{name}\n\n{new_words(word)}\n', encoding='utf-8')
    return f'import/{path}'


def new_words(word: str = 'TAUGHT') -> str:
    return SONGS['Amazing Grace'].replace('taught', word) + '\n\n[Verse 4]\nPraise God'


def s_corrected_song(t: Run) -> None:
    """A song imported again with other words, while it is on screen, asks once: Esc keeps mine, Enter uses the new
    words, Keep both adds a song. The words on screen stay until the next slide, and the older ones come back from the
    deleted songs."""
    t.start('service')
    new = VERSE[1].replace('taught', 'TAUGHT')
    on_air = dict(item=1, songs=2, live_ix=1, live_item=1)
    t.do('item/1', 'next', 'next', **on_air, slides=3, text=VERSE[1])
    t.do(corrected(t), wait={'dialog': True}, **on_air, slides=3, text=VERSE[1])
    t.do('key/escape', dialog=False)
    t.do('previous', 'next', **on_air, slides=3, text=VERSE[1])
    t.do(corrected(t), wait={'dialog': True})
    t.do('key/enter', wait={'slides': 4}, dialog=False, **on_air, text=VERSE[1])
    t.do('song_themes/Light', theme_name='Light', **on_air, text=VERSE[1])
    t.do('previous', 'next', **on_air, text=new)
    t.do(corrected(t, 'shewed'), wait={'dialog': True})
    t.do('key/enter', dialog=False)
    t.eventually(lambda: t.app.send('previous', 'next')['text'] == VERSE[1].replace('taught', 'shewed'), 'the second correction is missing')
    t.do('restore_song/Amazing Grace', **on_air, slides=4, text=VERSE[1].replace('taught', 'shewed'))
    t.do('previous', 'next', **on_air, theme_name='Light', text=new)
    t.do(corrected(t, 'learned'), wait={'dialog': True})
    t.do(*AT_LEFT(2), wait={'songs': 3}, dialog=False, live_ix=1, text=new)
    t.do('previous', 'next', songs=3, text=new)
    # Two questions at once: Enter answers the upper one and the keys stay with the other, not with the slides.
    t.do(corrected(t, 'first'), 'quiet/600', corrected(t, 'second'), 'quiet/600', dialog=True)
    t.do('key/enter', dialog=True, text=new)
    t.do('key/escape', dialog=False, cleared=False, text=new)


def s_corrected_song_draft(t: Run) -> None:
    """New words for a song that is open in the editor: with nothing typed the editor closes; with unsaved edits it
    stays, and saving adds a second song, so neither the new words nor the typed ones are lost."""
    t.start('service')
    t.do('item/1', 'next', 'edit/1', editor='song', text=VERSE[0])
    t.do(corrected(t), wait={'dialog': True}, editor='song')
    t.do('key/enter', wait={'slides': 4}, editor=None, text=VERSE[0])
    t.do('key/right', live_ix=1, text=VERSE[1].replace('taught', 'TAUGHT'))
    t.do('edit/1', 'key/down', 'type/Oh ', editor='song')
    t.do('restore_song/Amazing Grace', slides=3, editor='song', songs=2)
    t.do('key/secondary-s', editor=None, songs=3)
    t.do('item/1', 'first', slides=3, text=VERSE[0])


def s_inbox_song(t: Run) -> None:
    """A song file in the inbox leaves it once it is imported. One whose words differ from the song here stays while its
    question is open and when that is closed with Esc, and leaves with an answer; one that can't be read stays. So does
    a service with such a song, and Esc opens nothing."""
    t.start('inbox')
    service = 'Sunday.wbservice'
    files = ['Amazing Grace.txt', 'Empty.txt', 'Newcomer.txt', service]

    def offered(*names: str) -> None:
        t.eventually(lambda: sorted(t.app.state()['inbox']) == list(names), f'the inbox offers {t.app.state()["inbox"]}, not {names}')

    offered(*files)
    t.do('inbox/Newcomer.txt', wait={'songs': 4})
    offered('Amazing Grace.txt', 'Empty.txt', service)
    t.expected_log = ["Empty.txt"]
    t.do('inbox/Empty.txt', 'quiet/600', songs=4)
    offered('Amazing Grace.txt', 'Empty.txt', service)
    t.do('inbox/Amazing Grace.txt', wait={'dialog': True})
    offered('Amazing Grace.txt', 'Empty.txt', service)
    t.do('key/escape', 'quiet/300', dialog=False, songs=4)
    offered('Amazing Grace.txt', 'Empty.txt', service)
    t.do('inbox/Amazing Grace.txt', wait={'dialog': True})
    t.do(*AT_LEFT(1), dialog=False, songs=4)
    offered('Empty.txt', service)
    t.do('song/Amazing Grace', slides=3)
    t.do(f'inbox/{service}', wait={'dialog': True})
    t.do('key/escape', 'quiet/300', dialog=False, songs=4, service_items=0)
    offered('Empty.txt', service)
    t.do(f'inbox/{service}', wait={'dialog': True})
    t.do('key/enter', wait={'service_items': 1}, dialog=False, songs=4)
    offered('Empty.txt')
    t.do('song/Amazing Grace', slides=4)


def offers(t: Run, *names: str) -> None:
    t.eventually(lambda: sorted(t.app.state()['inbox']) == sorted(names), f'the inbox offers {t.app.state()["inbox"]}, not {names}')


# `quiet/<ms>` sleeps after its state is written: the `quiet/0` after it shows what those ms brought.
def s_inbox_link(t: Run) -> None:
    """The inbox link shows a file that has just come, without the 2 minutes' wait; with the switch off it imports none."""
    t.start('inbox')
    there = ['Amazing Grace.txt', 'Empty.txt', 'Newcomer.txt', 'Sunday.wbservice']
    offers(t, *there)
    drop_in(t.app, 'QAV.xml', zefania('QAV', 'For God so loved the world'))
    drop_in(t.app, 'Late.xml', openlyrics('Late', '[Verse 1]\nA late song'))
    t.do('inbox', 'inbox', 'inbox', dialog=False, tab='songs')
    offers(t, *there, 'QAV.xml', 'Late.xml')
    t.do('quiet/2500', 'quiet/0', songs=3, bibles=0)
    t.do('inbox/QAV.xml', wait={'bibles': 1})
    offers(t, *there, 'Late.xml')


def s_inbox_auto(t: Run) -> None:
    """With the switch on, a song that arrives is in the library by itself while a slide is live: the output shows the
    same slide with no fade, and the tab, the search and the keyboard stay. What was there before, a service and a broken
    file wait."""
    t.start('service,window,auto_inbox')
    offers(t, 'Waiting.txt')
    on_air = dict(live_ix=1, live_item=1, text=VERSE[1], outputs_open=1, dialog=False, editor=None, service_items=4, tab='songs')
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', 'next', 'next', 'key/secondary-1', 'key/secondary-f', 'type/Newc', wait={'songs': 0}, **on_air)
    # The output may be drawn once more, as it was: any notice in the operator window redraws every window.
    before = t.app.send('quiet/1500', 'quiet/0')
    on_air |= {key: before[key] for key in ('output_texts', 'output_themes', 'theme_name', 'media', 'text_size')}
    drop_in(t.app, 'Newcomer.xml', openlyrics('Newcomer', '[Verse 1]\nA new song'))
    t.do('inbox', wait={'songs': 1}, **on_air)
    offers(t, 'Waiting.txt')
    state = t.do('quiet/600', 'quiet/0', songs=1, **on_air)
    # A fade begins the list anew; one draw may end the run of a fade that a covered output never finished.
    gaps, now = before['transition_gaps_ms'], state['transition_gaps_ms']
    t.check(now[:len(gaps)] == gaps and len(now) <= len(gaps) + 1, f'the output faded for an import: {gaps}, then {now}')
    t.do('type/zzzz', wait={'songs': 0}, **on_air)
    t.do('key/secondary-a', 'key/backspace', wait={'songs': 3}, **on_air)
    t.expected_log = ['Broken.xml']
    drop_in(t.app, 'Broken.xml', '<song><properties>')
    write_package(t.app.dir / 'inbox' / 'Sunday.wbservice', 'Sunday', [custom('Notice', 'Please sit')])
    # As many as a program sends in a row, each with its link.
    for n in range(12):
        drop_in(t.app, f'Song {n}.xml', openlyrics(f'Song {n}', f'[Verse 1]\nSong number {n}'))
        t.do('inbox', **on_air)
    t.app.wait({'songs': 15})
    t.expect(**on_air)
    offers(t, 'Waiting.txt', 'Broken.xml', 'Sunday.wbservice')
    # Deleted here, it doesn't come back with its old file, also not after a restart.
    t.do('delete_song/Newcomer', 'key/enter', wait={'songs': 14})
    t.do('inbox', 'quiet/2500', 'quiet/0', songs=14, dialog=False)
    t.app.stop()
    drop_in(t.app, 'Three.xml', openlyrics('Three', '[Verse 1]\nWhile it was closed'))
    t.app.launch()
    t.app.wait({'songs': 15})
    offers(t, 'Waiting.txt', 'Broken.xml', 'Sunday.wbservice')


def s_inbox_auto_own(t: Run) -> None:
    """The operator's own songs are never changed by a file, also not after one with the same words came or was imported
    with a click; nor does a second file with a song's title replace the first one's. A text file that pauses while it is
    written comes in whole, once."""
    t.start('songs,auto_inbox')
    offers(t, 'Waiting.txt')

    def words(title: str) -> str:
        return query(t.app.library, f"SELECT group_concat(lyrics, '|') FROM songs WHERE title = '{title}'")

    def send(title: str, lyrics: str, name: str = '') -> None:
        drop_in(t.app, f'{name or title}.xml', openlyrics(title, lyrics))
        t.do('inbox', 'quiet/2000', 'quiet/0', dialog=False)

    typed = {title: words(title) for title in ('Amazing Grace', 'Doxology')}
    send('Amazing Grace', SONGS['Amazing Grace'])
    offers(t, 'Waiting.txt')
    send('Amazing Grace', SONGS['Amazing Grace'].replace('taught', 'showed'))
    offers(t, 'Waiting.txt', 'Amazing Grace.xml')
    t.app.settings(inbox_auto='off')
    send('Doxology', SONGS['Doxology'])
    offers(t, 'Waiting.txt', 'Amazing Grace.xml', 'Doxology.xml')
    t.do('inbox/Doxology.xml', wait={'inbox': ['Amazing Grace.xml', 'Waiting.txt']}, songs=3)
    t.app.settings(inbox_auto='on')
    send('Doxology', SONGS['Doxology'].replace('blessings', 'mercies'))
    offers(t, 'Waiting.txt', 'Amazing Grace.xml', 'Doxology.xml')
    t.check({title: words(title) for title in typed} == typed, "the operator's own words are gone")

    slow = t.app.dir / 'inbox' / 'Slow.txt'
    slow.write_text('Slow\n\nThe first line\n', encoding='utf-8')
    ana, ben = (f'[Verse 1]\nLantern in the window burning low\nLight the road for every {who} soul' for who in ('weary', 'tired'))
    send('Lantern', ana, 'Lantern (Ana)')
    t.eventually(lambda: words('Lantern'), 'the first song never came')
    slow.write_text('Slow\n\nThe first line\nThe second line\n', encoding='utf-8')
    send('Lantern', ben, 'Lantern (Ben)')
    offers(t, 'Waiting.txt', 'Amazing Grace.xml', 'Doxology.xml', 'Lantern (Ben).xml')
    t.check('weary' in words('Lantern') and 'tired' not in words('Lantern'), f'another file changed the song: {words("Lantern")}')
    t.eventually(lambda: words('Slow'), 'the text file never came', timeout=20)
    t.check('second line' in words('Slow') and '|' not in words('Slow'), f'the text file came as {words("Slow")!r}')


def s_inbox_auto_away(t: Run) -> None:
    """The inbox folder is missing at the start, as on a drive that isn't plugged in, then empty, then half synced: the file
    that brought a song hasn't left it, so another file with its title waits. A file seen leaving gives its song
    up, to one with its title or a new one."""
    t.start('auto_inbox')
    offers(t, 'Waiting.txt')
    inbox, away = t.app.dir / 'inbox', t.app.dir / 'away'
    words = lambda: query(t.app.library, "SELECT group_concat(lyrics, '|') FROM songs")  # noqa: E731
    ana, ben, cid = (f'[Verse 1]\nLantern in the window burning low\nLight the road for every {who} soul' for who in ('weary', 'tired', 'lonely'))
    drop_in(t.app, 'Lantern (Ana).xml', openlyrics('Lantern', ana))
    t.do('inbox', wait={'songs': 1})
    t.app.stop()
    inbox.rename(away)
    t.expected_log = ["can't open the inbox folder"]
    t.app.launch()
    t.do('inbox', 'quiet/2000', 'quiet/0', inbox=[], songs=1)
    inbox.mkdir()
    t.do('inbox', 'quiet/500', 'quiet/0', inbox=[])
    drop_in(t.app, 'Lantern (Ben).xml', openlyrics('Lantern', ben))
    t.do('inbox')
    offers(t, 'Lantern (Ben).xml')
    for file in away.iterdir():
        os.replace(file, inbox / file.name)
    drop_in(t.app, 'Lantern (Cid).xml', openlyrics('Lantern', cid))
    t.do('inbox')
    offers(t, 'Waiting.txt', 'Lantern (Ben).xml', 'Lantern (Cid).xml')
    t.check(words() == ana, f'another file changed the song: {words()}')
    (inbox / 'Lantern (Ana).xml').unlink()
    t.do('inbox', 'quiet/500', 'quiet/0')
    drop_in(t.app, 'Lantern (Dan).xml', openlyrics('Lantern', cid))
    t.do('inbox')
    t.eventually(lambda: words() == cid, 'the song never followed the file that took over')
    # As Worship Badi Tools corrects a title: a file of the new name, then the old one goes.
    drop_in(t.app, 'Lamp.xml', openlyrics('Lamp', cid))
    (inbox / 'Lantern (Dan).xml').unlink()
    t.do('inbox')
    title = lambda: query(t.app.library, "SELECT group_concat(title, '|') FROM songs")  # noqa: E731
    t.eventually(lambda: title() == 'Lamp', 'the song never got its new title')


def s_inbox_auto_stops(t: Run) -> None:
    """Turned off, or given another folder, while many files come in: the rest wait."""
    t.start('auto_inbox')
    offers(t, 'Waiting.txt')
    (t.app.dir / 'other').mkdir()
    count = lambda: query(t.app.library, 'SELECT count(*) FROM songs')  # noqa: E731
    for key, value in (('inbox_auto', 'off'), ('inbox_dir', str(t.app.dir / 'other'))):
        before = count()
        for n in range(400):
            drop_in(t.app, f'{key} {n}.xml', openlyrics(f'{key} {n}', f'[Verse 1]\nSong {n} of {key}'))
        t.do('inbox')
        t.eventually(lambda: count() > before + 3, 'the songs never came')
        t.app.settings(**{key: value})
        then = count()
        t.do('quiet/1500', 'quiet/0')
        t.check(count() <= then + 1 < before + 400, f'{count() - then} songs came after {key} changed, {then - before} before')
        t.app.settings(inbox_auto='new')
        t.do('inbox', 'quiet/500', 'quiet/0')


def s_inbox_auto_words(t: Run) -> None:
    """A song sent again with corrected words changes by itself, live and in its service, once its words are the
    Inbox's. The words on screen stay until the next slide. Not while it is open in the editor, and not once the operator
    has changed it."""
    t.start('service,auto_inbox')
    offers(t, 'Waiting.txt')
    on_air = dict(item=1, songs=2, live_ix=1, live_item=1, dialog=False)

    def send(old: str, new: str) -> None:
        drop_in(t.app, 'Amazing Grace.xml', openlyrics('Amazing Grace', SONGS['Amazing Grace'].replace(old, new)))

    def words() -> str:
        return query(t.app.library, "SELECT lyrics FROM songs WHERE title = 'Amazing Grace'")

    # The operator takes the file's words once: from then on they are the Inbox's.
    send('dangers', 'perils')
    t.do('inbox')
    offers(t, 'Waiting.txt', 'Amazing Grace.xml')
    t.do('inbox/Amazing Grace.xml', wait={'dialog': True})
    t.do('key/enter', dialog=False)
    t.eventually(lambda: 'perils' in words(), 'the answer changed nothing')
    offers(t, 'Waiting.txt')
    t.do('item/1', 'next', 'next', **on_air, text=VERSE[1])
    send('taught', 'TAUGHT')
    t.do('inbox')
    t.eventually(lambda: 'TAUGHT' in words(), 'the corrected words never came')
    t.do('quiet/600', 'quiet/0', **on_air, text=VERSE[1])
    t.do('previous', 'next', **on_air, text=VERSE[1].replace('taught', 'TAUGHT'))
    t.do('edit/1', editor='song')
    send('taught', 'showed')
    t.do('inbox')
    offers(t, 'Waiting.txt', 'Amazing Grace.xml')
    t.do('quiet/600', 'quiet/0', editor='song', **on_air)
    t.check('TAUGHT' in words(), 'the song changed under the open editor')
    t.do('key/secondary-s', editor=None)
    t.do('inbox')
    t.eventually(lambda: 'showed' in words(), 'the words never came after the editor closed')
    offers(t, 'Waiting.txt')
    t.do('edit/1', 'key/down', 'type/Oh ', 'key/secondary-s', editor=None, songs=2)
    t.check('Oh ' in words(), 'the edit was not saved')
    send('taught', 'learned')
    t.do('inbox')
    offers(t, 'Waiting.txt', 'Amazing Grace.xml')
    t.do('quiet/600', 'quiet/0', dialog=False, songs=2)
    t.check('Oh ' in words(), "the operator's words are gone")
    t.do('inbox/Amazing Grace.xml', wait={'dialog': True})
    t.do('key/enter', dialog=False)
    offers(t, 'Waiting.txt')
    t.check('learned' in words(), 'the answer changed nothing')


def s_inbox_auto_bible(t: Run) -> None:
    """A Bible that arrives is in the library by itself and the translation in use stays, unless there was none. One that
    would replace a Bible waits; one that is here already as it is doesn't."""
    t.start('auto_inbox')
    offers(t, 'Waiting.txt')
    drop_in(t.app, 'QAV.xml', zefania('QAV', 'For God so loved the world'))
    t.do('inbox', wait={'bibles': 1, 'bible': 'QAV'}, dialog=False, tab='songs')
    t.do('bible/jn 3:16', 'next', text='For God so loved the world', live_ix=0)
    drop_in(t.app, 'Another.xml', zefania('Another', 'God loved the world'))
    t.do('inbox', wait={'bibles': 2}, bible='QAV', live_ix=0, text='For God so loved the world')
    drop_in(t.app, 'QAV again.xml', zefania('QAV', 'For God so loved the world'))
    drop_in(t.app, 'QAV new.xml', zefania('QAV', 'For God loved the world so much'))
    t.do('inbox')
    offers(t, 'Waiting.txt', 'QAV new.xml')
    t.do('quiet/600', 'quiet/0', 'bible/jn 3:16', 'next', bibles=2, bible='QAV', dialog=False, text='For God so loved the world')
    t.do('inbox/QAV new.xml')
    offers(t, 'Waiting.txt')
    t.do('bible/jn 3:16', 'next', bibles=2, text='For God loved the world so much')


def s_inbox_auto_bible_by_hand(t: Run) -> None:
    """A Bible from the Inbox never replaces one of the same name imported by hand, comes while another is being imported,
    and keeps its rights line and its joined verses. The file that was imported by hand brings nothing new."""
    app = t.start('auto_inbox')
    offers(t, 'Waiting.txt')

    def there(name: str) -> tuple:
        verse = f"FROM verses JOIN bibles ON bibles.id = bible_id WHERE name = '{name}' AND (book, chapter, verse) = (43, 3, 16)"
        return tuple(query(app.library, f'SELECT {column} {verse}') for column in ('text', 'last', 'copyright'))

    def send(name: str) -> None:
        text = zefania(name, 'From the Inbox').replace('vnumber="16"', 'vnumber="16" e="17"')
        text = text.replace('<BIBLEBOOK', '<INFORMATION><rights>© 2021 Nobody</rights></INFORMATION><BIBLEBOOK', 1)
        drop_in(app, f'{name}.xml', text)

    file = full_bible(app)
    send('Another')
    t.do(f'import/{file}', 'inbox', wait={'bibles': 2}, dialog=False)
    by_hand, inbox = ('The sixteenth verse', 16, '© 2020 Somebody'), ('From the Inbox', 17, '© 2021 Nobody')
    t.check((there('Full Bible'), there('Another')) == (by_hand, inbox), f'they came as {there("Full Bible")} and {there("Another")}')
    send('Full Bible')
    shutil.copy2(file, app.dir / 'inbox' / 'copy.xml.gz')
    t.do('inbox')
    offers(t, 'Waiting.txt', 'Full Bible.xml')
    t.do('quiet/600', 'quiet/0', bibles=2)
    t.check(there('Full Bible') == by_hand, f'the Inbox replaced it with {there("Full Bible")}')


def s_corrected_package(t: Run) -> None:
    """A service package whose song is here with other words asks before it opens: Esc opens it with the church's words,
    Enter with the new ones."""
    t.start('songs')
    song = {'id': 7, 'title': 'Amazing Grace', 'lyrics': new_words()}
    items = [{'kind': 'song', 'song_id': 7, 'title': 'Amazing Grace'}]
    t.do('song/Amazing Grace', 'next', 'next', songs=3, text=VERSE[1])
    import_service(t, 'Mine', items, songs=[song], answer=('key/escape',))
    t.do('item/1', 'first', 'next', songs=3, slides=3, text=VERSE[1])
    import_service(t, 'New', [*items, custom('Notice', 'Please sit')], songs=[song], answer=('key/enter',))
    t.expect(songs=3, text=VERSE[1])
    t.do('item/1', 'first', 'next', slides=4, text=VERSE[1].replace('taught', 'TAUGHT'))
    import_service(t, 'Again', items, songs=[song])


def s_choices_wait(t: Run) -> None:
    """New lines per slide for the song on screen wait for the next slide: a theme chosen before it changes the look
    and not the words, also with another item loaded. A corrected word doesn't wait."""
    t.start('service')
    first, second = VERSE[1].split('\n')
    t.do('item/1', 'next', 'next', live_ix=1, text=VERSE[1])
    t.do('lines/1/1', slides=6, live_ix=2, text=VERSE[1])
    t.do('song_themes/Light', theme_name='Light', live_ix=2, text=VERSE[1])
    t.do('delete_song/Bilingual Hymn', 'key/enter', 'restore_song/Bilingual Hymn', live_ix=2, text=VERSE[1])
    t.do('next', live_ix=3, text=second)
    t.do('previous', 'lines/1/0', 'item/2', item=2, live_ix=None, text=first)
    t.do('song_themes/', theme_name='Default', item=2, text=first)
    t.do('lock', 'lock', text=first)
    t.do('previous', item=1, slides=3, live_ix=1, text=first)
    t.do('lines/1/1', 'edit/1', 'key/down', 'type/Oh ', 'key/secondary-s', live_ix=2, text=first)
    t.do('previous', 'previous', live_ix=0, text='Oh ' + VERSE[0].split('\n')[0])
    t.do('lines/1/0', 'edit/1', 'key/down', 'type/Ah ', 'key/secondary-s', live_ix=0, text='Ah Oh ' + VERSE[0])


def s_song_themes(t: Run) -> None:
    """One theme for many songs: the live song changes look at once and not its words or place, and songs that aren't
    meant keep theirs. Settings gives it to all songs, or those with a tag, and *Undo* gives each its own back."""
    app = t.start('songs,window')
    t.do('song/Amazing Grace', 'next', 'next', songs=3, live_ix=1, theme_name='Default')
    t.do('song_themes/Light', theme_name='Light', live_ix=1, text=VERSE[1])
    t.do('key/secondary-f', 'type/al', wait={'songs': 2})
    listed = t.do('song_themes/', theme_name='Default', live_ix=1, text=VERSE[1])
    t.check(listed['songs'] == 2, 'the search changed')
    t.do('song/Lantern Road', 'next', theme_name='Light')
    t.do('song/Doxology', 'next', theme_name='Default')
    t.step = 'from Settings'
    themes = lambda: query(app.library, 'SELECT group_concat(ifnull(theme_id, 0)) FROM (SELECT * FROM songs ORDER BY id)')
    before = themes()
    t.do('song/Amazing Grace', 'next', 'output', wait={'outputs_open': 1}, theme_name='Default')
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/123', FIRST_THEME, wait={'settings_theme_live': True})
    t.do(ALL_THEMES, 'click/left/600/140', settings_tab=0, settings_theme_live=False)
    t.do('click/left/210/419', settings_dialog=True)
    time.sleep(0.5)  # it is still sliding in
    # Songs without a theme, All songs: the second of the two.
    t.do('click/left/475/133', 'key/enter', settings_dialog=False, wait={'theme_name': 'Lower third'})
    t.do('resize/960/680', settings_theme_live=True)
    t.check(themes() == '2,2,2', f'the songs have the themes {themes()}')
    time.sleep(0.5)
    t.do('click/left/593/598', wait={'theme_name': 'Default'})
    t.do('resize/960/680', settings_theme_live=False)
    t.check(themes() == before, f'after Undo the songs have the themes {themes()}, not {before}')
    t.step = 'delete one on the screen'
    t.do(ALL_THEMES, FIRST_THEME, f'click/left/{at_right(932)}/28', settings_dialog=True)
    t.do(*DO_IT, wait={'theme_name': 'Lower third'}, settings_tab=None)
    time.sleep(0.5)
    t.do('click/left/593/577', wait={'theme_name': 'Default'})


def s_media_image(t: Run) -> None:
    """A picture of the media bin, as a service item, goes to the output as media, not text."""
    app = t.start('service')
    t.do('item/4', item_title='QA Picture', slides=1, media=None)
    state = t.do('next', live_ix=0, text='', live_item_title='QA Picture')
    picture = app.dir / 'media' / 'QA Picture.png'
    t.check(bool(state['media']) and Path(state['media']) == picture, f'media: expected {picture}, is {state["media"]}')
    t.check(picture.is_file(), f'the picture was not copied to {picture}')
    t.do('item/1', 'next', media=None, text=VERSE[0])


def silence(seconds: int) -> bytes:
    """A WAV file that plays and is not heard."""
    out = io.BytesIO()
    with wave.open(out, 'wb') as w:
        (w.setnchannels(1), w.setsampwidth(2), w.setframerate(8000), w.writeframes(bytes(seconds * 8000 * 2)))
    return out.getvalue()


def s_media_volume(t: Run) -> None:
    """A video's and an audio file's volume is the file's own: each plays at the one saved with it, and the slider under
    LIVE goes with the video. The speaker mutes one showing, also while locked, and leaves the saved volume alone."""
    app = t.start('songs,window')
    clip = app.dir / 'seed' / 'clip.mp4'
    make_clip(clip, 30)
    media = [{'id': 1, 'name': 'Clip', 'kind': 'video', 'file': 'clip.mp4', 'clip': {'volume': 0.4}},
             {'id': 2, 'name': 'Quiet', 'kind': 'audio', 'file': 'quiet.wav', 'clip': {'volume': 0.25}}]
    items = [{'kind': 'media', 'ids': [n], 'name': name} for n, name in ((1, 'Clip'), (2, 'Quiet'))]
    import_service(t, 'Sounds', items, files={'clip.mp4': clip.read_bytes(), 'quiet.wav': silence(30)}, media=media)
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', video_volume=None)
    t.do('next', wait={'video_volume': 0.4}, live_item=1, audio=None)
    t.do('item/2', 'next', wait={'audio': 'Quiet', 'audio_playing': True, 'video_volume': None}, audio_volume=0.25)
    t.do('item/1', 'next', wait={'video_volume': 0.4}, audio='Quiet', audio_playing=True)

    t.do('resize/1280/801', 'quiet/300')
    t.eventually(lambda: app.state()['video_slider'], 'the video has no position bar')
    left, y, width = app.state()['video_slider']
    speaker = f'click/left/{left + 44}/{y + 29}'
    t.do(speaker, 'quiet/300', video_muted=True, video_volume=0.4, video_playing=True)
    t.do('black', 'black', video_muted=True)
    t.do('lock', speaker, 'quiet/300', locked=True, video_muted=False, video_volume=0.4)
    t.do('lock', speaker, 'quiet/300', locked=False, video_muted=True)
    # Shown again, it is heard.
    t.do('item/2', 'next', 'item/1', 'next', 'quiet/300', wait={'video_volume': 0.4}, video_muted=False)
    # The volume's own slider unmutes.
    t.do(speaker, 'quiet/300', video_muted=True)
    t.do(f'click/left/{left + width // 2}/{y + 29}', 'quiet/300', video_muted=False)
    t.check(0. < app.state()['video_volume'] < 1., f'the volume is {app.state()["video_volume"]}')


def s_video_times(t: Run) -> None:
    """A video's start and end: refused when they can't be, shown in its row and kept; they count from its next showing,
    a cued one included, and leave the one on screen alone."""
    app = t.start('songs,window')
    clip = app.dir / 'seed' / 'clip.mp4'
    # So long that the whole of it has not run down to the part's ten seconds before a wait gives up.
    make_clip(clip, 30)
    import_service(t, 'Trim', [{'kind': 'media', 'ids': [1], 'name': 'Clip'}], files={'clip.mp4': clip.read_bytes()},
                   media=[{'id': 1, 'name': 'Clip', 'kind': 'video', 'file': 'clip.mp4'}])
    t.do('output', wait={'outputs_open': 1}, media_details=['Video · 0:30'], media_times='')
    # Cued whole, so NEXT's player is open before the times are there.
    t.do('item/1', 'quiet/500', cue_ix=0)
    t.do('video_times/Clip', 'type/later', 'key/enter', dialog=True)
    t.do('key/secondary-a', 'type/0:05', 'key/tab', 'type/0:03', 'key/enter', dialog=True)
    t.do('key/secondary-a', 'type/0:31', 'key/enter', dialog=True, media_details=['Video · 0:30'])
    trimmed = ['Video · 0:05–0:15 of 0:30']
    t.do('key/secondary-a', 'type/0:15', 'key/enter', dialog=False, media_details=trimmed)
    t.do('video_times/Clip', 'key/enter', dialog=False, media_details=trimmed)
    t.do('video_times/Clip', 'key/escape', 'key/right', dialog=False, live_ix=0, wait={'media_times': 'Video 0:10 left'})
    clear = ('key/secondary-a', 'key/backspace')
    t.do('video_times/Clip', *clear, 'key/tab', *clear, 'key/enter', dialog=False, media_details=['Video · 0:30'])
    t.app.wait({'media_times': 'Video 0:08 left'})
    t.do('item/1', 'next', wait={'media_times': 'Video 0:30 left'})


def s_video_position(t: Run) -> None:
    """The controls of the live video under LIVE, with two outputs: a click on the bar moves it, also paused, under Black
    and after its end, from where it plays on; Pause stops it and a slide show's countdown; the lock holds all of it. The
    keys go back to the slides after each click, and a bar reached with Tab takes the arrows."""
    app = t.start('songs,pair')
    clip = app.dir / 'seed' / 'clip.mp4'
    make_clip(clip, 60, sound=60)
    names = {1: ('Long', {}), 2: ('Part', {'clip': {'start_ms': 20000, 'end_ms': 30000}})}
    media = [{'id': n, 'name': name, 'kind': 'video', 'file': 'clip.mp4', **more} for n, (name, more) in names.items()]
    items = [{'kind': 'media', 'ids': [1], 'name': 'Long'}, {'kind': 'media', 'ids': [2], 'name': 'Part'},
             {'kind': 'media', 'ids': [2], 'name': 'Loop', 'repeat': True},
             {'kind': 'media', 'ids': [1, 2], 'name': 'Show', 'advance': 4}]
    import_service(t, 'Position', items, files={'clip.mp4': clip.read_bytes()}, media=media)
    t.do('output', wait={'outputs_open': 2}, video_slider=None)
    heights = iter(range(801, 900))

    def show(item: int) -> None:
        t.do(f'item/{item}', 'next', live_item=item, wait={'video_playing': True})
        # A covered window is drawn when its size changes.
        t.do(f'resize/1280/{next(heights)}', 'quiet/100')
        t.eventually(lambda: app.state()['video_slider'], 'the video has no position bar')

    def click(share: float) -> dict:
        left, y, width = app.state()['video_slider']
        return t.do(f'click/left/{left + min(round(share * width), width - 1)}/{y}', 'quiet/300')

    def pause(**fields) -> dict:
        left, y, _ = app.state()['video_slider']
        return t.do(f'click/left/{left + 9}/{y + 29}', 'quiet/300', **fields)

    def near(state: dict, at: float, what: str, late: float = 1.5) -> None:
        t.check(at - 0.7 <= state['video_at'] <= at + late, f'{what}: at {state["video_at"]} s, not {at}')

    show(1)
    near(click(0.5), 30, 'a click in the middle')
    t.expect(video_playing=True)
    pause(video_playing=False)
    still = app.state()
    time.sleep(1.2)
    t.expect(video_at=still['video_at'], media_times=still['media_times'])
    near(click(0.25), 15, 'paused, a click at a quarter', 0.7)
    t.expect(video_playing=False, media_times='Video 0:45 left')
    t.do('lock', locked=True)
    near(click(0.75), 15, 'locked, a click on the bar', 0.7)
    pause(video_playing=False)
    t.do('lock', locked=False)
    pause(video_playing=True)
    t.do('lock', locked=True)
    pause(video_playing=True)
    near(click(0.75), 16, 'locked and playing, a click on the bar', 4)
    t.do('lock', 'black', black=True, locked=False)
    near(click(0.5), 30, 'under Black')
    pause(black=True, video_playing=False)
    t.do('black', black=False, video_playing=False)
    # Space is Next after a click on either control.
    t.do('key/space', item=2, live_item=1, video_playing=False)
    t.do('item/1', 'next', live_item=1, wait={'video_playing': True})
    near(app.state(), 0, 'shown again')
    click(0.5)
    t.do('key/space', item=2, live_item=1)

    show(2)
    near(click(0.5), 5, 'the middle of a part')
    for _ in range(2):
        click(1.)
        app.wait({'video_playing': False, 'media_times': 'Video 0:00 left'}, 8)
        near(click(0.5), 5, 'a click after the end')
        t.expect(video_playing=True)
    click(1.)
    app.wait({'video_playing': False}, 8)
    pause(video_playing=True)
    near(app.state(), 0, 'played again after its end')

    show(3)
    click(0.95)
    t.eventually(lambda: app.state()['video_at'] < 5, 'a loop sent near its end never started over')
    t.expect(video_playing=True)

    show(4)
    pause(video_playing=False, live_ix=0)
    times = app.state()['media_times']
    t.check('Next slide in' in times, f'no countdown: {times}')
    time.sleep(5.)
    t.expect(live_ix=0, media_times=times)
    near(click(0.5), 30, 'paused in a slide show', 0.7)
    # Drawn nowhere for a while (the operator window is covered), its player is closed: the show waits all the same.
    t.do('output', wait={'outputs_open': 0})
    time.sleep(10.)
    t.expect(live_ix=0)
    t.do('output', wait={'outputs_open': 2})
    time.sleep(6.)
    t.expect(live_ix=0, video_playing=False)
    pause(video_playing=True)
    app.wait({'live_ix': 1}, 6)

    show(1)
    toggle = 'key/secondary-shift-p'
    t.do(toggle, video_playing=False)
    t.do(toggle, wait={'video_playing': True})
    t.do('lock', toggle, 'quiet/300', locked=True, video_playing=True)
    t.do('lock', 'key/secondary-k', 'type/pause the video', 'key/enter', locked=False, wait={'video_playing': False})
    t.do('key/secondary-1', 'type/p', toggle, item=1, live_item=1, wait={'video_playing': True})
    t.do('key/escape', 'key/secondary-3')
    t.reach('slides')
    t.do('key/tab', 'key/tab', 'key/space', 'quiet/300', item=1, video_playing=False)
    at = app.state()['video_at']
    near(t.do('key/shift-tab', 'key/right', 'key/right', 'quiet/300', item=1, live_item=1), at + 1.2, 'two steps with Right', 0.3)
    near(t.do('key/home', 'quiet/300', item=1), 0, 'Home on the bar', 0.3)
    # A right click moves nothing, and the arrows are the slides'.
    near(click(0.5), 30, 'a click in the middle of the paused video', 0.7)
    left, y, width = app.state()['video_slider']
    t.do(f'click/right/{left + width // 4}/{y}', 'key/right', 'quiet/300', item=2, live_item=1)
    near(app.state(), 30, 'a right click and Right', 0.7)
    t.do('item/1', 'next', live_item=1, wait={'video_playing': True})
    t.do('resize/980/600', 'quiet/300', 'draw', item=1)
    t.expect(right_panel_over=0)
    t.do('key/escape', cleared=True, video_at=None)
    t.do(toggle, 'lock', toggle, 'lock', cleared=True, video_at=None, locked=False)


def s_song_track(t: Run) -> None:
    """A song's backing track starts with its first slide, not when it is loaded, and plays on through its other slides,
    Black, Clear and the next song; another song's track takes its place."""
    t.start('songs,window')
    media = [{'id': n, 'name': name, 'kind': 'audio', 'file': f'{name}.wav'} for n, name in ((1, 'One'), (2, 'Two'))]
    songs = [{'id': n, 'title': f'Song {n}', 'lyrics': '[Verse 1]\nfirst\n[Verse 2]\nsecond', 'track_id': track}
             for n, track in ((1, 1), (2, None), (3, 2))]
    items = [{'kind': 'song', 'song_id': n, 'title': f'Song {n}'} for n in (1, 2, 3)]
    import_service(t, 'Tracks', items, files={f'{m["name"]}.wav': silence(60) for m in media}, media=media, songs=songs)
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', item=1, live_ix=None, audio=None)
    t.do('next', live_ix=0, wait={'audio': 'One', 'audio_playing': True})
    t.app.wait({'audio_at': 2})
    t.do('next', live_ix=1)
    t.do('black', black=True)
    t.do('black', 'key/escape', black=False, cleared=True)
    state = t.do('item/1', 'next', live_ix=0, cleared=False, audio='One', audio_playing=True)
    time.sleep(.5)
    state = t.app.state()
    t.check(state['audio'] == 'One' and state['audio_at'] >= 2, f'the track started over: {state["audio"]} at {state["audio_at"]} s')
    t.do('item/2', 'next', live_item=2, audio='One', audio_playing=True)
    t.do('item/3', live_item=2, audio='One')
    t.do('next', live_item=3, wait={'audio': 'Two', 'audio_playing': True})


def s_package_track(t: Run) -> None:
    """A package's track for a song that is loaded and being edited is the song's once the edit is saved."""
    t.start('songs')
    t.do('song/Amazing Grace', 'action/operator::EditSlide', 'type/Oh ', editor='song')
    song = {'id': 1, 'title': 'Amazing Grace', 'lyrics': SONGS['Amazing Grace'], 'track_id': 1}
    import_service(t, 'Track', [{'kind': 'song', 'song_id': 1, 'title': 'Amazing Grace'}], songs=[song],
                   files={'one.wav': silence(60)}, media=[{'id': 1, 'name': 'One', 'kind': 'audio', 'file': 'one.wav'}])
    t.do('key/secondary-s', editor=None, item_title='Amazing Grace', audio=None)
    t.do('next', live_ix=0, text=f'Oh {VERSE[0]}', wait={'audio': 'One'})


def s_slide_loop(t: Run) -> None:
    """A custom slide that advances by itself loops its slides once shown, also behind another loaded item. Going back
    lands on the slide that is up, corrected words go round, and whatever is shown instead stops it."""
    def stays(state: dict, since: float, slides: list, ix: int) -> None:
        """Slide `ix`, up at `since`, still is; or, once the loop's second may be over, another with its own mark."""
        at = (state['live_ix'], state['text'])
        due = time.monotonic() - since > .5
        t.check(at == (ix, slides[ix]) or due and at in enumerate(slides), f'slide {at} is up, not {(ix, slides[ix])}')

    t.start('songs,window')
    song = {'id': 1, 'title': 'Amazing Grace', 'lyrics': SONGS['Amazing Grace']}
    items = [{**custom('Notices', 'One\n\nTwo'), 'advance': 1}, {'kind': 'song', 'song_id': 1, 'title': 'Amazing Grace'},
             custom('By hand', 'Here\n\nThere')]
    import_service(t, 'Loop', items, songs=[song])
    t.do('output', 'item/1', wait={'outputs_open': 1})
    time.sleep(1.2)
    t.expect(live_ix=None, text='')
    t.do('next', live_ix=0, text='One')
    t.app.wait({'live_ix': 1, 'text': 'Two'})
    t.app.wait({'live_ix': 0, 'text': 'One'})
    t.do('item/2', item=2, live_ix=None, live_item=1)
    t.app.wait({'text': 'Two', 'live_ix': None})
    t.app.wait({'text': 'One'})
    state = t.do('previous', item=1, live_item=1)
    t.check(['One', 'Two'][state['live_ix']] == state['text'], f'slide {state["live_ix"]} is marked live, {state["text"]!r} is up')
    t.do('edit/1', *TO_SLIDE_TEXT, 'type/Now ', 'key/secondary-s', editor=None, item=1)
    for text in ('Now One', 'Two', 'Now One', 'Two'):
        t.app.wait({'text': text})
    t.do('item/2', 'edit/1', *TO_SLIDE_TEXT, 'type/And ', 'key/secondary-s', editor=None, item=2, live_ix=None)
    for text in ('And Now One', 'Two', 'And Now One'):
        t.app.wait({'text': text})
    t.do('next', live_item=2, text=VERSE[0])
    time.sleep(1.5)
    t.expect(live_item=2, live_ix=0, text=VERSE[0])
    t.do('item/1', 'next', live_item=1)
    live_ix = t.do('clear', cleared=True)['live_ix']
    time.sleep(1.5)
    t.expect(live_ix=live_ix, text='')
    t.do('clear', cleared=False, live_ix=live_ix)
    t.app.wait({'live_ix': 1 - live_ix})
    t.do('item/3', 'next', live_item=3, text='Here')
    time.sleep(1.5)
    t.expect(text='Here')
    t.do('item/1', 'next', live_item=1)
    t.app.wait({'text': 'And Now One'})
    t.do('lock', 'edit/1', *TO_SLIDE_TEXT, 'key/secondary-a', 'type/Two', 'key/enter', 'key/enter', 'type/And Now One', 'key/secondary-s')
    for live_ix, text in ((0, 'Two'), (1, 'And Now One')):
        t.app.wait({'live_ix': live_ix, 'text': text})
    since = time.monotonic()
    stays(t.do('lock', locked=False), since, ['Two', 'And Now One'], 1)
    state = t.do('edit/1', *TO_SLIDE_TEXT, 'key/secondary-a', 'type/And Now One', 'key/enter', 'key/enter', 'type/Two', 'key/secondary-s')
    stays(state, since, ['And Now One', 'Two'], 0)
    # A slide put before the others while the output is locked: the old ones go round, marked where they are now, and
    # unlocking brings the new one in without a jump.
    t.do('item/1', 'next', live_item=1)
    t.app.wait({'text': 'And Now One'})
    t.do('lock', 'edit/1', *TO_SLIDE_TEXT, 'type/Zero', 'key/enter', 'key/enter', 'key/secondary-s', slides=3)
    for live_ix, text in ((1, 'And Now One'), (2, 'Two'), (1, 'And Now One')):
        t.app.wait({'live_ix': live_ix, 'text': text})
    since = time.monotonic()
    stays(t.do('lock', locked=False), since, ['Zero', 'And Now One', 'Two'], 1)
    for live_ix, text in ((2, 'Two'), (0, 'Zero'), (1, 'And Now One')):
        t.app.wait({'live_ix': live_ix, 'text': text})


def s_practice_sound_and_loop(t: Run) -> None:
    """A slide loop and a song's track started in practice end with it: nothing comes up on the output afterwards."""
    t.start('songs,window')
    media = [{'id': 1, 'name': 'One', 'kind': 'audio', 'file': 'one.wav'}]
    songs = [{'id': 1, 'title': 'Song 1', 'lyrics': 'first', 'track_id': 1}]
    items = [{'kind': 'song', 'song_id': 1, 'title': 'Song 1'}, {**custom('Notices', 'One\n\nTwo'), 'advance': 1}]
    import_service(t, 'Try', items, files={'one.wav': silence(60)}, media=media, songs=songs)
    t.do('action/operator::TogglePractice', practice=True)
    t.do('item/1', 'next', wait={'audio': 'One', 'audio_playing': True})
    t.do('item/2', 'next', live_ix=0)
    t.app.wait({'live_ix': 1, 'text': 'Two'})
    t.do('output', wait={'outputs_open': 1}, practice=False, audio=None, text='', output_texts=[''])
    time.sleep(1.5)
    t.expect(text='', output_texts=[''], live_ix=None, live_item=None, audio=None)


def s_output_window(t: Run) -> None:
    """An output opens, draws the live slide and closes."""
    app = t.start('window,songs')
    t.expect(outputs=1, outputs_open=0)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.step = 'the output draws'
    app._poll(lambda s: s['output_renders'] > 0, 5, 'output_renders stayed 0: the output window never drew')
    # Behind the user's windows on macOS: drawn only because `keep_drawing` pumps it on a change.
    before = app.state()['output_renders']
    t.do('next', text=VERSE[1])
    t.step = 'the covered output draws the change'
    app._poll(lambda s: s['output_renders'] > before, 5, 'the capture window did not draw the next slide')
    t.do('window/output', key_window='output')
    t.do('window/operator', key_window='operator')
    t.do('key/secondary-shift-o', wait={'outputs_open': 0}, text=VERSE[1])
    t.do('window/output', allow_bad=True, bad=1, key_window='operator')


def s_whole_letters(t: Run) -> None:
    """A large *o* in the system font is as round on its left as on its right. macOS only (`sips`), where GPUI cuts the
    left off (`platform::application`); elsewhere nothing is checked."""
    if sys.platform != 'darwin':
        return
    app = t.start('window')
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'the first run ended with {result}')
    edit_song_theme(app, max_text_size=40)
    app.launch()
    folder = app.dir / 'seed' / 'letters'
    folder.mkdir(parents=True, exist_ok=True)
    (folder / 'Letters.txt').write_text('Letters\n\n[Verse 1]\no\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 1})
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Letters', 'next', text='o', live_ix=0)
    settled_renders(app, 'output_text')
    png, _ = app.shot('output', out=HOME / 'shots' / 'whole-letters.png', full=True)
    bmp = png.with_suffix('.bmp')
    run(['sips', '-s', 'format', 'bmp', str(png), '--out', str(bmp)])
    data = bmp.read_bytes()
    width, height = (abs(int.from_bytes(data[at:at + 4], 'little', signed=True)) for at in (18, 22))
    start, size = int.from_bytes(data[10:14], 'little'), int.from_bytes(data[28:30], 'little') // 8
    pitch = (width * size + 3) // 4 * 4
    # The middle of the window: its title bar and corners are no letter.
    rows = [data[start + y * pitch:start + y * pitch + width * size:size] for y in range(height // 5, height * 4 // 5)]
    lit = [sum(row[x] > 128 for row in rows) for x in range(width // 5, width * 4 // 5)]
    ink = [n for n in lit if n]
    t.check(len(ink) > 150, f'no large letter on the output: {len(ink)} columns of ink')
    # Not the outermost columns, whose height is up to where the letter falls between two pixels.
    left, right = sum(ink[:4]), sum(ink[-4:])
    t.check(left < right * 1.7, f'the o is cut off on the left: its edge there has {left} pixels of ink, the right one {right}')


def s_song_text_size(t: Run) -> None:
    """The output sizes each slide of a song on its own; with the theme's *One size per song* every slide has the
    size of the one that needs the smallest."""
    app = t.start('window,long_slides')
    # Twelve short lines are sized by the height they take, whatever the system's font; one long line may wrap instead.
    slides = [VERSE[0], '\n'.join(f'Line {n}' for n in range(1, 13))]
    folder = app.dir / 'seed' / 'sizes'
    folder.mkdir(parents=True, exist_ok=True)
    verses = '\n\n'.join(f'[Verse {n}]\n{text}' for n, text in enumerate(slides, 1))
    (folder / 'Two Sizes.txt').write_text(f'Two Sizes\n\n{verses}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 1})

    def sizes() -> list[float]:
        t.do('output', wait={'outputs_open': 1})
        t.do('song/Two Sizes', slides=2)
        found = []
        for ix, verse in enumerate(slides):
            before = app.state()['output_renders']
            t.do('next', live_ix=ix, text=verse)
            t.step = f'slide {ix + 1} on the output'
            app._poll(lambda s: s['output_renders'] > before and s['text_size'], 5, 'the output never drew it')
            # Past the fade: its frames would count as the next slide's draw, with this slide's size.
            found.append(settled_renders(app, 'output_text')['text_size'])
        return found

    own = sizes()
    t.check(own[0] - own[1] > 1, f'a short and a long slide were not sized on their own: {own}')
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'the first run ended with {result}')
    edit_song_theme(app, one_size=True)
    app.launch()
    one = sizes()
    # To a tenth, give or take: a font may set a line a hair wider at one size than at another.
    t.check(all(abs(size - min(own)) < 0.15 for size in one), f'one size per song gave {one}; on their own {own}')


def s_long_lines(t: Run) -> None:
    """*Long lines* in the theme editor: a line too long for the screen shrinks to stay on one row or breaks into rows
    of bigger text, on the live slide at once; the choice is saved and kept after a restart."""
    app = t.start('window')
    # Some 32 letters' widths: too small for one row to *Automatic*, still readable to *Keep on one row*.
    long = 'Amazing grace, how sweet the sound that saved a wretch like me'
    folder = app.dir / 'seed' / 'long'
    folder.mkdir(parents=True, exist_ok=True)
    # Some 23: *Automatic* keeps it on one row, a little smaller, and only *Keep text big* breaks it.
    longish = 'Jesus loves me, this I know, for the Bible tells'
    (folder / 'Long Line.txt').write_text(f'Long Line\n\n[Verse 1]\n{long}\n\n[Verse 2]\n{longish}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 1})

    def saved() -> str:
        return json.loads(query(app.library, 'SELECT data FROM themes ORDER BY id LIMIT 1'))['long_lines']

    def show() -> float:
        t.do('output', wait={'outputs_open': 1})
        t.do('song/Long Line', 'next', live_ix=0, text=long)
        t.step = 'the long line on the output'
        app._poll(lambda s: s['text_size'], 5, 'the output never drew it')
        return settled_renders(app, 'output_text')['text_size']

    automatic = show()
    t.do('theme_long_lines/big', allow_bad=True, bad=1)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/123', FIRST_THEME, THEME_TABS[0], settings_tab=0)
    t.do('theme_long_lines/one_row')
    t.step = 'Keep on one row'
    app._poll(lambda s: s['text_size'] < automatic * 0.8, 5, f'the live line kept its size, {automatic}')
    one_row = app.state()['text_size']
    t.check(saved() == 'OneRow', f'the library has {saved()}')
    t.do('theme_long_lines/big')
    t.step = 'Keep text big'
    app._poll(lambda s: s['text_size'] > one_row * 1.25, 5, f'the live line kept its size, {one_row}')
    t.check(saved() == 'Big', f'the library has {saved()}')
    t.do('theme_long_lines/one_row')
    app._poll(lambda s: s['text_size'] == one_row, 5, f'the live line did not go back to {one_row}')
    t.do('theme_long_lines/automatic')
    app._poll(lambda s: s['text_size'] == automatic, 5, f'the live line did not go back to {automatic}')
    t.do('window/operator', 'next', live_ix=1, text=longish)
    t.step = 'a line a little too long, on Automatic'
    app._poll(lambda s: s['text_size'] < automatic * 0.95, 5, f'it is as large as the line in rows, {automatic}')
    smaller = settled_renders(app, 'output_text')['text_size']
    t.do('window/settings', 'theme_long_lines/big')
    t.step = 'a line a little too long, on Keep text big'
    app._poll(lambda s: s['text_size'] > smaller * 1.1, 5, f'it kept its size, {smaller}')
    t.do('theme_long_lines/one_row')
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'the first run ended with {result}')
    app.launch()
    again = show()
    t.check(abs(again - one_row) < 0.15, f'after a restart the line has {again}, before it {one_row}')


def s_window_text_size(t: Run) -> None:
    """Settings → General → *Text size* scales the app's own windows at once and after a restart, and the panes follow;
    the output and the stage keep theirs."""
    app = t.start('window,songs')
    # The output and the stage open in turn: a machine with one screen has no place for both.
    t.do('stage', wait={'stage_open': True})
    state = app.state()
    t.check(state['rem_sizes'] == [16, None, None, 16], f'the windows start at {state["rem_sizes"]}')
    t.do('key/secondary-1', 'resize/1000/600')
    app._poll(lambda s: s['song_row_height'], 5, 'the song list drew no row')
    row = app.state()['song_row_height']
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'general/text_size/large', 'resize/820/560', 'window/operator')
    # A covered window draws no frame of its own: the new size does.
    t.do('resize/980/600', wait={'rem_sizes': [20, 20, None, 16]})
    t.step = 'the song list after Large'
    app._poll(lambda s: s['song_row_height'] > row * 1.2, 5, f'a song row kept its height, {row}')
    t.check(query(app.dir / 'library.db', "select value from settings where key = 'text_size'") == 'large', 'not saved')
    t.do('window/settings', 'general/text_size/small', 'resize/830/560', 'window/operator')
    t.do('resize/1000/600', wait={'rem_sizes': [14, 14, None, 16]})
    t.step = 'the song list after Small'
    app._poll(lambda s: s['song_row_height'] < row * 0.95, 5, f'a song row kept its height, {row}')
    t.check(query(app.dir / 'library.db', "select value from settings where key = 'text_size'") == 'small', 'not saved')
    t.do('stage', wait={'stage_open': False})

    def on_output() -> float:
        """The text size of Amazing Grace's first slide, drawn anew."""
        # Another song first, so that the slide is a new one each time.
        t.do('song/Doxology', 'next', text=DOXOLOGY)
        t.do('output', wait={'outputs_open': 1})
        before = app.state()['output_renders']
        t.do('song/Amazing Grace', 'next', text=VERSE[0])
        t.step = 'the first slide on the output'
        app._poll(lambda s: s['output_renders'] > before and s['text_size'], 5, 'the output never drew it')
        return settled_renders(app, 'output_text')['text_size']

    small = on_output()
    t.check(app.state()['rem_sizes'][2] == 16, f'the output shrank too: {app.state()["rem_sizes"]}')
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'the first run ended with {result}')
    app.launch()
    t.step = 'after a restart'
    app.wait({'rem_sizes': [14, None, None, None]})
    drawn = {'small': small}
    for size, rem in (('large', 20), ('normal', 16)):
        t.do('key/secondary-,', wait={'settings_open': True})
        t.do('window/settings', f'general/text_size/{size}', 'resize/820/560', 'window/operator')
        t.do('resize/980/600', 'resize/990/600', wait={'rem_sizes': [rem, rem, None, None]})
        drawn[size] = on_output()
        t.check(app.state()['rem_sizes'][2] == 16, f'the output changed too: {app.state()["rem_sizes"]}')
        t.do('output', wait={'outputs_open': 0})
        t.do('window/settings', 'key/secondary-w', wait={'settings_open': False})
    t.check(len(set(drawn.values())) == 1, f'the output drew {drawn}')


def s_display_output(t: Run) -> None:
    """An output that follows a display opens, draws, closes and opens again with no errors.log line: on a second
    display it covers it borderless (`platform::cover_screen`), else it is a 960×540 window."""
    app = t.start('display,songs')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.do('output', wait={'outputs_open': 1})
    t.step = 'the output draws'
    app._poll(lambda s: s['output_renders'] > 0, 5, 'output_renders stayed 0: the output window never drew')
    t.do('output', wait={'outputs_open': 0})
    t.do('output', wait={'outputs_open': 1})
    t.do('next', text=VERSE[1])


def s_stage_display(t: Run) -> None:
    """The stage display toggles by command and by key."""
    t.start('songs')
    t.do('stage', wait={'stage_open': True})
    t.do('window/stage', key_window='stage')
    t.do('window/operator', 'key/secondary-shift-m', wait={'stage_open': False}, key_window='operator')
    t.do('action/operator::ToggleStage', wait={'stage_open': True})
    t.do('stage', wait={'stage_open': False})


def s_welcome(t: Run) -> None:
    """A new library: *New song* on the welcome opens the song editor, and the song written there is the first one."""
    t.start()
    t.do('resize/1280/800', 'click/left/763/492', songs=0, bibles=0, editor='song')
    t.do('type/First song', 'key/secondary-s', editor=None, songs=1, item_title='First song')


def s_welcome_search(t: Run) -> None:
    """A new library: a letter typed in Search songs redraws the centre, which leaves its welcome."""
    t.start()
    before = t.do('key/secondary-f', tab='songs', songs=0)
    after = t.do('type/a')
    # The search answers off the main thread: the centre redraws when its answer lands, in the next frame a covered
    # window gets, which a key line draws (→ at the end of the field moves nothing).
    for _ in range(50):
        if after['renders']['center'] > before['renders']['center']:
            break
        after = t.do('key/right')
    t.check(after['renders']['center'] > before['renders']['center'], 'the centre kept its welcome')


def s_search_enter(t: Run) -> None:
    """The song search answers off the main thread: Enter or Down straight after typing acts
    on the songs for the text as typed, never on the list from before it."""
    t.start('songs')
    # Answers land a second late, so Enter and Down really come while the search runs: the list still shows 3.
    t.do('key/secondary-f', 'slow_search/1000', tab='songs', songs=3)
    t.do('type/lant', songs=3)
    t.do('key/enter', item_title='Lantern Road', cue_ix=0, live_ix=None, songs=1)
    t.do('key/secondary-f', 'key/secondary-a', 'type/doxo', songs=1, item_title='Lantern Road')
    t.do('key/down', item_title='Doxology', songs=1)
    t.do('slow_search/0', 'key/secondary-f', 'key/secondary-a', 'type/amaz', 'key/enter', item_title='Amazing Grace', cue_ix=0)
    t.do('key/right', live_ix=0, cue_ix=None)
    t.do('key/secondary-f', 'key/secondary-a', 'type/zzzz', 'key/enter', item_title='Amazing Grace', live_ix=0, cue_ix=None)
    t.do('key/secondary-a', 'type/the', 'key/down', 'key/down', songs=2, item_title='Lantern Road')
    t.do('key/enter', item_title='Lantern Road', cue_ix=0)
    t.do('song/Doxology', 'key/secondary-f', 'key/enter', item_title='Doxology', cue_ix=0)
    t.do('key/secondary-f', 'key/secondary-a', 'key/backspace', 'key/enter', songs=3, item_title='Doxology', cue_ix=0)


def s_search_line(t: Run) -> None:
    """A song found by its lyrics gets the slide with the matching line cued, from the Songs
    tab's Enter and Down and from ⌘K; one found by its title starts at slide 1. Nothing goes live by itself."""
    t.start('songs')
    t.do('song/Doxology', 'next', live_ix=0, text=DOXOLOGY)
    t.do('key/secondary-f', 'type/the light and wa', 'key/enter', songs=1, songs_close=False, item_title='Lantern Road',
         cue_ix=1, live_ix=None, text=DOXOLOGY)
    t.do('key/right', live_ix=1, text='Carry the light and walk with me')
    t.do('key/secondary-f', 'type/dangers', 'key/down', item_title='Amazing Grace', cue_ix=2, live_ix=None)
    t.do('key/enter', cue_ix=2)
    t.do('key/secondary-f', 'type/amazing', 'key/enter', item_title='Amazing Grace', cue_ix=0)
    t.do('key/secondary-k', 'type/walk with me', 'key/enter', item_title='Lantern Road', cue_ix=1, live_ix=None)
    t.do('key/secondary-k', 'type/lantern', 'key/enter', item_title='Lantern Road', cue_ix=0)
    t.do('song/walk%20with%20me', item_title='Lantern Road', cue_ix=0)


def s_search_close(t: Run) -> None:
    """A search no song matches lists the closest ones, and Enter cues the first. In ⌘K they
    come last; a song deleted is never close, and a command URL never guesses."""
    app = t.start('songs')
    t.do('key/secondary-f', 'type/amazng grace', wait={'songs_close': True}, songs=1)
    t.do('key/enter', item_title='Amazing Grace', cue_ix=0)
    t.do('key/secondary-f', 'type/amazing', 'key/enter', songs=1, songs_close=False)
    t.do('key/secondary-f', 'type/cary the ligt', 'key/enter', songs_close=True, item_title='Lantern Road', cue_ix=1)
    t.do('key/secondary-f', 'type/zebra', 'key/enter', songs=0, songs_close=False, item_title='Lantern Road')
    t.do('key/secondary-k', 'type/doxolgy', 'key/enter', item_title='Doxology', cue_ix=0, live_ix=None)
    blank = app.dir / 'seed' / 'Blank Page.txt'
    blank.write_text('Blank Page\n\n[Verse 1]\nNothing\n', encoding='utf-8')
    t.do('key/secondary-f', 'key/backspace', wait={'songs': 3})
    t.do(f'import/{blank}', wait={'songs': 4})
    t.do('key/secondary-k', 'type/black', 'key/enter', black=True, item_title='Doxology')
    t.do('black', black=False)
    t.do('delete_song/Doxology', 'key/enter', wait={'songs': 3})
    t.do('key/secondary-f', 'type/doxolgy', 'key/enter', songs=0, songs_close=False)
    t.expected_log = ['No song matches "amazng grace"']
    t.do('song/amazng%20grace', item_title='')


def s_find_focus(t: Run) -> None:
    """⌘F opens a search on every tab: on Service and Listen, which have no box, the ⌘K palette, so the letters typed
    after it never drive the projector (`l` is the logo, `c` the chorus, `.` Black)."""
    t.start('songs,logo')
    tabs = ['key/secondary-3'] + (['action/operator::ShowListener'] if sys.platform == 'darwin' else [])
    for tab in tabs:
        t.do('song/Lantern Road', 'next', live_ix=0)
        t.do(tab, 'key/secondary-f', 'type/cl.', live_ix=0, logo=False, black=False)
        t.do('key/secondary-a', 'key/secondary-f', 'type/doxo', 'key/enter', item_title='Doxology', cue_ix=0, logo=False)
    t.do('key/secondary-3', 'type/l', logo=True)


def s_search_boxes(t: Run) -> None:
    """⌘1, ⌘2 and ⌘F select the text a search box holds, so typing replaces it; Esc there gives the keys back to the
    slides, a second one pressed with it does nothing, and only a later Esc clears."""
    t.start('songs,bible')
    t.do('key/secondary-2', 'type/ps 23:1', 'key/enter', item_title='Psalms 23', cue_ix=0)
    t.do('key/secondary-2', 'type/jn 3:16', 'key/enter', item_title='John 3', cue_ix=0)
    t.do('key/right', cleared=False, live_ix=0)
    t.do('key/secondary-1', 'type/lant', 'key/secondary-f', 'type/amaz', 'key/enter', item_title='Amazing Grace', songs=1)
    t.do('key/right', live_ix=0)
    for tab in ('key/secondary-1', 'key/secondary-2'):
        t.do(tab, 'key/escape', 'key/escape', cleared=False, live_ix=0)
        time.sleep(0.6)
        t.do('key/escape', cleared=True, text='')
        t.do('key/escape', cleared=False, text=VERSE[0])
    t.do('key/secondary-1', 'key/escape', 'type/2', live_ix=1)


def s_clicker(t: Run) -> None:
    """A clicker's Page Down and Page Up move the slides whatever has the focus: the lyrics box, a dialog, Settings,
    an output window."""
    t.start('songs,window')
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', live_ix=0)

    def moves() -> None:
        t.do('key/pagedown', live_ix=1, text=VERSE[1])
        t.do('key/pageup', live_ix=0, text=VERSE[0])

    t.do('key/secondary-f')
    moves()
    # A new song's title, then its lyrics box: what is typed there after the clicker is still the song's text.
    t.do('key/secondary-n', 'type/New Song')
    moves()
    t.do(*['key/tab'] * LYRICS_TABS, 'type/one', 'key/enter', 'type/two')
    moves()
    t.do('type/ more', 'key/secondary-s', item_title='New Song', songs=4, slides=1)
    t.do('key/right', text='one\ntwo more')
    t.do('song/Amazing Grace', 'next', live_ix=0)
    # Messages, quick text and the shortcuts sheet are dialogs; the letters stay theirs.
    for dialog in ('key/secondary-j', 'key/secondary-t', 'key/secondary-/'):
        t.do(dialog, 'type/l')
        moves()
        t.do('key/escape', cleared=False, live_ix=0, logo=False)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', key_window='settings')
    moves()
    t.do('window/output', key_window='output')
    moves()
    t.do('window/settings', 'key/secondary-w', wait={'settings_open': False})


def s_draft_kept(t: Run) -> None:
    """A Bible reference typed while a song has unsaved edits asks first: Esc keeps editing, *Discard* drops them, and
    Enter saves them. Esc in the editor is Cancel, which asks too, and never clears the screen. A song without a title
    can't be saved, and one that loses all its words asks and can be had back."""
    t.start('songs,bible')
    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.do('key/secondary-n', 'type/Draft Song')
    t.do('key/secondary-2', 'type/jn 3:16', 'key/enter', item_title='Amazing Grace', live_ix=0)
    t.do('key/escape', item_title='Amazing Grace', songs=3)
    t.do('key/secondary-s', item_title='Draft Song', songs=4)
    t.do('key/secondary-n', 'type/Another', 'key/secondary-2', 'type/ps 23:1', 'key/enter', item_title='Draft Song')
    t.do(*AT_LEFT(1), item_title='Psalms 23', cue_ix=0, songs=4, editor=None)
    t.do('key/secondary-n', 'type/Another', 'key/secondary-2', 'type/ps 23:1', 'key/enter', 'key/enter', item_title='Psalms 23', songs=5, editor=None)
    t.do('key/secondary-n', 'key/secondary-2', 'type/jn 3:16', 'key/enter', item_title='John 3', cue_ix=0)
    # Esc: from a field, and with nothing typed.
    t.do('next', live_ix=0, cleared=False)
    t.do('key/secondary-n', 'key/escape', editor=None, dialog=False, cleared=False)
    t.do('key/secondary-n', 'type/Third', 'key/escape', editor='song', dialog=True, cleared=False)
    t.do('key/escape', editor='song', dialog=False, cleared=False)
    # Without its title it stays, however it is saved.
    t.do(*['key/backspace'] * 5, *['key/tab'] * LYRICS_TABS, 'type/words', 'key/secondary-s', editor='song', songs=5)
    t.do('key/escape', 'key/enter', editor='song', dialog=False, songs=5)
    t.do('key/escape', *AT_LEFT(1), editor=None, songs=5, cleared=False)
    t.do('song/Doxology', 'action/operator::EditSlide', editor='song', slides=1)
    t.do('key/secondary-a', 'key/backspace', 'key/secondary-s', editor='song', dialog=True)
    t.do('key/escape', editor='song', dialog=False)
    t.do('key/secondary-s', 'key/enter', editor=None, dialog=False, slides=0)
    t.do('restore_song/Doxology', 'song/Doxology', slides=1)


def s_keys_after_a_dialog(t: Run) -> None:
    """Esc in a dialog with a text field gives the keys back to the slides, at once and from wherever it was opened."""
    t.start('service,window')
    t.do('item/1', 'next', live_ix=0)
    menu = ['key/secondary-3', 'key/shift-f10']
    # Set start time in the menu of the open service, and New service from a list in the one on its name.
    button = ['quiet/300', 'key/secondary-3']
    for opens in (['key/secondary-t'], ['key/secondary-j'], ['action/operator::NewServiceFromList'],
                  [*menu, *['key/down'] * 5, 'key/enter'], [*menu, *['key/down'] * 6, 'key/enter'],
                  [*button, SERVICE_ACTIONS, *['key/down'] * 3, 'key/enter'], [*button, SERVICES, *['key/down'] * 2, 'key/enter']):
        t.do(*opens, dialog=True)
        t.do('key/escape', 'key/right', dialog=False, live_ix=1)
        t.do('key/left', live_ix=0)
    t.do('edit/1', 'song/Amazing Grace', 'key/right', editor=None, item_title='Amazing Grace', live_ix=0)
    t.do('key/secondary-1', 'type/Holy', 'song/Bilingual Hymn', 'key/space', item_title='Bilingual Hymn', live_ix=None, text=VERSE[0])


def s_link_while_typing(t: Run) -> None:
    """A song or a passage that a link loads leaves the keys where the operator types, and a link pressed again while
    the question about unsaved edits is open asks nothing more."""
    t.start('songs,bible,service')
    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.do('key/secondary-t', 'type/Parent of', 'song/Doxology', 'type/ 12', item_title='Doxology', dialog=True, text=VERSE[0])
    t.do('bible/John 3:16', 'type/ come', item_title='John 3', live_ix=None, dialog=True, text=VERSE[0])
    t.do('key/enter', quick_text=True, text='Parent of 12 come')
    # An empty search box keeps the keys too, or the title typed next would run as slide keys (l the logo, c the chorus).
    t.do('next', live_ix=0)
    t.do('key/secondary-1', 'song/Amazing Grace', 'type/lc1', item_title='Amazing Grace', live_ix=None, logo=False)
    t.do('edit/3', 'type/zz', *['item/1'] * 3, editor='item', item=None, dialog=True)
    t.do(*AT_LEFT(1), editor=None, item=1, dialog=False)


def s_quit_asks(t: Run) -> None:
    """Quit asks while an output is open, then about unsaved edits, once however often it is pressed; otherwise it
    quits at once."""
    app = t.start('songs,window')
    quit = 'action/app::Quit'
    t.do('song/Amazing Grace', 'next', 'output', wait={'outputs_open': 1})
    t.do(quit, quit, 'key/f19', outputs_open=1, live_ix=0)
    t.do('key/escape', cleared=False)
    t.do('key/right', live_ix=1)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', quit, 'window/operator', 'key/f19', 'key/escape', outputs_open=1, cleared=False)
    t.do('output', wait={'outputs_open': 0})
    t.do('key/secondary-n', 'type/Draft', quit, 'key/f19', 'key/escape', 'key/secondary-s', songs=4, item_title='Draft')
    t.step = quit
    with open(app.dir / 'commands.txt', 'a', encoding='utf-8', newline='\n') as commands:
        commands.write(quit + '\n')
    deadline = time.monotonic() + 10
    while app.exit_code() is None and time.monotonic() < deadline:
        time.sleep(0.02)
    t.check(app.exit_code() == 0, f'with nothing open or unsaved, Quit left the app at {app.exit_code()}')


def s_palette_enter(t: Run) -> None:
    """⌘K Enter acts on the rows the operator saw for the text as typed, and only on one: typing "cl" shows the Clear
    action first, "cle" a verse that is cued, and Enter right after the "e" cues it without clearing the screen."""
    t.start('songs,bible')
    t.do('song/Amazing Grace', 'next', text=VERSE[0], cleared=False)
    t.do('slow_search/1500', 'key/secondary-k', 'type/cl')
    time.sleep(1.7)  # a search for "cl" still running (were it off the main thread) has landed
    t.do('key/right')  # a frame: the palette's rows for "cl", Clear first
    t.do('type/e', 'key/enter', item_title='Proverbs 20', cue_ix=0, live_ix=None, text=VERSE[0], cleared=False,
         black=False)


@alone
def s_long_list(t: Run) -> None:
    """The slide list builds only the rows in view: a 40-slide song keeps its live row in view
    when a key moves it, after a jump to the end, and on a song just loaded. In front: a covered
    window draws no slide change to its end."""
    app = t.start('songs', front=True)
    folder = app.dir / 'seed' / 'long'
    folder.mkdir(parents=True, exist_ok=True)
    verses = '\n\n'.join(f'[Verse {n}]\nLine one of verse {n}\nLine two of verse {n}' for n in range(1, 41))
    (folder / 'Long Song.txt').write_text(f'Long Song\n\n{verses}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 4})
    t.do('song/Long Song', 'key/right', slides=40, live_ix=0)
    settled = {'slides_moving': False, 'live_row_shown': True}
    t.do('', wait=settled)
    t.do('last', 'key/left', live_ix=38, wait=settled)
    t.do('key/right', live_ix=39, wait=settled)
    t.do('first', 'key/right', live_ix=1, wait=settled)
    t.do('song/Doxology', 'song/Long Song', 'last', 'key/left', 'key/f19', live_ix=38, wait=settled)


def long_songs(t: Run, view: str) -> App:
    """Two songs of 40 slides, *Long Song* with its first one live, in front: macOS draws no covered window."""
    app = t.start('songs,window' + (',grid' if view == 'grid' else ''), front=True)
    folder = app.dir / 'seed' / 'long'
    folder.mkdir(parents=True, exist_ok=True)
    for title in ('Long Song', 'Other Song'):
        verses = '\n\n'.join(f'[Verse {n}]\nLine one of verse {n}\nLine two of verse {n}' for n in range(1, 41))
        (folder / f'{title}.txt').write_text(f'{title}\n\n{verses}\n', encoding='utf-8')
    t.do(f'import/{folder}', wait={'songs': 5})
    t.do('output', wait={'outputs_open': 1})
    return app


def slide_glide(t: Run, view: str) -> None:
    app = long_songs(t, view)

    def rests(ix: int, *lines: str, **shown: object) -> dict:
        t.do(*lines, live_ix=ix)
        return t.do('', wait={'slides_moving': False}, slide_frame=ix, **shown)

    shown = {'live_row_shown': True} if view == 'list' else {}
    t.do('song/Long Song', wait={'slides_moving': False}, slide_frame=0)
    rests(0, 'key/right', **shown)
    before = app.state()['glides']
    rests(1, 'key/right', **shown)
    app._poll(lambda s: s['key_glide_ms'] is not None and s['key_present_ms'] is not None, 3,
              lambda s: 'the slide change did not glide, or did not reach the output')
    state = app.state()
    t.check(state['glides'] == before + 1, f'{view}: {state["glides"] - before} motions for one slide change')
    t.check(state['key_present_ms'] < state['key_glide_ms'],
            f'{view}: the output had its slide {state["key_present_ms"]} ms after the key, the list was in place '
            f'after {state["key_glide_ms"]} ms')
    rests(6, *['key/right'] * 5, **shown)
    rests(4, 'key/right', 'key/left', 'key/left', 'key/left', **shown)
    rests(39, 'last', **shown)
    t.do('key/right', wait={'slides_moving': False}, slide_frame=39, live_ix=39)
    rests(0, 'first', **shown)
    t.do('last', 'resize/980/600', wait={'slides_moving': False}, slide_frame=39, live_ix=39, **shown)
    t.do('resize/1280/800', wait={'slides_moving': False}, slide_frame=39, **shown)
    time.sleep(0.3)  # Windows: the window has its size a moment later, and a *Clear* in that same draw doesn't glide
    glides = app.state()['glides']
    t.do('clear', wait={'glides': glides + 1, 'slides_moving': False}, slide_frame=39, cleared=True)
    t.do('clear', wait={'glides': glides + 2, 'slides_moving': False}, slide_frame=39, cleared=False)
    glides += 2
    t.do('song/Other Song', wait={'slides_moving': False}, slide_frame=0)
    t.check(app.state()['glides'] == glides, f'{view}: another song slid into place')
    t.do('song/Long Song', 'reduce_motion/on', wait={'slides_moving': False}, slide_frame=0)
    rests(0, 'first', **shown)
    rests(1, 'key/right', **shown)
    t.check(app.state()['glides'] == glides, f'{view}: something moved with Reduce motion on')
    t.do('reduce_motion/off')


@alone
def s_slide_glide_list(t: Run) -> None:
    """A slide change glides in the list: the output has its slide first; quick presses, a jump, Next at the item's end
    and a new window size end on the live slide; another song is there at once; *Reduce motion* moves nothing."""
    slide_glide(t, 'list')


@alone
def s_slide_glide_grid(t: Run) -> None:
    """`slide_glide_list` in the grid, where the outline glides."""
    slide_glide(t, 'grid')


@alone
def s_slide_double_click(t: Run) -> None:
    """A double click low in the list or grid shows the slide its first click was on, though the rows move between the
    two, also when the second is a few points off; a click elsewhere right after it still works. A slide pressed while
    the rows move is shown when the button comes up, and none when it comes up elsewhere."""
    for view in ('list', 'grid'):
        app = long_songs(t, view)
        t.do('resize/1280/800', 'song/Long Song', 'key/home', wait={'slides_moving': False}, live_ix=0)
        for y in (400, 445, 480, 565, 625, 685):  # on a slide in both views
            t.do('key/end', 'key/home', wait={'slides_moving': False}, live_ix=0)
            first = t.do(f'click/left/450/{y}')['live_ix']
            time.sleep(0.12)
            again = t.do(f'click/left/453/{y + 4}')
            t.check(again['live_ix'] == first, f'{view}: a double click at {y} showed slide {first}, then {again["live_ix"]}')
            other = t.do('click/left/450/230', wait={'slides_moving': False})['live_ix']
            t.check(other != first, f'{view}: a click elsewhere right after a double click did nothing')
        t.do('key/home', wait={'slides_moving': False})
        aimed = t.do('click/left/450/600', wait={'slides_moving': False})['live_ix']
        time.sleep(0.6)
        t.do('key/end', 'key/home', wait={'slides_moving': False})
        t.do('mouse_down/450/600', 'key/end', wait={'slides_moving': False}, live_ix=39)
        t.do('mouse_up/450/600', live_ix=aimed)
        time.sleep(0.6)
        t.do('key/end', 'key/home', wait={'slides_moving': False})
        t.do('mouse_down/450/600', 'mouse_up/450/300', live_ix=0)
        t.do('mouse_down/450/600', 'mouse_up/60/600', 'mouse_up/450/600', live_ix=0)
        wrong, t.app = t.finish(), None
        t.check(not wrong, '; '.join(wrong))


@alone
def s_thumbnail_hover(t: Run) -> None:
    """The thumbnail under the pointer lights its outline as the pointer comes, and only the slides are drawn for it."""
    app = long_songs(t, 'grid')
    t.do('resize/1280/800', 'song/Long Song', 'next', wait={'slides_moving': False})
    for to, on in (('450/600', 'onto a thumbnail'), ('450/90', 'off it')):
        before = settled_renders(app, 'slides')
        t.do(f'move/{to}')
        drawn = counted(before, settled_renders(app, 'slides'))
        t.check(drawn['slides'] > 0 and drawn['center'] == 0, f'the pointer moved {on}: {drawn}')


@alone
def s_slide_key_repeat(t: Run) -> None:
    """With an arrow key held (a press each 33 ms, and each 90) the frame stays with the live slide: from the third
    press on no draw of the list or grid has it two slides behind, or a part of the live row out of view."""
    for view in ('list', 'grid'):
        app = long_songs(t, view)
        t.do('resize/1280/800', 'song/Long Song', 'first', wait={'slides_moving': False}, live_ix=0)
        for every in (33, 90):
            for key, start, end in (('right', 0, 30), ('left', 30, 0)):
                t.do(f'repeat/{key}/30/{every}')
                state = app._poll(lambda s: s['live_ix'] == end and not s['slides_moving'], 10, 'the presses did not end')
                draws = [draw for draw in state['live_drawn'] if abs(draw[0] - start) > 2]
                what = f'{view}, {key} each {every} ms'
                t.check(len(draws) > 25, f'{what}: only {len(draws)} draws')
                behind, hidden_draws = max(draw[1] for draw in draws), [draw for draw in draws if not draw[2]]
                t.check(behind < 2, f'{what}: the frame was {behind:.2f} slides behind')
                t.check(not hidden_draws, f'{what}: the live row was not in view in {len(hidden_draws)} of {len(draws)} draws')
        wrong, t.app = t.finish(), None
        t.check(not wrong, '; '.join(wrong))


@alone
def s_slide_edit_in_motion(t: Run) -> None:
    """*Last*, then *Edit this slide* before the list has got there, and a save: the live slide is in view."""
    long_songs(t, 'list')
    t.do('song/Long Song', 'first', wait={'slides_moving': False}, live_ix=0)
    t.do('last', 'action/operator::EditSlide', editor='song', live_ix=39)
    t.do('type/More ', 'key/secondary-s', wait={'editor': None, 'slides_moving': False}, live_ix=39, live_row_shown=True)


@alone
def s_reduce_motion_words(t: Run) -> None:
    """With *Reduce motion* the words of the slides never dim, however fast the live slide changes: the third verse's
    picture is the same while Esc clears and shows the first one again and again. macOS and Windows only."""
    app = t.start('songs,window', front=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('resize/1280/800', 'song/Amazing Grace', 'reduce_motion/on', 'first', wait={'slides_moving': False}, live_ix=0)
    if not PIXELS:
        return
    size = (320, 200)  # a quarter of the window's points

    def words(name: str) -> list[int]:
        return [max(row[90 * 3:150 * 3]) for row in grab(app, name, window='operator', size=size)[80:93]]

    rest = words('reduce-rest')
    t.check(max(rest) - min(rest) > 40, f'no words where the third verse should be: {rest}')
    t.do('repeat/escape/60/60')
    for n in range(4):
        seen = words(f'reduce-{n}')
        t.check(max(abs(a - b) for a, b in zip(rest, seen)) < 12, f'the third verse changed: {rest} to {seen}')
    app._poll(lambda s: not s['slides_moving'], 10, 'the fade did not end')
    t.do('reduce_motion/off')


def s_library_tab_keys(t: Run) -> None:
    """With the focus on the library's tabs the arrow keys, Home and End go from tab to tab, and move no slide, with an
    editor open neither."""
    t.start('songs,service')
    t.do('song/Amazing Grace', 'first', live_ix=0)
    t.do('key/tab', 'key/right', tab='bible', live_ix=0, cleared=False)
    t.do('key/left', tab='songs')
    t.do('key/left', tab='media')
    t.do('key/right', tab='songs')
    t.do('key/end', tab='media')
    t.do('key/home', tab='songs', live_ix=0)
    # With an editor open none of a tab's keys, nor another title bar button's, moves a slide.
    t.do('action/operator::EditSlide', editor='song')
    t.do('action/operator::ShowService', 'key/shift-tab', 'key/right', editor='song', live_ix=0)
    for key in ('key/right', 'key/left', 'key/end', 'key/home', 'key/down', 'key/up', 'key/space', 'key/escape', 'type/.2'):
        t.do(key, live_ix=0, cleared=False, black=False, editor='song')


def s_keys_by_tab(t: Run) -> None:
    """Space and Enter press a button that Tab reached, and run the service after a click on one; `.` and L work from
    anywhere but a field, and Black's chord there too. Tab also reaches the service list and the slides, where ↑ and ↓
    choose another without showing it."""
    t.start('service,window,logo')
    t.do('output', 'item/1', 'next', wait={'outputs_open': 1}, live_ix=0)
    # The tab buttons, then *Show output*'s neighbour before them: *Clear*.
    t.do(*['key/tab'] * (6 if sys.platform == 'darwin' else 5), 'key/space', cleared=True, live_ix=0)
    t.do('key/enter', cleared=False, live_ix=0, item=1)
    t.do('type/.', black=True)
    t.do('type/.', 'type/l', black=False, logo=True)
    t.do('type/l', 'key/right', logo=False, live_ix=1)
    t.do('key/secondary-f', 'key/escape', 'key/secondary-1', 'key/secondary-shift-b', black=True, tab='songs')
    t.do('key/secondary-t', 'key/secondary-shift-b', black=False, dialog=True)
    t.do('key/escape', 'key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'key/secondary-shift-b', black=True)
    t.do('key/secondary-shift-b', 'key/secondary-w', 'window/operator', wait={'settings_open': False}, black=False)
    # The other keys to the items beside this one, for keyboards without a plain bracket.
    t.do('key/secondary-3', 'key/secondary-right', item=2, tab='service')
    t.do('key/secondary-left', item=1)
    for key, tab in zip('12345', ('songs', 'bible', 'service', 'listen', 'media')):
        if sys.platform == 'darwin':
            t.do(f'key/secondary-{key}', tab=tab)
    if sys.platform != 'darwin':
        t.do('key/secondary-4', tab='media')


def s_rows_by_tab(t: Run) -> None:
    """Tab reaches the service list and the slides, each as one stop: there ↑ and ↓ choose another row and Enter takes
    it, while → goes on with the slides."""
    t.start('service')
    t.do('key/secondary-3', 'item/1', 'next', live_ix=0, item=1)

    t.reach('service')
    t.do('key/down', item=1, live_ix=0)
    t.do('key/enter', item=2, live_ix=None)
    t.do('item/1', 'next', live_ix=0)
    t.reach('slides')
    t.do('key/down', 'key/down', live_ix=0, cue_ix=2)
    t.do('key/enter', live_ix=2, cue_ix=None)
    t.do('key/up', 'key/right', live_ix=1)
    # Esc is Clear there too, each time.
    t.do('key/escape', cleared=True, text='')
    t.do('key/escape', cleared=False, live_ix=1, text=VERSE[1])
    t.reach('service')
    t.do('key/escape', cleared=True, text='')
    t.do('key/escape', cleared=False, live_ix=1, text=VERSE[1])


def s_row_menu(t: Run) -> None:
    """A library row's "⋯" opens the row's menu without loading the row, and Shift+F10 opens the selected row's; the
    keys are the slides' again after it."""
    t.start('songs,service')
    t.do('action/operator::ShowSongs', songs=4, item_title='')
    # "⋯" of the second song, there once the pointer is on its row.
    t.do('click/left/259/211', item_title='', service_items=4)
    t.do('key/down', 'key/enter', item_title='', service_items=5)
    t.do('click/left/100/157', item_title='Amazing Grace')
    # The key next to the right Ctrl on many keyboards does the same.
    t.do('key/menu', 'key/down', 'key/enter', service_items=6, live_ix=None)
    t.do('key/right', live_ix=0)
    # With a menu open the keys it has no use for do nothing: none of them moves the slides or takes the row out.
    t.do('key/secondary-3', 'key/shift-f10', live_ix=0)
    for key in ('key/right', 'key/end', 'type/]', 'key/delete', 'key/backspace', 'key/space', 'type/c'):
        t.do(key, live_ix=0, item_title='Amazing Grace', service_items=6)
    t.do('key/escape', cleared=False)
    t.do('key/shift-f10', 'key/shift-escape', cleared=True, text='')
    t.do('key/escape', 'first', cleared=False, live_ix=0)
    # The item added last is selected; its menu's last row takes it out.
    t.do('key/secondary-3', 'key/shift-f10', 'key/up', 'key/enter', service_items=5, live_ix=0)


def s_slide_menu(t: Run) -> None:
    """Shift+F10 on the slides opens the live slide's menu, or the first one's, and Esc closes it without clearing the
    output; a Bible passage has none, and a row chosen in the library has its own."""
    app = t.start('songs,bible,service')
    edit = ('key/shift-f10', 'key/down', 'key/enter')
    t.do('song/Amazing Grace', 'next', 'next', live_ix=1, text=VERSE[1])
    t.do('key/shift-f10', 'key/escape', cleared=False, live_ix=1, text=VERSE[1], editor=None)
    # The keys are the slides' again.
    t.do('key/left', live_ix=0)
    # A clicker goes on under the menu, which stays open for its Esc.
    t.do('key/shift-f10', 'key/pagedown', live_ix=1)
    t.do('key/escape', cleared=False, text=VERSE[1])
    t.do('key/shift-f10', 'key/shift-f10', 'key/escape', cleared=False, text=VERSE[1])
    t.do('key/right', 'key/left', live_ix=1)
    t.do(*edit, editor='song')
    t.do('type/Once: ', 'key/secondary-s', editor=None, live_ix=1, text='Once: ' + VERSE[1])
    # The loaded song's row is chosen: its menu while the library was used last, the slide's after a slide key.
    t.do('key/secondary-1', 'key/escape', 'click/left/100/157', item_title='Amazing Grace', live_ix=None, service_items=4)
    t.do(*edit, editor=None, service_items=5)
    t.do('key/right', *edit, editor='song', service_items=5)
    t.do('key/secondary-s', editor=None)
    # So does a right click on the slides.
    t.do('click/left/100/157', 'click/right/455/155', 'key/escape', *edit, editor='song', service_items=5)
    t.do('key/secondary-s', editor=None)
    t.do('bible/jn 3:16', 'next', live_ix=0)
    time.sleep(0.6)  # past the last menu's Esc
    t.do('key/shift-f10', live_ix=0, cleared=False)
    t.do('key/escape', cleared=True)
    # None live and the first slide scrolled out of view: the song is back at the slide it was left at, its last.
    verses = '\n\n'.join(f'[Verse {n}]\nLine one of verse {n}\nLine two of verse {n}' for n in range(1, 41))
    song = app.dir / 'seed' / 'Long Song.txt'
    song.write_text(f'Long Song\n\n{verses}\n', encoding='utf-8')
    t.do(f'import/{song}', 'resize/1100/700', wait={'songs': 5})
    t.do('song/Long Song', 'last', 'song/Amazing Grace', 'next', 'type/r', item_title='Long Song', cue_ix=39, live_ix=None)
    t.do(*edit, editor='song')
    t.do('type/First: ', 'key/secondary-s', editor=None)
    # In view now: a click where it is shows it.
    t.do('key/shift-f10', 'key/escape', 'click/left/455/155', live_ix=0, text='First: Line one of verse 1\nLine two of verse 1')


def s_service_date_and_start(t: Run) -> None:
    """Enter in *Service start time* saves the time typed, and in *Service date* picks the day the arrows went to."""
    app = t.start('service')

    def saved() -> tuple:
        db = sqlite3.connect(app.library)
        try:
            return db.execute('SELECT date, start FROM services').fetchone()
        finally:
            db.close()

    # Rename…, Set date…, Set start time….
    t.do('key/secondary-3', SERVICE_ACTIONS, *['key/down'] * 3, 'key/enter', 'quiet/300')
    t.do('key/1', 'key/1', 'key/enter')
    t.eventually(lambda: saved() == (None, 11 * 60), 'Enter did not save 11:00')
    t.do(SERVICE_ACTIONS, *['key/down'] * 2, 'key/enter', 'quiet/300')
    t.do('key/right', 'key/enter')
    tomorrow = time.strftime('%Y-%m-%d', time.localtime(time.time() + 86400))
    t.eventually(lambda: saved() == (tomorrow, 11 * 60), f'Enter did not pick {tomorrow}')


def s_service_edit_stays(t: Run) -> None:
    """A service edit keeps the list where it is when the edited row is in view: moving an
    item down must not scroll its row to the top."""
    t.start()
    import_service(t, 'Long Service', [custom(f'Item {n}', f'Slide {n}') for n in range(1, 31)])
    t.do('key/secondary-3', tab='service', service_top=0)
    # f19 is bound to nothing: a line that only draws, where a reveal left for the next frame happens.
    t.do('item/3', 'key/alt-down', 'key/f19', item=4, service_top=0)
    t.do('key/alt-down', 'key/f19', item=5, service_top=0)
    # A row out of view still comes into view after an edit, at the bottom: the list scrolls the least it can.
    state = t.do('item/28', 'key/alt-down', 'key/f19', item=29)
    t.check(10 < state['service_top'] < 28, f'the moved row is not at the bottom of the view: top {state["service_top"]}')


def s_put_back(t: Run) -> None:
    """⌘Z puts back the service items removed last, one a press: each once, whoever removed it, never into another
    service, and never from a text field."""
    t.start('service,remote')
    address = remote_address(t)
    import_service(t, 'Letters', [custom(name, f'Slide {name}') for name in 'ABCD'])

    def titles() -> str:
        with phone_stream(address) as screen:
            return ''.join(row['title'] for row in until(t, events(screen), 'service')['rows'])

    def ok(body: dict) -> dict:
        status, answer = phone(address, body)
        t.check(status == 200 and answer.get('ok') is True, f'{body} got {status} {answer}')
        return answer.get('data') or {}

    t.do('item/2', 'key/secondary-3', 'key/backspace', 'item/2', 'key/backspace', service_items=2)
    t.do('key/secondary-1', 'key/secondary-z', service_items=2)
    t.do('key/secondary-3', 'key/secondary-z', service_items=3)
    t.step = 'one back'
    t.check(titles() == 'ACD', f'⌘Z gave {titles()}')
    t.do('key/secondary-z', 'key/secondary-z', service_items=4)
    t.step = 'both back'
    t.check(titles() == 'ABCD', f'two ⌘Z gave {titles()}')
    # A phone removes B and A, and puts A back itself: ⌘Z is B's then, and the phone's Undo of B is spent.
    t.step = 'a phone'
    removals = []
    for name in 'BA':
        with phone_stream(address) as screen:
            service = until(t, events(screen), 'service')
        ids = {row['title']: row['id'] for row in service['rows']}
        removals.append(ok({'cmd': 'remove', 'id': ids[name], 'version': service['version']})['removal'])
    t.app.wait({'service_items': 2})
    ok({'cmd': 'undo', 'removal': removals[1]})
    t.app.wait({'service_items': 3})
    t.do('key/secondary-z', service_items=4)
    t.check(titles() == 'ABCD', f'⌘Z after a phone gave {titles()}')
    status, answer = phone(address, {'cmd': 'undo', 'removal': removals[0]})
    t.check(answer == {'ok': False, 'error': 'not_found'}, f'a spent undo got {status} {answer}')
    t.do('item/4', 'key/backspace', service_items=3)
    t.do('service/QA Service', service_items=4)
    t.do('key/secondary-z', service_items=4)
    t.do('service/Letters', service_items=4)
    t.check(titles() == 'ABCD', f'⌘Z from another service gave {titles()}')
    t.do('replace/1', 'type/Amazing', 'key/enter', service_items=4)
    t.check(titles() == 'Amazing GraceBCD', f'the replacement gave {titles()}')
    t.do('key/secondary-z', service_items=4)
    t.check(titles() == 'ABCD', f'⌘Z after a replacement gave {titles()}')


def s_cleared_tag(t: Run) -> None:
    """The live slide's row and its service item's say LIVE only while the audience sees the words, else why not: with
    the output hidden, under Black, the logo, a quick text and the test pattern, cleared, in practice, and with another
    item loaded. The status names what is up instead."""
    t.start('service,window,logo')

    def says(*lines: str, tag: str, slide: bool = True, **more: object) -> None:
        t.do(*lines, live_slide_tag=tag if slide else None, live_item_tag=tag, **more)

    says('item/1', 'next', tag='HIDDEN', status='Not projecting')
    says('output', tag='LIVE', wait={'outputs_open': 1}, status='On the screen')
    says('clear', tag='WORDS HIDDEN', cleared=True, status='Words hidden')
    says('black', tag='BLACK', black=True, status='Black')
    says('black', 'logo', tag='LOGO', logo=True, cleared=True, status='Logo')
    says('logo', 'clear', tag='LIVE', logo=False, cleared=False)
    says('action/operator::QuickText', 'type/Welcome all', 'key/enter', tag='NOT SHOWN', text='Welcome all', status='Quick text')
    says('next', tag='LIVE', status='On the screen')
    # It never takes the slide the audience reads off the screen.
    says('action/operator::ShowTestPattern', tag='LIVE', test_pattern=False, status='On the screen')
    t.do('clear')
    says('action/operator::ShowTestPattern', tag='NOT SHOWN', test_pattern=True, status='Test pattern')
    says('item/1', 'next', tag='LIVE', test_pattern=False)
    says('item/2', 'clear', tag='WORDS HIDDEN', slide=False, item=2, live_item=1)
    says('clear', tag='LIVE', item=1)
    says('clear', 'next', tag='LIVE', cleared=False)
    says('output', tag='HIDDEN', wait={'outputs_open': 0})
    t.do('action/operator::TogglePractice', practice=True)
    says('item/1', 'next', tag='PRACTICE', status='Practice')
    says('clear', tag='PRACTICE', cleared=True)


def s_settings_window(t: Run) -> None:
    """Settings opens and closes by key, and takes the keys while it is the key window. *About*, at the end of its first
    page, shows the licences there and the keys in the main window."""
    t.start()
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'scroll/600/400/3000', key_window='settings')
    t.do('click/left/872/483', settings_dialog=True, dialog=False)
    t.do('key/escape', settings_dialog=False)
    time.sleep(0.5)  # a dialog fading out still takes the clicks
    t.do('click/left/885/556', wait={'dialog': True}, settings_dialog=False)
    t.do('window/operator', 'key/escape', 'window/settings', dialog=False)
    t.do('key/secondary-w', wait={'settings_open': False, 'key_window': 'operator'})
    t.do('action/settings::ShowSettings', wait={'settings_open': True})
    t.do('window/settings', 'action/settings::CloseSettings', wait={'settings_open': False})


# In Settings at 960x680: the first theme's picture, the way back to every theme, and the editor's tabs.
FIRST_THEME, ALL_THEMES = 'click/left/360/140', f'click/left/{140 if sys.platform == "darwin" else 70}/28'
THEME_TABS = [f'click/left/{x}/82' for x in (577, 636, 705, 770, 855)]


def at_right(x: int) -> int:
    """Where a button at the right end of Settings' title bar is: on Windows the app's own window buttons come after it."""
    return x - 138 if sys.platform == 'win32' else x


def s_settings_pages(t: Run) -> None:
    """A click in Settings' list opens each page, *Add output* adds one, and in the smallest window no page's name is cut
    off in any language, with large text too."""
    t.start()
    t.do('key/secondary-,', wait={'settings_open': True}, settings_page='general')
    pages = ['general', 'themes', 'outputs', 'stage', 'library', 'remote', *(['listener'] if sys.platform == 'darwin' else [])]
    row = {page: f'click/left/100/{84 + 39 * n}' for n, page in enumerate(pages)}
    t.do('window/settings', 'resize/960/680')
    for page in reversed(pages):
        t.do(row[page], settings_page=page)
    t.do(row['outputs'], 'resize/960/680', settings_page='outputs', outputs=1)
    t.do('click/left/875/83', outputs=2)
    # The theme editor's tabs are one Tab stop; the arrows, Home and End go from one to another, Enter opens it.
    t.do(row['themes'], 'resize/960/680', settings_page='themes', settings_tab=None)
    t.do(FIRST_THEME, settings_tab=0)
    t.do(THEME_TABS[1], settings_tab=1)
    for keys, tab in (('right right enter', 3), ('end enter', 4), ('right enter', 0), ('left enter', 4), ('home enter', 0),
                      ('right right tab enter', 0)):
        t.do(f'key/{keys}', settings_tab=tab)
        t.do('key/escape')
    # So are the nine places of the words: the arrows go from one to the next, up and down by a row.
    place = lambda: [query(t.app.library, f"SELECT json_extract(data, '$.{key}') FROM themes WHERE id = 1") for key in ('position', 'align')]
    t.do(THEME_TABS[1], 'key/tab', 'key/up', settings_tab=1)
    t.eventually(lambda: place() == ['Top', 'Center'], f'Up did not move the words to the top: {place()}')
    t.do('key/right')
    t.eventually(lambda: place() == ['Top', 'Right'], f'Right did not move the words to the right: {place()}')
    t.do('key/down')
    t.eventually(lambda: place() == ['Middle', 'Right'], f'Down did not move the words down: {place()}')
    t.do(ALL_THEMES, settings_page='themes', settings_tab=None)
    for text_size in ('normal', 'large'):
        for language in ('en', 'fil', 'es', 'pt-BR', 'ko', 'id'):
            t.step = f'{language}, {text_size} text'
            t.do(f'general/text_size/{text_size}', f'general/language/{language}', 'resize/820/560', settings_names_over=0)
            t.do(row['themes'], settings_page='themes')
            t.do(row['outputs'], settings_page='outputs')
    t.do('key/secondary-w', wait={'settings_open': False}, settings_page=None)


def s_output_list(t: Run) -> None:
    """A double click on *Add output* adds one, switched off, and on *Remove* removes one, which Undo brings back; one that
    is showing is asked about first, and shows again after Undo. *Rename output* stays open on Enter without a name."""
    app = t.start('window')

    def names() -> list[str]:
        return [output['name'] for output in saved()]

    def saved() -> list[dict]:
        return json.loads(query(app.library, "SELECT value FROM settings WHERE key = 'outputs'"))

    t.do('key/secondary-,', wait={'settings_open': True}, settings_page='general')
    t.do('window/settings', 'resize/960/680', 'click/left/100/162', settings_page='outputs', outputs=1)
    t.do('double_click/875/83', outputs=2)
    t.do('click/left/875/83', outputs=3)
    first, *_ = names()
    t.do('double_click/908/254', outputs=2)
    t.check(names() == [first, 'Output 3'], f'after a double click on Remove the outputs are {names()}')
    rename = 'click/left/877/254'
    t.do(rename, 'key/secondary-a', 'key/backspace', 'key/enter', settings_dialog=True)
    t.check(names() == [first, 'Output 3'], f'after an empty name the outputs are {names()}')
    t.do('type/Lobby', 'key/enter', settings_dialog=False)
    time.sleep(0.5)  # a dialog fading out still takes the clicks
    t.do(rename, 'key/secondary-a', 'type/Hall', 'key/shift-enter', settings_dialog=False)
    t.check(names() == [first, 'Hall'], f'after the renames the outputs are {names()}')
    t.check([output['enabled'] for output in saved()] == [True, False], f'a new output is not off: {saved()}')
    t.step = 'remove one that is showing'
    remove, undo = 'click/left/908/254', 'click/left/593/598'
    t.do('click/left/290/254', 'output', wait={'outputs_open': 2})
    t.do(remove, settings_dialog=True, outputs=2)
    t.do('key/enter', 'quiet/500', settings_dialog=False, outputs=2, outputs_open=2)
    t.do(remove, *DO_IT, wait={'outputs_open': 1}, outputs=1)
    time.sleep(0.5)
    t.do(undo, wait={'outputs_open': 2}, outputs=2)
    t.check(names() == [first, 'Hall'], f'after Undo the outputs are {names()}')


def s_theme_editor(t: Run) -> None:
    """Settings' Themes page opens a theme by click and by key, and goes back; a new theme opens at once, a deleted one
    leaves every theme; the window's own keys work after each step."""
    themes = 'click/left/100/123'
    app = t.start()

    def names() -> list[str]:
        with contextlib.closing(sqlite3.connect(app.library)) as db:
            return [name for name, in db.execute('SELECT name FROM themes ORDER BY id')]

    before = names()
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', themes, settings_page='themes', settings_tab=None)
    t.do(FIRST_THEME, settings_tab=0)
    t.do(ALL_THEMES, settings_page='themes', settings_tab=None)
    t.do('click/left/300/201', settings_tab=0)  # the theme's name, under its picture
    t.do(ALL_THEMES, settings_tab=None)
    # Tab from the page goes to the first theme, Enter opens it.
    t.do('key/tab', 'key/enter', settings_tab=0)
    t.do(ALL_THEMES, settings_tab=None)
    t.do(f'click/left/{at_right(878)}/28', 'key/down', 'key/enter', settings_tab=0)
    t.check(names() == [*before, 'New theme'], f'the themes are {names()}')
    # A name longer than the window leaves the buttons after it where they are.
    long = 'W' * 60  # the longest the app keeps
    t.do(f'click/left/{at_right(868)}/28', 'key/secondary-a', f'type/{long}', 'key/enter')
    t.check(names() == [*before, long], f'after the rename the themes are {names()}')
    # The second press of a double click neither goes to the system, which would zoom the window, nor closes the dialog.
    rename, duplicate, delete = map(at_right, (868, 900, 932))
    for y in (28, 38):
        t.do(f'double_click/{rename}/{y}', settings_dialog=True, press_left=False)
        t.do('key/escape', settings_dialog=False)
        time.sleep(0.5)  # a dialog fading out still takes the clicks
    # Over an open dialog the bar still zooms the window.
    t.do(f'click/left/{rename}/28', settings_dialog=True)
    t.do('double_click/500/28', settings_dialog=True, press_left=True)
    t.do('key/escape', settings_dialog=False)
    time.sleep(0.5)
    undo = 'click/left/593/598'
    t.do(f'click/left/{rename}/28', 'key/secondary-a', 'type/Short', 'key/enter', settings_dialog=False)
    time.sleep(0.5)
    t.do(f'click/left/{delete}/28', settings_page='themes', settings_tab=None, settings_dialog=False)
    t.check(names() == before, f'after the delete the themes are {names()}')
    t.do('resize/960/680')  # the notice slides in as the window is drawn, which a covered one is only then
    time.sleep(0.5)
    t.do('resize/960/680', undo)
    t.check(names() == [*before, 'Short'], f'after Undo the themes are {names()}')
    t.do('double_click/360/310', settings_tab=0)
    t.do(f'double_click/{delete}/28', 'key/escape', settings_tab=None)
    t.check(names() == before, f'after a double click on Delete the themes are {names()}')
    # A double click on Duplicate makes one copy, and Enter on it one more.
    time.sleep(0.5)
    t.do(FIRST_THEME, settings_tab=0)
    t.do(f'double_click/{duplicate}/28', settings_tab=0)
    copies = [f'{before[0]} copy', f'{before[0]} copy copy']
    t.check(names() == [*before, copies[0]], f'after a double click on Duplicate the themes are {names()}')
    t.do('key/shift-tab', 'key/shift-tab', 'key/enter', settings_tab=0)
    t.check(names() == [*before, *copies], f'after Enter on Duplicate the themes are {names()}')
    # Without a name Enter leaves the dialog open, and then takes the one typed.
    t.do(f'click/left/{rename}/28', 'key/secondary-a', 'key/backspace', 'key/enter', settings_dialog=True)
    t.check(names() == [*before, *copies], f'after an empty name the themes are {names()}')
    t.do('type/Named', 'key/shift-enter', settings_dialog=False)
    t.check(names() == [*before, copies[0], 'Named'], f'after the rename the themes are {names()}')
    t.do('key/secondary-,', 'quiet/300', settings_page='general', windows=2)
    t.do('key/secondary-w', wait={'settings_open': False})


def s_settings_fit(t: Run) -> None:
    """In the smallest window with large text, in every language, on each page and each tab of the theme editor: a
    slider has a track to aim at, no control lies over its name, and nothing is past the edge of its card."""
    t.expected_log = ['QA Photo.png']  # a missing file has the longest name
    app = t.start('away_photo,overlay,remote,words')
    app.stop()
    edit_song_theme(app, outline={'color': 0, 'width': 4})
    app.launch()
    t.do('key/secondary-,', wait={'settings_open': True}, settings_page='general')
    pages = ['general', 'themes', 'outputs', 'stage', 'library', 'remote', *(['listener'] if sys.platform == 'darwin' else [])]
    row = {page: f'click/left/100/{84 + 39 * n}' for n, page in enumerate(pages)}
    # A look of one's own, from the fold at the end of the page, then two more outputs: only those have a bin.
    to_end = 'scroll/600/400/3000'
    t.do('window/settings', 'resize/960/680', row['outputs'], 'resize/960/680', to_end, 'click/left/390/653', to_end)
    t.do('click/left/872/419', 'key/down', 'key/enter', 'scroll/600/400/-3000')
    t.do('click/left/875/83', outputs=2)
    t.do('click/left/875/83', outputs=3)
    wrong = []

    def fits(where: str) -> None:
        for size, languages in (('large', ('en', 'fil', 'es', 'pt-BR', 'ko', 'id')), ('normal', ('en',)), ('small', ('en',))):
            for language in languages:
                t.do(f'general/text_size/{size}', f'general/language/{language}', 'resize/820/560')
                state = t.do('resize/820/560')  # what the draw before it measured
                track, name, card = (state[f'settings_{key}'] for key in ('track', 'label_over', 'card_over'))
                if (track is not None and track < 72) or name or card:
                    wrong.append(f'{where}, {language}, {size}: track {track}, over a name {name}, past a card {card}')

    normal = ('general/text_size/normal', 'general/language/en', 'resize/960/680')  # the names of the pages grow with the text
    for page in pages[2:]:
        t.do(*normal, row[page], settings_page=page)
        fits(page)
    t.do(*normal, row['themes'], 'resize/960/680', FIRST_THEME, settings_page='themes', settings_tab=0)
    for tab, click in enumerate(THEME_TABS):
        t.do(click, settings_tab=tab)
        fits(f'theme tab {tab}')
        t.do('resize/960/680')
    t.check(not wrong, '; '.join(wrong))


def s_screen_reader(t: Run) -> None:
    """With something reading the windows, every tab, editor, dialog and Settings page draws: a debug build stops at two
    elements of one id, which a screen reader would hear as one."""
    if sys.platform != 'darwin':
        return
    app = t.start('service,bible,display,words')

    def read(window: str) -> None:
        ask = (f'tell application "System Events" to get role of every UI element of (first window whose name is '
               f'"{TITLES[window]}") of (first process whose unix id is {app.pid})')
        asked = subprocess.run(['osascript', '-e', ask], capture_output=True, text=True)
        t.check(asked.returncode == 0, f'the {window} window can not be read: {asked.stderr.strip()}')

    t.do('resize/1280/800', 'output', wait={'outputs_open': 1})
    read('operator')
    for tab in ('key/secondary-1', 'key/secondary-2', 'action/operator::ShowMedia', 'key/secondary-3'):
        t.do(tab, 'resize/1280/800', 'resize/980/600')
    t.do('song/Amazing Grace', 'next', 'item/1', 'next', 'clear', 'clear')
    t.do('edit/1', 'resize/1280/800', 'resize/980/600', 'key/escape')
    for dialog in ('key/secondary-k', 'key/secondary-j', 'key/secondary-t', 'key/secondary-p', 'action/operator::ShowShortcuts',
                   'action/operator::ConnectDevices'):
        t.do(dialog, 'resize/1280/800', 'resize/980/600', 'key/escape', 'quiet/500')
    t.do('key/secondary-,', wait={'settings_open': True}, settings_page='general')
    read('settings')
    pages = ['general', 'themes', 'outputs', 'stage', 'library', 'remote', 'listener']
    row = {page: f'click/left/100/{84 + 39 * n}' for n, page in enumerate(pages)}
    t.do('window/settings', 'resize/960/680', row['outputs'], settings_page='outputs')
    t.do('click/left/875/83', outputs=2)
    t.do('click/left/875/83', outputs=3)
    for page in pages:
        t.do(row[page], 'resize/820/560', 'scroll/600/400/3000', 'resize/960/680', settings_page=page)
    t.do(row['themes'], 'resize/960/680', FIRST_THEME, settings_tab=0)
    for tab, click in enumerate(THEME_TABS):
        t.do(click, 'resize/820/560', 'resize/960/680', settings_tab=tab)


def s_duplicate_songs(t: Run) -> None:
    """Duplicate songs in the smallest window with large text, in every language: Merge… asks in a dialog, where
    Enter alone is *Cancel* and gives the keys back to the button."""
    app = t.start('songs')
    folder = app.dir / 'seed' / 'duplicates'
    folder.mkdir(parents=True, exist_ok=True)
    for title in ('Be Thou My Vision', 'Be Thou my Vision!'):
        (folder / f'{title}.txt').write_text(
            f'{title}\n\nVerse 1\nBe Thou my vision, O Lord of my heart\nNaught be all else to me, save that Thou art\n\n'
            'Verse 2\nThou my best thought, by day or by night\nWaking or sleeping, Thy presence my light\n', encoding='utf-8')
    count = len(SONGS) + 2
    t.do(f'import/{folder}', wait={'songs': count})
    t.do('key/secondary-,', wait={'settings_open': True}, settings_page='general')
    t.do('window/settings', 'resize/960/680', 'click/left/100/240', settings_page='library')
    for language in ('fil', 'es', 'pt-BR', 'ko', 'id', 'en'):
        t.step = language
        t.do('general/text_size/normal', 'general/language/en', 'resize/970/680', 'resize/960/680')
        t.do('click/left/900/320')
        time.sleep(0.5)  # the songs are read off the window's thread
        t.do('general/text_size/large', f'general/language/{language}', 'resize/820/560', settings_dialog=True)
        # The first Esc is the question's, as Enter is after it: the list of duplicates is a dialog too.
        t.do(*['key/tab'] * 6, 'key/enter', 'key/escape', 'quiet/500', settings_dialog=True)
        t.do('key/enter', 'quiet/500', 'key/enter', 'quiet/500', settings_dialog=True, songs=count)
        if language != 'en':
            t.do('key/escape', settings_dialog=False)
            time.sleep(0.5)  # a dialog fading out still takes the clicks
    t.do('key/enter', 'quiet/500', *DO_IT, wait={'songs': count - 1})


def s_palette(t: Run) -> None:
    """⌘K finds a song by typed text and cues it; nothing goes live by itself."""
    t.start('songs')
    # Nothing to go back to yet: Enter by habit takes no action, also in a box emptied again.
    t.do('key/secondary-k', 'key/enter', 'type/bla', 'key/backspace', 'key/backspace', 'key/backspace', 'key/enter', black=False, cleared=False, outputs_open=0)
    t.do('key/escape')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.do('key/secondary-k', 'type/doxo', item_title='Amazing Grace')
    t.do('key/enter', item_title='Doxology', cue_ix=0, live_ix=None, text=VERSE[0])
    t.do('next', live_ix=0, text=DOXOLOGY)
    t.do('key/secondary-k', 'type/black', 'key/enter', black=True)
    t.do('key/secondary-k', 'type/zzz', 'key/escape', 'key/escape', 'type/.', black=False)


def s_message(t: Run) -> None:
    """An audience message is typed, shown over the slide and hidden."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', text=VERSE[0], message=None)
    t.do('key/secondary-j', 'type/Car AB 123 is blocking the gate', message=None)
    t.do('key/enter', message='Car AB 123 is blocking the gate', text=VERSE[0])
    t.do('next', message='Car AB 123 is blocking the gate', text=VERSE[1])
    t.do('message/hide', message=None, text=VERSE[1])
    if sys.platform == 'darwin':  # the title bar's menus are elsewhere on the others
        time.sleep(0.5)  # a dialog fading out still takes the clicks
        t.do('resize/1440/900', 'click/left/804/37')
        t.do('double_click/844/273', dialog=True, press_left=False)  # *Message…*


def s_dialog_double_click(t: Run) -> None:
    """*New header* stays open on Enter without a name. A double click on its *Add* adds one header and shows no slide
    behind it, and one on a saved message's bin deletes that message only. One on a question's
    *Cancel* doesn't answer the question under it."""
    app = t.start('songs,bible,service')
    t.do('reduce_motion/on', 'resize/1280/800', 'song/Doxology', 'key/secondary-3', live_ix=None)
    headers = lambda: [row['title'] for row in service_rows(app) if row['kind'] == 'header']
    before = headers()
    t.do('click/left/254/106', 'key/up', 'key/enter', dialog=True)
    t.do('key/enter', dialog=True)
    t.check(headers() == before, f'after an empty name the headers are {headers()}')
    t.do('type/Closing', f'double_click/{704 if sys.platform == "win32" else 790}/199', dialog=False, live_ix=None)
    t.check(sorted(headers()) == sorted([*before, 'Closing']), f'after a double click on Add the headers are {headers()}')
    t.do('key/secondary-j', dialog=True)
    t.do('double_click/846/248', dialog=True)
    saved = json.loads(query(app.library, "SELECT value FROM settings WHERE key = 'messages'"))
    t.check([message['name'] for message in saved] == ['Car lights'], f'after a double click on a bin the messages are {saved}')
    # A saved message by the keys: its row is after the field, Enter takes it and goes to what it lacks.
    t.do('key/escape', 'key/secondary-j', 'key/tab', 'key/enter', 'quiet/300', 'type/AB 123', 'key/enter', message='The car with licence plate AB 123 has its lights on')
    t.do('message/hide', message=None)
    # The *Cancel* of a question over another: both have it in one place.
    cancel = '797/218' if sys.platform == 'win32' else '717/216'
    ask = ['delete_song/Doxology', 'delete_song/Lantern Road']
    t.do(*ask, f'double_click/{cancel}', dialog=True, songs=4)
    t.do('key/escape', dialog=False)
    t.do('reduce_motion/off', *ask, dialog=True)
    time.sleep(0.5)
    t.do(f'click/left/{cancel}')  # it fades out, and the one under it takes clicks already
    time.sleep(0.05)
    t.do(f'second_click/{cancel}', dialog=True, songs=4)
    time.sleep(0.5)
    t.do('key/escape', dialog=False, songs=4)  # the one under it: the other was closed by the first click


def s_output_lock(t: Run) -> None:
    """The lock holds the slide against every slide command; Black still works; unlocking frees it."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', live_ix=0, locked=False)
    t.do('lock', locked=True)
    t.do('next', 'last', 'clear', 'type/2', live_ix=0, text=VERSE[0], cleared=False)
    t.do('black', black=True, locked=True)
    t.do('black', black=False)
    t.do('key/secondary-l', locked=False)
    t.do('next', live_ix=1, text=VERSE[1])


def s_audio_lock(t: Run) -> None:
    """The lock holds the background audio's place against its slider, which moves it again once unlocked. Moved back
    after its end, the audio waits there for Play, and its slide chosen again starts it over."""
    t.start('songs')
    names = {1: ('Quiet', 'quiet.wav', 60), 2: ('Short', 'short.wav', 6)}
    import_service(t, 'Quiet', [{'kind': 'media', 'ids': [n], 'name': name} for n, (name, _, _) in names.items()],
                   files={file: silence(secs) for _, file, secs in names.values()},
                   media=[{'id': n, 'name': name, 'kind': 'audio', 'file': file} for n, (name, file, _) in names.items()])
    t.do('item/1', 'next', wait={'audio_playing': True})
    # The line with the time left, which comes once the length is known, moves the slider.
    t.eventually(lambda: t.app.state()['media_times'], 'the audio has no length')

    def click_middle() -> int:
        x, y = t.do('quiet/300')['audio_slider']
        return t.do(f'click/left/{x}/{y}', 'quiet/600', audio_playing=True)['audio_at']

    t.do('lock', locked=True)
    at = click_middle()
    t.check(at < 20, f'the lock let the audio jump to {at} s')
    t.do('lock', locked=False)
    at = click_middle()
    t.check(25 <= at < 40, f'the slider left the audio at {at} s')
    # Enter on the slides chooses the one that is up already: it plays on.
    t.reach('slides')
    t.do('key/enter', 'quiet/600', live_ix=0, audio_playing=True)
    at = t.app.state()['audio_at']
    t.check(at >= 25, f'Enter on the slides started the audio over: at {at} s')
    x, y = t.app.state()['audio_slider']
    t.do('item/2', 'next', live_item=2, wait={'audio': 'Short', 'audio_playing': True})
    t.app.wait({'audio_playing': False}, 12)
    t.do(f'click/left/{x}/{y}', 'quiet/600', audio_playing=False, audio_at=3)
    t.reach('slides')
    t.do('key/enter', live_ix=0, wait={'audio_playing': True})
    at = t.app.state()['audio_at']
    t.check(at < 3, f'its slide chosen again left the audio at {at} s')


def s_library_panel(t: Run) -> None:
    """*All* over the songs lists every tag's again, *Search* under the service opens the palette, and the audio that
    plays keeps its controls in the panel on every tab."""
    app = t.start('songs,service')
    tagged = openlyrics('Risen', '[Verse 1]\nHe is risen').replace('</titles>', '</titles><themes><theme>Easter</theme></themes>')
    (app.dir / 'seed' / 'Risen.xml').write_text(tagged, encoding='utf-8')
    t.do(f'import/{app.dir / "seed" / "Risen.xml"}', wait={'songs': 5})
    # The chips under the search: All, then the one tag.
    t.do('key/secondary-1', 'key/escape', 'click/left/105/152', wait={'songs': 1})
    t.do('click/left/48/152', wait={'songs': 5}, item_title='')
    t.do('key/secondary-3', 'click/left/100/755', 'type/Doxology', 'key/enter', item_title='Doxology', live_ix=None)
    import_service(t, 'Quiet', [{'kind': 'media', 'ids': [1], 'name': 'Quiet'}], files={'quiet.wav': silence(60)},
                   media=[{'id': 1, 'name': 'Quiet', 'kind': 'audio', 'file': 'quiet.wav'}])
    t.do('item/1', 'next', wait={'audio_playing': True})
    tabs = {'songs': 'key/secondary-1', 'bible': 'key/secondary-2', 'service': 'key/secondary-3', 'media': 'action/operator::ShowMedia'}
    if sys.platform == 'darwin':
        tabs['listen'] = 'action/operator::ShowListener'
    for tab, opens in tabs.items():
        x, y = t.do(opens, 'quiet/300', audio_playing=True, tab=tab)['audio_slider']
        t.check(x < 306 and y > 700, f'{tab} has the audio at {x}, {y}')


def s_editor_keys(t: Run) -> None:
    """Whatever is clicked in an open editor, or beside it in the library and the title bar, letters, digits, `.` and the
    arrows typed next never reach the slides; after a click on the slides they do."""
    t.start('service,window')
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', 'next', live_ix=0)

    def typed(*lines: str) -> None:
        t.do(*lines, 'type/.2', 'key/right', live_ix=0, black=False)

    def everywhere() -> None:
        for y in range(90, 790, 80):
            for x in range(350, 930, 140):
                if y > 130 or x < 600:  # not Cancel and Save
                    typed(f'click/left/{x}/{y}')
                    # Esc: out of a menu, else the question about what was typed, which another keeps editing from.
                    if t.do('key/escape', live_ix=0, cleared=False)['dialog']:
                        t.do('key/escape')

    def beside() -> None:
        # The library's empty part, a row, its header's name, another tab's list, the gap between panels, the title bar.
        for at in ('150/600', '150/257', '80/305', '320/500', '418/36' if sys.platform == 'win32' else '540/36'):
            typed('key/secondary-3', f'click/left/{at}')
        typed('action/operator::ShowListener')
        typed('key/secondary-1', 'key/escape')
        typed('key/secondary-k', 'key/escape')
        t.do('key/secondary-3')

    discard = ['click/left/766/100', *AT_LEFT(1)]
    lyrics, details = 'click/left/372/170', 'click/left/444/170'
    t.do('edit/1', editor='song')
    typed(details)
    everywhere()
    typed(details, 'click/left/400/250', 'key/down', 'key/enter')
    typed(lyrics)
    everywhere()
    beside()
    t.do(*discard, editor=None, live_ix=0)
    t.do('edit/3', editor='item')
    everywhere()
    beside()
    t.do(*discard, editor=None, live_ix=0)
    t.do('edit/1', 'click/left/1098/210', 'type/2', editor='song', live_ix=1)
    t.do('type/.', black=True)


def s_library_fits(t: Run) -> None:
    """In the smallest window with large text, in all six languages, nothing in the library panel lies over anything
    else or past its row: songs with writers, a key, the day they were shown and a tag; planned times beside tags, notes
    and missing items; the audio player; the first buttons of a library without a service."""
    languages = ('en', 'fil', 'es', 'pt-BR', 'ko', 'id')
    app = t.start('window')

    def fits(what: str) -> None:
        t.step = what
        app._poll(lambda s: s['library_over'] == 0, 3, lambda s: f'over by {s["library_over"]} points')

    def speak(language: str) -> None:
        t.do(f'general/language/{language}', 'resize/981/600', 'resize/980/600')

    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('general/text_size/large')
    for language in languages:
        speak(language)
        t.do('key/secondary-3')
        fits(f'{language}: no service yet')
    song = lambda id, title, author, key: {'id': id, 'title': title, 'author': author, 'key': key, 'lyrics': '[Verse 1]\nHoly holy holy'}
    songs = [song(1, 'Holy, Holy, Holy', 'Reginald Heber and John Bacchus Dykes', 'Bbm'), song(2, 'Holy, Holy, Holy', 'Another Writer', 'F#')]
    item = lambda id, title, **more: {'kind': 'song', 'song_id': id, 'title': title, 'planned_minutes': 5, **more}
    items = [{'kind': 'header', 'title': 'Gathering and a call to worship'}, item(1, 'Holy, Holy, Holy', note='Slowly'),
             item(2, 'Holy, Holy, Holy', arrangement='Short'), item(99, 'A song nobody has any more'),
             {'kind': 'media', 'ids': [1], 'name': 'Quiet', 'planned_minutes': 5}, item(1, 'Holy, Holy, Holy')]
    long = 'Quiet piano for the offering and the prayers'
    import_service(t, 'Morning', items, files={'quiet.wav': silence(3700)}, songs=songs,
                   media=[{'id': 1, 'name': long, 'kind': 'audio', 'file': 'quiet.wav'}])
    t.do('output', wait={'outputs_open': 1})
    t.do('general/text_size/normal', 'resize/1280/800', 'general/language/en')
    t.do('item/4', 'next', click_tab(535, 353), wait={'audio_playing': True}, tab='media')
    t.do('general/text_size/large')
    for language in languages:
        speak(language)
        fits(f'{language}: media')
    for language in languages:
        speak(language)
        # The start time's question, whose Save is in the row Enter presses.
        t.do('key/secondary-3', 'item/1', 'next', 'click/left/100/131', wait={'dialog': True}, live_item=1)
        fits(f"{language}: the start time's question")
        t.do('key/enter', wait={'dialog': False})
        fits(f'{language}: a live item')
        t.do('item/4')
        fits(f'{language}: a loaded item')
        t.do('song/Holy, Holy, Holy')
        fits(f'{language}: an item up next')
        t.do('next', 'key/secondary-1')
        fits(f'{language}: a live song')


def s_list_keeps_its_row(t: Run) -> None:
    """The audio player that appears under the service takes room from the list, never the live row's."""
    t.start('window')
    items = [{'kind': 'custom', 'title': f'Slide {n}', 'text': 'Words', 'theme_id': None} for n in range(1, 10)]
    import_service(t, 'Long', [*items, {'kind': 'media', 'ids': [1], 'name': 'Quiet'}, *items], files={'quiet.wav': silence(60)},
                   media=[{'id': 1, 'name': 'Quiet', 'kind': 'audio', 'file': 'quiet.wav'}])
    t.do('output', wait={'outputs_open': 1})
    before = t.do('resize/980/600', 'item/10', item=10)['service_top']
    # A window another app covers draws only as its size changes.
    t.do('next', 'resize/980/601', 'resize/980/600', wait={'audio_playing': True}, live_item=10)
    t.eventually(lambda: t.app.state()['service_top'] > before, 'the list had not made room for the live row')


@alone
def s_typing_in_view(t: Run) -> None:
    """In the smallest window with large text, the line being typed shows with at least five lines of its field: the
    lyrics and a custom slide's text, at their last line and their first. The song's editor opens at its top. In front."""
    t.start('service,window', front=True)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('general/text_size/large', 'resize/980/600')
    long = '[Verse 1]\n' + '\n'.join(f'Line {n} of the song' for n in range(40))
    import_service(t, 'Long', [{'kind': 'song', 'song_id': 7, 'title': 'Long Song'},
                               {'kind': 'custom', 'title': 'Notes', 'text': long, 'theme_id': None}],
                   songs=[{'id': 7, 'title': 'Long Song', 'lyrics': long, 'translation': long}])

    def typing(where: str) -> None:
        for key in ('key/secondary-down', 'key/secondary-up'):
            t.do(key, 'type/x')
            t.step = f'{where}, {key}'
            t.app._poll(lambda s: s['typing_lines'] >= 5, 3, lambda s: f'{s["typing_lines"]} lines show')

    for language in ('en', 'fil'):
        t.do(f'general/language/{language}')
        t.do('edit/1', editor='song')
        time.sleep(0.3)
        t.expect(editor_scrolled=0)
        typing(f'{language}: lyrics')
        t.check(t.app.state()['editor_scrolled'] > 0, 'the form fits: this says nothing')
        t.do('key/secondary-s', editor=None)
        t.do('edit/2', *TO_SLIDE_TEXT, editor='item')
        typing(f"{language}: a custom slide's text")
        t.do('key/secondary-s', editor=None)


def s_item_notes(t: Run) -> None:
    """An item's note: the operator sees the loaded item's, and the next one's only once Next
    loads that item. It never reaches the output or the stage."""
    app = t.start('window,remote')
    slides = lambda title, text, note='': {'kind': 'custom', 'title': title, 'text': text, 'theme_id': None, 'note': note}
    items = [slides('One', 'First\n\nLast', 'Wait for the choir'), slides('Two', 'Second', 'Pastor prays first'), slides('Three', 'Third')]
    import_service(t, 'Notes', items)
    # Nothing is loaded: Next loads the first item.
    t.do('output', wait={'outputs_open': 1}, note=None, next_note='Wait for the choir')
    seen = []
    with phone_stream(remote_address(t)) as signed_in:
        stream = events(signed_in)
        t.do('item/1', 'next', live_ix=0, note='Wait for the choir', next_note=None)
        t.do('next', live_ix=1, text='Last', note='Wait for the choir', next_note='Pastor prays first')
        until(t, stream, 'stage', lambda s: seen.append(json.dumps(s)) or 'Last' in seen[-1])
    t.check(not any('choir' in s or 'prays' in s for s in seen), f'a note reached the stage: {seen}')
    t.expect(output_texts=['Last'])
    t.do('clear', cleared=True, next_note=None)
    t.do('next', cleared=False, next_note='Pastor prays first')
    t.do('next', item=2, live_item=1, text='Last', note='Pastor prays first', next_note=None)
    t.do('next', live_item=2, note='Pastor prays first', next_note=None)
    t.do('next', item=3, note=None, next_note=None)
    # A note from the row's menu (Load, Edit, Replace with…, Note…) while the item's editor is open outlives its save.
    t.do('item/1', 'edit/1', 'key/secondary-3', 'key/shift-f10', *['key/down'] * 4, 'key/enter', 'key/secondary-a', 'type/Two choirs', 'key/enter')
    t.do('key/secondary-s', editor=None, note='Two choirs')


def s_window_look(t: Run) -> None:
    """Settings → General: the background, tone, blur and appearance of the app's own windows show at once, survive a
    restart, and leave the output as it was."""
    app = t.start('songs,window')
    app.wait({'window_settled': True})
    t.expect(window_background='indigo', window_tone='soft', window_blur=80, window_dark=True)
    t.do('output', wait={'outputs_open': 1})
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.do('general/tone/muted', allow_bad=True, bad=1, window_tone='soft')  # Settings isn't open
    t.do('key/secondary-,', wait={'settings_open': True})
    washes = set()
    for row, value, field, shown in (('backdrop', 'mist', 'window_background', 'mist'), ('tone', 'neutral', 'window_tone', 'neutral'),
                                     ('blur', '30', 'window_blur', 30), ('appearance', 'light', 'window_dark', False)):
        state = t.do(f'general/{row}/{value}', wait={field: shown, 'window_settled': True})
        t.check(0 < state['window_wash'] <= 1, f'{row}: the wash is {state["window_wash"]}')
        washes.add(state['window_wash'])
    t.check(len(washes) > 2, f'the wash is not worked out anew: {washes}')
    t.do('general/backdrop/sunset', allow_bad=True, bad=2, window_background='mist')
    chosen = dict(window_background='mist', window_tone='neutral', window_blur=30, window_dark=False)
    # Faster than pictures are made: the last one wins. A picture alone draws nothing the audience sees.
    drawn = settled_renders(app, 'output_text')
    t.do(*[f'general/blur/{blur}' for blur in (100, 60, 0, 30)], wait={'window_settled': True}, **chosen)
    state = settled_renders(app, 'output_text')
    t.check(state['output_renders'] == drawn['output_renders'], 'the output drew again for a change of the app\'s own windows')
    wash = state['window_wash']
    t.do('solid/on', wait={'window_wash': 1, 'window_settled': True}, **chosen)
    state = settled_renders(app, 'output_text')
    t.check(state['output_texts'] == drawn['output_texts'], 'the output changed with the system\'s contrast')
    t.do('solid/off', wait={'window_wash': wash, 'window_settled': True}, **chosen)
    app.stop()
    app.launch()
    t.step = 'after a restart'
    app.wait({**chosen, 'window_settled': True, 'window_wash': wash})
    app.stop()
    app.settings(window_background='beach', window_tone='loud', window_blur='900')
    app.launch()
    t.step = 'with values it does not know'
    app.wait(dict(window_background='indigo', window_tone='soft', window_blur=80, window_settled=True))


def s_window_picture(t: Run) -> None:
    """An own picture behind the app's windows is copied into the library, is used at once and after a restart, and
    removing it goes back to Indigo; a file that is no picture says so."""
    app = t.start('songs')
    hills, field, broken = (app.dir / name for name in ('Hills.png', 'Field.png', 'Broken.png'))
    hills.write_bytes(png(2400, 1350, (90, 140, 60)))
    field.write_bytes(png(600, 900, (230, 230, 210)))
    broken.write_text('not a picture')
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do(f'general/add/{hills}', wait={'window_pictures': ['Hills'], 'window_background': 'own:1', 'window_settled': True})
    t.do(f'general/add/{field}', wait={'window_pictures': ['Hills', 'Field'], 'window_background': 'own:2', 'window_settled': True})
    t.check(hills.read_bytes() == png(2400, 1350, (90, 140, 60)), 'the file itself was changed')
    size = query(app.library, 'SELECT max(length(picture)) FROM window_pictures')
    t.check(size < 200_000, f'the library keeps {size} bytes of it')
    t.check(not any(app.dir.glob('media/*Hills*')), 'it went to the Media tab')
    t.expected_log = ["isn't a picture Worship Badi can read"]
    t.do(f'general/add/{broken}', window_background='own:2')
    # Read for a while: what is chosen meanwhile stays, and closing Settings doesn't lose it.
    large = app.dir / 'Large.png'
    large.write_bytes(png(6000, 4000, (60, 90, 140)))
    t.do(f'general/add/{large}', 'general/backdrop/mist')
    # A slow PC reads it for 10 s in a debug build.
    app.wait({'window_pictures': ['Hills', 'Field', 'Large'], 'window_settled': True}, timeout=30)
    t.expect(window_background='mist')
    t.do('general/remove/Large', wait={'window_pictures': ['Hills', 'Field']})
    t.do('general/backdrop/own:2', wait={'window_background': 'own:2'})
    t.do(f'general/add/{large}', 'window/settings', 'key/secondary-w', wait={'settings_open': False})
    app.wait({'window_pictures': ['Hills', 'Field', 'Large'], 'window_background': 'own:4', 'window_settled': True}, timeout=30)
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('general/remove/Large', wait={'window_pictures': ['Hills', 'Field']}, window_background='indigo')
    t.do('general/backdrop/own:2', wait={'window_background': 'own:2', 'window_settled': True})
    large.unlink()
    for file in (hills, field, broken):
        file.unlink()
    app.stop()
    app.launch()
    t.step = 'after a restart, its file gone'
    app.wait({'window_background': 'own:2', 'window_pictures': ['Hills', 'Field'], 'window_settled': True})
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('general/remove/Hills', wait={'window_settled': True}, window_background='own:2', window_pictures=['Field'])
    t.do('general/remove/Field', wait={'window_settled': True}, window_background='indigo', window_pictures=[])
    t.check(query(app.library, 'SELECT count(*) FROM window_pictures') == 0, 'the library still has it')


@alone
def s_title_bar(t: Run) -> None:
    """The title bar holds the library's tabs; in the smallest window every control fits in all six languages, with
    large text and with an audience message, and so does the right panel. The slide header has its words at the
    usual size and icons alone in the smallest window, right after it got smaller too."""
    app = t.start('service,window', front=True)
    widths = app.state()['font_widths']
    t.check(widths[0] == widths[1] and len(set(widths)) == 4, f'the interface font has not four weights: {widths}')
    t.do('resize/1440/900', click_tab(250, 158), tab='bible')
    t.do(click_tab(160, 67), tab='songs')
    t.do('output', wait={'outputs_open': 1})
    # A desktop may have fitted the window to its screen again as the output opened.
    t.do('resize/1440/900', 'item/1', wait={'slide_header_words': True})
    t.do('resize/980/600')
    time.sleep(QUIET_S)
    t.do('', slide_header_words=False)
    t.do('item/1', 'next', 'key/secondary-j', 'type/Will the owner of a blue car please come to the desk', 'key/enter',
         'key/secondary-shift-t', text=VERSE[0], sermon_timer='running')
    t.do('key/secondary-,', wait={'settings_open': True})
    for text_size in ('small', 'normal', 'large'):
        for language in ('en', 'fil', 'es', 'pt-BR', 'ko', 'id'):
            t.do(f'general/text_size/{text_size}', f'general/language/{language}')
            for size in ('980/600', '1100/700', '1440/900'):
                # A covered window draws no frame of its own: a new size does.
                t.do(f'resize/{size}')
                t.step = f'{language}, {text_size} text, {size}'
                app._poll(lambda s: s['title_bar_over'] == 0 and s['right_panel_over'] == 0, 3,
                          lambda s: f'over by {s["title_bar_over"]} and {s["right_panel_over"]} points')
    # Without a message, and with *Clear* on.
    t.do('message/hide', message=None)
    t.do('clear', cleared=True)
    for language in ('en', 'fil', 'es', 'pt-BR', 'ko', 'id'):
        t.do(f'general/language/{language}', 'resize/1000/620', 'resize/980/600')
        t.step = f'{language}, large text, no message'
        app._poll(lambda s: s['title_bar_over'] == 0 and s['right_panel_over'] == 0, 3,
                  lambda s: f'over by {s["title_bar_over"]} and {s["right_panel_over"]} points')


def s_screen_status(t: Run) -> None:
    """The right panel says in words what the audience sees."""
    t.start('service,window,logo')
    t.expect(status='Not projecting')
    t.do('output', wait={'outputs_open': 1}, status='Nothing on screen')
    t.do('action/operator::ShowTestPattern', test_pattern=True, status='Test pattern')
    # With no slide to bring back, nothing is "cleared", and Esc and Clear have nothing to do.
    t.do('key/escape', test_pattern=False, cleared=False, status='Nothing on screen')
    t.do('key/escape', 'clear', 'key/shift-escape', cleared=False, status='Nothing on screen · no background')
    t.do('action/operator::ToggleClearBackground', status='Nothing on screen')
    t.do('item/1', 'next', status='On the screen')
    t.do('action/operator::ToggleClearBackground', status='On the screen · no background')
    t.do('clear', status='Words hidden · no background')
    t.do('black', status='Black')
    t.do('black', 'action/operator::ToggleClearBackground', 'clear', status='On the screen')
    t.do('logo', status='Logo')
    t.do('logo', status='On the screen')
    t.do('output', wait={'outputs_open': 0}, status='Not projecting')
    t.do('action/operator::TogglePractice', status='Practice')
    t.do('item/1', 'next', 'black', status='Practice')


def s_next_at_the_edges(t: Run) -> None:
    """With nothing loaded Next loads the first item of the service and shows nothing yet. While the output is locked a
    wide *Locked · Unlock* is in Next's place, and a double click on it doesn't also go to the next slide."""
    t.start('service,window')
    t.do('resize/1280/800', 'next', item=1, live_ix=None, cue_ix=0, text='')
    t.do('click/left/1133/658', live_ix=0, text=VERSE[0])
    t.do('lock', locked=True, status='Not projecting · Locked')
    t.do('double_click/1133/658', locked=False, live_ix=0, text=VERSE[0])
    time.sleep(0.6)
    t.do('click/left/1133/658', live_ix=1, text=VERSE[1])
def s_service_deleted(t: Run) -> None:
    """Deleting the open service opens another one at once, and Undo opens it again as it was, with what is on screen
    still its own."""
    t.start('service')
    import_service(t, 'Gone', [{**custom('One', 'First\n\nLast'), 'note': 'Stand up'}, custom('Two', 'Second')])
    gone = t.app.state()['service_id']
    t.do('item/1', 'next', live_ix=0, live_item=1)
    t.do('key/secondary-3', SERVICE_ACTIONS, 'key/up', 'key/enter', service_items=4, dialog=False, text='First', live_item=None)
    t.do('key/secondary-z', service_id=gone, service_items=2, live_item=1, text='First', note='Stand up')
    t.do('next', 'next', 'next', item=2, text='Second')
    # Back while another service is in use: that one stays open.
    t.do('key/secondary-3', SERVICE_ACTIONS, 'key/up', 'key/enter', service_items=4, dialog=False)
    import_service(t, 'Now', [custom('Three', 'Third')])
    now = t.app.state()['service_id']
    t.do('item/1', 'next', text='Third')
    t.do('key/secondary-z', service_id=now, service_items=1, live_item=1, text='Third')
    t.do('service/Gone', service_id=gone, service_items=2, text='Third')


def s_service_list_keys(t: Run) -> None:
    """With the focus on the service's list ↑ and ↓ select a row and load nothing, Enter loads it, and the other keys
    still move the slides."""
    t.start('service')
    import_service(t, 'Keys', [custom('One', 'First\n\nLast'), custom('Two', 'Second'), custom('Three', 'Third')])
    # From the field that renames the service: "⋯", +, the times, the list.
    t.do('item/1', 'next', 'key/secondary-3', SERVICE_ACTIONS, 'key/down', 'key/enter', *['key/tab'] * 4, item=1, live_ix=0)
    t.do('key/down', 'key/down', item=1, live_ix=0)
    t.do('key/right', item=1, live_ix=1)
    t.do('key/up', 'key/enter', item=2, live_ix=None, text='Last')
    t.do('key/.', black=True)


def s_add_from_row(t: Run) -> None:
    """The button at the end of a song's row adds that song to the service and loads nothing."""
    t.start('songs,service')
    # The third row's: Lantern Road's is under it, and Doxology is loaded.
    t.do('key/secondary-1', 'song/Doxology', 'next', item_title='Doxology', live_ix=0)
    t.do('click/left/225/275', item_title='Doxology', service_items=5, live_ix=0, live_item=None)


def s_item_options(t: Run) -> None:
    """What goes for an item in this service only: a passage has its notes there, a song its choices too, and nothing on
    the screen or in the library changes."""
    t.start('service,bible')
    passage = {'kind': 'passage', 'bible_id': 1, 'book': 43, 'chapter': 3, 'verse_start': 16, 'verse_end': 17, 'label': 'John 3:16'}
    import_service(t, 'Options', [passage, custom('Two', 'Second')])
    t.do('item/2', 'next', 'item/1', live_ix=None, text='Second')
    t.do(*ITEM_OPTIONS[:-2], 'key/enter', 'type/Read slowly', editor='item', dialog=False)
    t.do('key/escape', dialog=True)
    t.do('key/enter', editor=None, dialog=False, item=1, note='Read slowly', text='Second')
    t.do('service/QA Service', 'item/1', 'next', text=VERSE[0], live_ix=0)
    # Lines per slide, two fields before the notes: 1.
    t.do(*ITEM_OPTIONS, 'key/shift-tab', 'key/enter', 'key/down', 'key/down', 'key/down', 'key/enter', editor='item', slides=3)
    t.do('key/secondary-s', editor=None, slides=6, live_ix=0)
    t.do('song/Amazing Grace', slides=3)


def s_practice(t: Run) -> None:
    """Practice mode: nothing opens an output in it, and ⇧⌘O ends it with an output
    that is empty from its first frame, whatever was practised: a slide, a quick text, a message, the overlay, Black,
    the lock, a countdown. Nothing practised counts as used or is offered to resume; phones and screens are told."""
    app = t.start('service,window,overlay,logo,remote')
    toggle = 'action/operator::TogglePractice'
    used = lambda: query(app.library, 'SELECT COUNT(*) FROM song_usage')
    place = lambda: query(app.library, "SELECT value FROM settings WHERE key = 'resume'")
    address = remote_address(t)
    with phone_stream(address) as signed_in:
        stream = events(signed_in)
        until(t, stream, 'stage', lambda s: s['practice'] is False)
        t.do(toggle, practice=True, outputs_open=0)
        until(t, stream, 'stage', lambda s: s['practice'] is True)
        t.do('item/1', 'next', 'next', live_ix=1, live_item=1, text=VERSE[1])
        t.do('overlay', 'action/operator::ToggleClearBackground', 'key/secondary-j', 'type/Practised', 'key/enter',
             'key/secondary-shift-t', overlay=True, hide_background=True, message='Practised', sermon_timer='running')
        t.check(phone(address, {'cmd': 'stage_message', 'text': 'Faster'}) == (200, {'ok': True}), 'no stage message')
        t.app.wait({'stage_message': 'Faster'})
        # The logo over a quick text, black, all of it locked: ⇧⌘O is still the way out.
        t.do('key/secondary-t', 'type/Testing', 'key/enter', 'logo', 'black', 'lock', quick_text=False, logo=True,
             black=True, locked=True)
        clean = dict(practice=False, text='', item=None, item_title='', live_ix=None, live_item=None, cue_ix=None, logo=False,
                     quick_text=False, black=False, cleared=False, locked=False, message=None, overlay=False,
                     hide_background=False, sermon_timer=None, stage_message=None)
        t.do('output', wait={'outputs_open': 1}, output_texts=[''], **clean)
        until(t, stream, 'stage', lambda s: s['practice'] is False)
    t.step = 'nothing recorded'
    time.sleep(1.5)  # past the song use's and the place's own delays
    t.expect(text='', output_texts=[''])
    t.check(used() == 0, f'{used()} song uses were recorded in practice')
    t.check(not place(), f'a practised slide is the place to resume: {place()}')
    t.do('previous', live_ix=None, text='')
    t.do('item/next', 'next', item=1, live_ix=0, text=VERSE[0], output_texts=[VERSE[0]])

    t.do('item/3', 'next', 'next', live_ix=1, text='Please stand')
    t.do(toggle, practice=False, outputs_open=1, text='Please stand')
    t.do('key/escape', practice=False, outputs_open=1, text='Please stand', cleared=False)
    t.do(toggle, 'key/space', 'key/enter', 'quiet/300', practice=False, outputs_open=1, dialog=False, text='Please stand')
    t.do(toggle, *DO_IT, wait={'outputs_open': 0}, practice=True, text='Please stand')
    t.check('"slide":1' in place(), f'the place in the service was lost: {place()}')
    real = place()
    t.do('item/1', 'next', 'next', 'next', live_ix=2, text=VERSE[2])
    t.step = 'killed in practice'
    time.sleep(1.5)
    t.check(place() == real, f'practice changed the place to resume: {place()}')
    kill(app.pid)
    while app.exit_code() is None:
        time.sleep(0.01)
    app.launch()
    t.expect(practice=False, outputs_open=0, text='', item=None)
    # Resumed in practice, the place is offered again when practice ends; ending it there opens no output.
    t.do(toggle, 'action/operator::Resume', practice=True, item=3, cue_ix=1)
    t.do('next', 'next', toggle, outputs_open=0, **clean)
    t.do('action/operator::Resume', item=3, cue_ix=1, live_ix=None, text='', outputs_open=0)
    # Black from before comes back, and a song being written stays open with what was typed.
    t.do('black', toggle, 'black', 'key/secondary-n', 'type/Draft', practice=True, black=False, editor='song')
    t.do(toggle, **{**clean, 'black': True}, editor='song')
    t.do('key/secondary-s', songs=3, item_title='Draft', editor=None)


def s_practice_countdown(t: Run) -> None:
    """A countdown and a sermon timer that ran before practice run on after it, whatever was done to them in it; a
    countdown first shown in practice starts over."""
    app = t.start('window')
    toggle = 'action/operator::TogglePractice'
    countdown = lambda label: {'kind': 'countdown', 'label': label, 'minutes': 5, 'theme_id': None}
    import_service(t, 'Two countdowns', [countdown('Doors'), countdown('Start')])
    left = lambda state: int(state['text'].split(':')[0]) * 60 + int(state['text'].split(':')[1])
    t.do('output', wait={'outputs_open': 1})
    began = time.monotonic()
    t.do('item/1', 'next', 'key/secondary-shift-t', live_item=1, sermon_timer='running')
    t.do(toggle, *DO_IT, wait={'outputs_open': 0}, practice=True)
    t.do('item/2', 'next', 'key/secondary-shift-t', live_item=2, sermon_timer='paused')
    t.step = 'ticking in practice'
    time.sleep(2.5)
    t.do('output', wait={'outputs_open': 1}, practice=False, text='', sermon_timer='running')
    t.step = 'its ticks stopped'
    time.sleep(1.2)
    t.expect(text='', output_texts=[''])
    start = left(t.do('item/2', 'next', live_item=2))
    t.check(start >= 299, f'a countdown practised with went on: {start} s left')
    doors, gone = left(t.do('item/1', 'next', live_item=1)), time.monotonic() - began
    t.check(abs(300 - gone - doors) < 2.5, f'the running countdown has {doors} s left after {gone:.1f} s')


def s_quick_text(t: Run) -> None:
    """A quick text goes up at once over the slide; Next carries on from the slide shown before."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', live_ix=0, quick_text=False)
    # With no words, or only spaces, Enter leaves the dialog open.
    t.do('key/secondary-t', 'key/enter', dialog=True, quick_text=False)
    t.do('type/ ', 'key/enter', dialog=True, quick_text=False)
    t.do('type/Welcome all', quick_text=False, text=VERSE[0])
    t.do('key/enter', quick_text=True, text='Welcome all', live_ix=0, dialog=False)
    for enter in ('key/shift-enter', 'key/secondary-enter'):
        t.do('key/secondary-t', enter, dialog=True, text='Welcome all')
        t.do(f'type/{enter[4:]}', enter, quick_text=True, text=enter[4:], live_ix=0, dialog=False)
        t.do('key/secondary-t', 'type/Welcome all', 'key/enter', text='Welcome all', dialog=False)
    t.do('next', quick_text=False, live_ix=1, text=VERSE[1])
    t.do('key/secondary-t', 'type/Not this', 'key/escape', quick_text=False, text=VERSE[1])


def s_logo(t: Run) -> None:
    """The logo screen goes up and comes down, leaving the slide, or the quick text in its place, as it was."""
    t.start('logo,songs')
    t.do('song/Amazing Grace', 'next', text=VERSE[0], logo=False)
    t.do('logo', logo=True, text='')
    t.do('type/l', logo=False, text=VERSE[0], live_ix=0)
    t.do('key/secondary-t', 'type/Welcome all', 'key/enter', 'logo', logo=True, text='')
    t.do('lock', 'lock', 'logo', logo=False, quick_text=True, text='Welcome all')
    t.do('lock', 'lock', quick_text=True, text='Welcome all')
    t.do('next', quick_text=False, live_ix=1, text=VERSE[1])


def s_import_bible_live(t: Run) -> None:
    """A whole Bible, packed with gzip, imported during a service: the slide on the locked output and an open Settings
    stay, and the Bible is chosen once it is in. Its rights line and a joined verse come with it."""
    app = t.start('songs')
    shown = dict(live_ix=0, text=VERSE[0], locked=True, item_title='Amazing Grace', settings_open=True)
    t.do('song/Amazing Grace', 'next', 'lock', 'action/settings::ShowSettings', wait={'settings_open': True}, bibles=0, **shown)
    t.do(f'import/{full_bible(app)}', wait={'bibles': 1}, bible='Full Bible', bible_copyright='© 2020 Somebody', **shown)
    t.do('lock', 'bible/jn 3:16', 'next', locked=False, text='The sixteenth verse', caption='John 3:16 (Full Bible)')
    t.do('bible/gen 1:18', 'next', live_ix=16, caption='Genesis 1:17–18 (Full Bible)')


def service_rows(app) -> list:
    """The items of the service made last, headers included, as stored."""
    db = sqlite3.connect(app.library)
    try:
        rows = db.execute('SELECT data FROM service_items WHERE service_id = (SELECT MAX(id) FROM services) ORDER BY position')
        return [json.loads(data) for data, in rows]
    finally:
        db.close()


def s_service_from_list(t: Run) -> None:
    """*New service from a list…*: each line is a song, a passage or a header, a guess with the line as its note. Nothing
    is loaded, and the slide on screen and its place stay."""
    app = t.start('songs,bible')
    import_service(t, 'Before', [custom('One', 'First')] * 2)
    t.do('item/1', 'next', live_item=1, live_ix=0, text='First')
    lines = ['1. Amazing Grace', '2) 10:15 Lantern Raod', 'Reading: John 3:16-17 (5 min)', '- John 3:99', 'Prayer', '4. Doxology']
    typed = [step for line in lines for step in (f'type/{line}', 'key/enter')]
    t.do('action/operator::NewServiceFromList', *typed, service_items=2, live_ix=0, text='First')
    t.do('key/secondary-enter', wait={'service_items': 4, 'tab': 'service', 'item': None}, live_ix=0, live_item=None, text='First')
    rows = [(row['kind'], row.get('title') or row.get('label'), row.get('note', '')) for row in service_rows(app)]
    missing = 'Not found in the library'
    t.check(rows == [
        ('song', 'Amazing Grace', ''), ('song', 'Lantern Road', 'From the list: 2) 10:15 Lantern Raod'),
        ('passage', 'John 3:16–17', 'From the list: Reading: John 3:16-17 (5 min)'),
        ('header', 'John 3:99', missing), ('header', 'Prayer', missing), ('song', 'Doxology', '')], f'the service is {rows}')
    t.do('key/enter', 'item/next', item=1, item_title='Amazing Grace', cue_ix=0, live_ix=None, text='First')
    t.do('item/3', item=3, cue_ix=0, text='First')
    t.do('action/operator::NewServiceFromList', 'key/secondary-enter', 'key/escape', service_items=4, item=3)


def s_sermon_notes(t: Run) -> None:
    """A dropped Word file asks once what it is: a sermon opens split into slides, saved only when asked, and the
    passages it names are kept for the service; a song is imported, as every file of several is without a question."""
    app = t.start('songs,bible')
    sentence = 'God so loved the world that he gave his only Son, and whoever believes in him shall live. '
    paragraphs = ['Grace upon grace', (sentence * 5).strip(), 'Read John 3:16, and Rom. 8:28 at home.']
    folder = app.dir / 'seed' / 'office'
    folder.mkdir(parents=True, exist_ok=True)

    def document(name: str, lines: list) -> Path:
        body = ''.join(f'<w:p><w:r><w:t>{line}</w:t></w:r></w:p>' for line in lines)
        with zipfile.ZipFile(folder / name, 'w', zipfile.ZIP_DEFLATED) as z:
            z.writestr('word/document.xml', f'<w:document xmlns:w="w"><w:body>{body}</w:body></w:document>')
        return folder / name

    notes = document('Grace.docx', paragraphs)
    t.do('song/Amazing Grace', 'next', live_ix=0, text=VERSE[0])
    dark = dict(live_ix=0, text=VERSE[0], item_title='Amazing Grace')
    t.do(f'import/{notes}', 'quiet/300', 'key/escape', 'quiet/300', editor=None, songs=len(SONGS), service_items=0, **dark)
    t.do(f'import/{notes}', 'quiet/300', 'key/enter', wait={'editor': 'item'}, songs=len(SONGS), service_items=0, **dark)
    t.do('key/secondary-s', editor=None, service_items=1, **dark)
    saved, = service_rows(app)
    slides = saved['text'].split('\n\n')
    t.check(saved['title'] == 'Grace' and slides[0] == paragraphs[0] and slides[-1] == paragraphs[2] and len(slides) == 4
            and ' '.join(slides[1:3]) == paragraphs[1], f'the notes were saved as {saved}')
    t.do('quiet/300', 'add_passages', service_items=2, **dark)
    t.check([row.get('label') for row in service_rows(app)] == [None, 'John 3:16'], f'the service is {service_rows(app)}')
    # As a song: the button before *Sermon*.
    song = document('Doc Song.docx', ['Doc Song', '', 'First line'])
    t.do(f'import/{song}', 'quiet/300', *AT_LEFT(1), wait={'songs': len(SONGS) + 1}, editor=None, service_items=2, **dark)
    document('Doc Two.docx', ['Doc Two', '', 'Second line'])
    t.do(f'import/{folder}', wait={'songs': len(SONGS) + 3}, editor=None, service_items=2, **dark)
    (folder / 'broken.docx').write_bytes(b'PK\x03\x04 not a zip')
    t.expected_log = ["can't read"]
    t.do(f'import/{folder / "broken.docx"}', 'quiet/300', 'key/enter', 'quiet/300', editor=None, service_items=2, **dark)
    # Words of slides: a presentation's sermon text, two buttons before *Slides as they look*, its song beside it.
    talk = presentation(folder.parent / 'Talk.pptx', 'Grace', 'Peace')
    t.do(f'import/{talk}', 'quiet/300', *AT_LEFT(2), wait={'editor': 'item'}, songs=len(SONGS) + 3, service_items=2, **dark)
    t.do('key/secondary-s', editor=None, service_items=3, **dark)
    t.check(service_rows(app)[-1]['text'] == 'Grace\n\nPeace', f'the slides were read as {service_rows(app)[-1]}')
    t.do(f'import/{talk}', 'quiet/300', *AT_LEFT(1), wait={'songs': len(SONGS) + 4}, editor=None, media_details=[], **dark)


def presentation(path: Path, *slides: str, hidden: tuple = ()) -> Path:
    """A .pptx with a slide for each of these words; `hidden`: the ones, from 1, that don't show."""
    path.parent.mkdir(parents=True, exist_ok=True)
    numbered = list(enumerate(slides, 1))
    with zipfile.ZipFile(path, 'w', zipfile.ZIP_DEFLATED) as z:
        ids = ''.join(f'<p:sldId r:id="r{n}"/>' for n, _ in numbered)
        z.writestr('ppt/presentation.xml', f'<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>')
        rels = ''.join(f'<Relationship Id="r{n}" Target="slides/slide{n}.xml"/>' for n, _ in numbered)
        z.writestr('ppt/_rels/presentation.xml.rels', f'<Relationships>{rels}</Relationships>')
        for n, words in numbered:
            show = ' show="0"' if n in hidden else ''
            z.writestr(f'ppt/slides/slide{n}.xml', f'<p:sld xmlns:p="p" xmlns:a="a"{show}><p:sp><p:txBody><a:p><a:r><a:t>{words}</a:t></a:r>'
                                                   '</a:p></p:txBody></p:sp></p:sld>')
    return path


def old_presentation(path: Path) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(bytes([0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) + bytes(504))
    return path


def media_files(app: App) -> list[str]:
    return sorted(path.name for path in (app.dir / 'media').glob('*')) if (app.dir / 'media').is_dir() else []


# Where the app makes slides, beside its library.
DECKS = 'worship-badi-decks'


def nothing_left(t: Run, *files: str) -> None:
    """These files alone are in Media, and the folder where slides are made is gone."""
    t.check(media_files(t.app) == sorted(files), f'the media folder holds {media_files(t.app)}')
    t.check(not (t.app.dir / DECKS).exists(), 'the folder where slides are made is still there')


# *Cancel* beside the file being added, at the foot of the library panel of a window of 1280×800 with nothing waiting.
STOP_ADDING = 'click/left/238/761'


def s_slides_import(t: Run) -> None:
    """A PowerPoint file dropped alone is asked about: *Slides as they look* puts a PDF of the slides that show in Media,
    and nothing on screen changes. An old one needs no question, from any tab, and more wait their turn; a folder of
    them is songs, and Keynote's are refused."""
    app = t.start('songs')
    seed = app.dir / 'seed'
    dark = dict(live_ix=0, text=VERSE[0], item_title='Amazing Grace', tab='songs')
    t.do('song/Amazing Grace', 'next', 'deck_converter/ok', live_ix=0)
    sunday = presentation(seed / 'Sunday 1.pptx', 'One', 'Two', 'Three', 'Four', hidden=(2,))
    t.do(f'import/{sunday}', wait={'dialog': True}, adding=None, media_details=[])
    t.do('key/escape', 'quiet/300', dialog=False, adding=None, media_details=[], songs=len(SONGS), **dark)
    t.do(f'import/{sunday}', wait={'dialog': True})
    t.do('key/enter', wait={'media_details': ['PDF · 3 pages'], 'adding': None}, dialog=False, songs=len(SONGS), **dark)
    nothing_left(t, 'Sunday 1.pdf')
    # Three at once from the Songs tab, the first held up.
    odp = seed / 'Alpha.odp'
    with zipfile.ZipFile(odp, 'w') as z:
        z.writestr('content.xml', '<office:document-content/>')
    show = presentation(seed / 'Beta.ppsx', 'One')
    t.do('deck_converter/slow', f'import/{old_presentation(seed / "Old.ppt")}', wait={'adding': 'Adding "Old.ppt"…'}, dialog=False, **dark)
    t.do(f'import/{odp}', wait={'adding_waiting': 1}, adding='Adding "Old.ppt"…')
    t.do(f'import/{show}', wait={'adding_waiting': 2}, library_over=0)
    done = ['PDF · 2 pages', 'PDF · 1 page', 'PDF · 2 pages', 'PDF · 3 pages']
    t.do('deck_converter/ok', wait={'media_details': done, 'adding': None}, adding_waiting=0, dialog=False, **dark)
    nothing_left(t, 'Alpha.pdf', 'Beta.pdf', 'Old.pdf', 'Sunday 1.pdf')
    (seed / 'Talk.key').write_bytes(b'PK')
    t.do(f'import/{seed / "Talk.key"}', 'quiet/300', adding=None, media_details=done, dialog=False)
    songs = seed / 'songs of slides'
    presentation(songs / 'Holy.pptx', 'Holy holy holy'), presentation(songs / 'Glory.pptx', 'Glory to God')
    t.do(f'import/{songs}', wait={'songs': len(SONGS) + 2}, media_details=done, dialog=False, **dark)
    if PIXELS:
        t.do(click_tab(535, 353), tab='media')


def s_slides_fail(t: Run) -> None:
    """A PowerPoint file no slides can be made of adds nothing and leaves nothing behind, and the next one is added."""
    app = t.start('songs')
    seed = app.dir / 'seed'
    t.expected_log = ['was told to fail', 'not an old PowerPoint file']
    good, bad = old_presentation(seed / 'Good.ppt'), seed / 'Bad.pps'
    bad.write_bytes(b'not slides')
    t.do('deck_converter/fail', f'import/{good}', 'quiet/500', wait={'adding': None}, media_details=[], dialog=False)
    nothing_left(t)
    t.do('deck_converter/slow', f'import/{bad}', f'import/{good}', wait={'adding': 'Adding "Good.ppt"…'}, media_details=[])
    t.do('deck_converter/ok', wait={'media_details': ['PDF · 2 pages'], 'adding': None})
    nothing_left(t, 'Good.pdf')


def s_slides_no_program(t: Run) -> None:
    """Without PowerPoint or LibreOffice a dialog says so, once for all the files, and *Try again* adds them when one is
    there. While live there is no dialog, whose keys Next needs, and PowerPoint, which could cover the screen, is not
    started."""
    app = t.start('songs,window')
    first, second = (old_presentation(app.dir / 'seed' / name) for name in ('First.ppt', 'Second.ppt'))
    t.do('song/Amazing Grace', 'next', live_ix=0)
    t.do(f'import/{first}', wait={'dialog': True}, adding=None)
    t.do(f'import/{second}', 'quiet/300', dialog=True, adding=None, media_details=[])
    t.do('key/enter', 'quiet/300', dialog=True, media_details=[])
    nothing_left(t)
    t.do('deck_converter/ok', 'key/enter', wait={'media_details': ['PDF · 2 pages'] * 2, 'adding': None}, dialog=False)
    t.do('deck_converter/none', f'import/{first}', wait={'dialog': True})
    t.do('key/escape', 'quiet/300', dialog=False, adding=None, cleared=False, live_ix=0)
    t.do('output', wait={'outputs_open': 1})
    t.do(f'import/{first}', 'quiet/300', wait={'adding': None}, dialog=False)
    t.do('deck_converter/powerpoint', f'import/{first}', 'quiet/300', wait={'adding': None}, dialog=False)
    t.do('next', dialog=False, live_ix=1, text=VERSE[1], media_details=['PDF · 2 pages'] * 2)
    t.do('deck_converter/ok', f'import/{first}', wait={'media_details': ['PDF · 2 pages'] * 3}, live_ix=1, outputs_open=1, dialog=False)
    t.do('output', wait={'outputs_open': 0})
    t.do('deck_converter/powerpoint', f'import/{second}', wait={'media_details': ['PDF · 2 pages'] * 4})
    nothing_left(t, 'First.pdf', 'First-2.pdf', 'Second.pdf', 'Second-2.pdf')


def s_slides_cancel(t: Run) -> None:
    """*Cancel* stops the file being added, which leaves nothing, and the next one goes on."""
    app = t.start('songs')
    t.do('resize/1280/800', 'deck_converter/slow')
    first, second = (old_presentation(app.dir / 'seed' / name) for name in ('First.ppt', 'Second.ppt'))
    t.do(f'import/{first}', wait={'adding': 'Adding "First.ppt"…'}, adding_waiting=0)
    t.do(STOP_ADDING, wait={'adding': None}, media_details=[])
    nothing_left(t)
    t.do(f'import/{first}', wait={'adding': 'Adding "First.ppt"…'})
    t.do('quiet/300')
    t.do(f'import/{second}', wait={'adding_waiting': 1}, adding='Adding "First.ppt"…')
    t.do(STOP_ADDING.replace('761', '741'), wait={'adding': 'Adding "Second.ppt"…'}, adding_waiting=0)
    t.do('deck_converter/ok', wait={'media_details': ['PDF · 2 pages'], 'adding': None})
    nothing_left(t, 'Second.pdf')


def s_slides_quit(t: Run) -> None:
    """Quitting stops the file being added and leaves nothing of it; what a crash left is cleared at the next launch."""
    app = t.start('songs')
    path = old_presentation(app.dir / 'seed' / 'Slow.ppt')
    t.do('deck_converter/slow', f'import/{path}', f'import/{path}', wait={'adding': 'Adding "Slow.ppt"…', 'adding_waiting': 1})
    t.check((app.dir / DECKS).is_dir(), 'the slides are not made beside the library')
    t.step = 'quit while a file is added'
    result = app.stop()
    t.check(result == {'exit_code': 0, 'killed': False, 'log_lines': []}, f'quit ended with {result}')
    nothing_left(t)
    left = app.dir / DECKS / '1-0' / 'work-0'
    left.mkdir(parents=True)
    (left / 'deck.pdf').write_bytes(b'%PDF-')
    app.launch()
    t.expect(adding=None, media_details=[])
    nothing_left(t)


def pages_pdf(count: int) -> bytes:
    """Blank pages, as many as asked."""
    kids = ' '.join(f'{n} 0 R' for n in range(3, 3 + count))
    objects = ['<</Type/Catalog/Pages 2 0 R>>', f'<</Type/Pages/Kids[{kids}]/Count {count}>>',
               *['<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 225]/Resources<<>>>>'] * count]
    out, table = '%PDF-1.4\n', ''
    for n, body in enumerate(objects, 1):
        table += f'{len(out):010} 00000 n \n'
        out += f'{n} 0 obj\n{body}\nendobj\n'
    size = len(objects) + 1
    return f'{out}xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{len(out)}\n%%EOF\n'.encode()


def media_service(t: Run, items: list, **pages: int) -> dict:
    """A service of media items, each given as its files' names and more fields; `pages` of the PDF of each name.
    Returns the paths in the library, by name."""
    ids = {name: n for n, name in enumerate(pages, 1)}
    import_service(t, 'Media', [{'kind': 'media', 'ids': [ids[name] for name in names.split('+')], 'name': names, **more} for names, more in items],
                   files={f'{name}.pdf': pages_pdf(count) for name, count in pages.items()},
                   media=[{'id': ids[name], 'name': name, 'kind': 'pdf', 'file': f'{name}.pdf', 'pages': count} for name, count in pages.items()])
    return {name: str(t.app.dir / 'media' / f'{name}.pdf') for name in pages}


def new_pdf(t: Run, name: str, count: int) -> tuple[Path, str]:
    """A PDF to pick, and its path once it is in Media."""
    path = t.app.dir / 'seed' / f'{name}.pdf'
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(pages_pdf(count))
    return path, str(t.app.dir / 'media' / f'{name}.pdf')


def s_media_loop_after_another(t: Run) -> None:
    """A media item that goes on by itself, loaded and shown by Next after another media item: its own slides go up, from
    its first."""
    t.start()
    media = media_service(t, [('Notice', {}), ('Loop', {'advance': 1})], Notice=1, Loop=3)
    t.do('item/1', 'next', live_item=1, media=media['Notice'])
    t.do('next', item=2, live_item=1, media=media['Notice'])
    t.do('next', live_item=2, live_ix=0, media=media['Loop'], media_page=1)
    for page in (2, 3, 1):
        t.app.wait({'media_page': page})
        t.expect(live_item=2, live_ix=page - 1, media=media['Loop'])


def s_replace_file_undo(t: Run) -> None:
    """A page on screen keeps its place while its file is replaced and put back: Undo goes on from that page, locked,
    behind another item or not. Past the end of a shorter file, Next shows the new last page before it leaves."""
    t.start('logo')
    media = media_service(t, [('Talk', {}), ('Next', {})], Talk=5, Next=2)
    two, new = new_pdf(t, 'Two', 2)
    old = dict(media=media['Talk'], media_page=4)
    replace, undo = f'replace_file/Talk/{two}', 'key/secondary-z'
    shorter, whole = {'media_details': ['PDF · 2 pages'] * 2}, {'media_details': ['PDF · 2 pages', 'PDF · 5 pages']}
    show = ['item/1', 'first', *['next'] * 3]
    t.do(*show, live_ix=3, **old)
    t.do(replace, wait=shorter, live_ix=1, cue_ix=None, slides=2, **old)
    t.do(undo, wait=whole, live_ix=3, cue_ix=None, slides=5, **old)
    t.do('next', live_ix=4, media=media['Talk'], media_page=5)
    # Under the logo.
    t.do(*show, 'logo', logo=True)
    t.do(replace, wait=shorter, live_ix=1, cue_ix=None)
    t.do(undo, wait=whole, live_ix=3, cue_ix=None, logo=True)
    t.do('logo', logo=False, **old)
    t.do('next', live_ix=4, media_page=5)
    # Cleared, under a quick text or the test pattern, also locked meanwhile or behind another item.
    quick = ['key/secondary-t', 'type/Hello', 'key/enter']
    for covered in (['key/escape'], quick, ['key/escape', 'action/operator::ShowTestPattern'], ['key/escape', 'lock'], ['key/escape', 'item/2']):
        t.do(*show, *covered, media_page=None)
        t.do(replace, wait=shorter)
        t.do(undo, wait=whole)
        if covered[-1] in ('lock', 'item/2'):
            t.do({'lock': 'lock', 'item/2': 'previous'}[covered[-1]], item=1, live_ix=3)
        t.do('key/escape')
        t.do(*['key/escape'] * (t.app.state()['media_page'] is None), item=1, live_ix=3, cleared=False, **old)
    # Locked: what is on the screen stays, and so does its place.
    t.do(*show, 'lock', locked=True, **old)
    t.do(replace, wait=shorter, live_ix=1, **old)
    t.do('lock', locked=False, live_ix=1, cue_ix=None, **old)
    t.do('lock', undo, wait=whole, live_ix=3, cue_ix=None, **old)
    t.do('lock', 'next', live_ix=4, media_page=5)
    # Another item is loaded: Previous goes back to the page on screen.
    t.do(*show, 'item/2', item=2, live_item=1, **old)
    t.do(replace, wait=shorter, item=2, live_item=1, **old)
    t.do('previous', item=1, live_ix=1, cue_ix=None, **old)
    t.do('next', item=1, live_ix=1, media_page=2, wait={'media': str(Path(new).with_name('Two-9.pdf'))})
    t.do('next', item=2)
    t.do(undo, *show, 'item/2', replace, wait=shorter, live_item=1, **old)
    t.do(undo, wait=whole, item=2, live_item=1, **old)
    t.do('previous', item=1, live_ix=3, cue_ix=None, **old)
    t.do('next', live_ix=4, media_page=5)
    # One wrong file after another: the page's place is not lost with the first.
    t.do(*show, replace, wait=shorter, **old)
    six, _ = new_pdf(t, 'Six', 6)
    t.do(f'replace_file/Talk/{six}', wait={'media_details': ['PDF · 2 pages', 'PDF · 6 pages']}, live_ix=3, cue_ix=None, **old)
    t.do('next', live_ix=4, media_page=5)


def s_replace_file_of_many(t: Run) -> None:
    """One file of several in an item is replaced: a page of another stays the one that is up, wherever it is now, and
    a page past the end of the new file is followed by that file's last."""
    t.start()
    media = media_service(t, [('First+Second', {})], First=5, Second=3)
    two, new = new_pdf(t, 'Two', 2)
    shorter = {'media_details': ['PDF · 2 pages', 'PDF · 3 pages']}
    up = dict(media=media['Second'], media_page=2)
    t.do('item/1', *['next'] * 7, live_ix=6, slides=8, **up)
    t.do(f'replace_file/First/{two}', wait=shorter, slides=5, live_ix=3, cue_ix=None, **up)
    t.do('next', live_ix=4, media=media['Second'], media_page=3)
    t.do('key/secondary-z', slides=8, live_ix=7, cue_ix=None, media_page=3)
    t.do('first', 'next', 'next', 'next', live_ix=3, media=media['First'], media_page=4)
    t.do(f'replace_file/First/{two}', wait=shorter, live_ix=1, cue_ix=None, media=media['First'], media_page=4)
    t.do('next', live_ix=1, media_page=2, media=str(Path(new).with_name('Two-2.pdf')))
    t.do('next', live_ix=2, media=media['Second'], media_page=1)


def s_replace_file_loop(t: Run) -> None:
    """A slide show goes on with the slides of the file that took its file's place, also when its options are changed
    meanwhile or the output is locked: a page of the old file never comes round again."""
    t.start()
    media = media_service(t, [('Loop', {'advance': max(3, OLD_SLIDE)}), ('Other', {})], Loop=5, Other=1)
    three, new = new_pdf(t, 'Three', 3)
    shorter, whole = {'media_details': ['PDF · 3 pages', 'PDF · 1 page']}, {'media_details': ['PDF · 5 pages', 'PDF · 1 page']}
    t.do('resize/1280/800', 'item/1', 'next', 'next', live_ix=1, media=media['Loop'], media_page=2)
    t.do(f'replace_file/Loop/{three}', wait=shorter, live_ix=1, cue_ix=None, media=media['Loop'], media_page=2)
    # Fill the screen, in the options in the header.
    t.do('click/left/748/111', 'key/down', 'key/down', 'key/enter', live_ix=1, media=media['Loop'], media_page=2)
    for page in (3, 1, 2):
        t.app.wait({'media_page': page, 'media': new})
        t.expect(live_ix=page - 1, cue_ix=None)
    t.do('key/secondary-z', wait={'media': media['Loop']}, slides=5)
    # Locked, the old pages go round until it is unlocked.
    t.do('first', 'next', 'next', 'lock', locked=True, live_ix=2, media_page=3)
    t.do(f'replace_file/Loop/{three}', wait=shorter, live_ix=2, media=media['Loop'], media_page=3)
    t.app.wait({'media_page': 4})
    t.expect(media=media['Loop'], live_ix=2, cue_ix=None)
    t.do('key/secondary-z', wait=whole, live_ix=3, media_page=4, media=media['Loop'])
    t.do('lock', locked=False, live_ix=3, cue_ix=None, media_page=4)
    t.app.wait({'media_page': 5})
    t.expect(live_ix=4, media=media['Loop'])
    # One page, which is all there is to show, and the old ones again.
    one, single = new_pdf(t, 'One', 1)
    t.do(f'replace_file/Loop/{one}', wait={'media': single, 'media_times': ''}, slides=1, live_ix=0)
    t.do('key/secondary-z', wait={'media': media['Loop']}, slides=5)


def s_replace_file_in_a_locked_loop(t: Run) -> None:
    """A file replaced under the lock while a slide of another file of the loop is up: unlocked at a page of the old
    file, the loop goes on, with the new one's."""
    t.start()
    media = media_service(t, [('Picture+Loop', {'advance': max(2, OLD_SLIDE)})], Picture=1, Loop=2)
    three, new = new_pdf(t, 'Three', 3)
    t.do('item/1', 'next', 'lock', live_ix=0, media=media['Picture'], locked=True)
    t.do(f'replace_file/Loop/{three}', wait={'slides': 4}, media=media['Picture'])
    t.app.wait({'media': media['Loop'], 'media_page': 1})
    t.do('lock', locked=False, live_ix=1, media=media['Loop'], media_page=1)
    for page in (2, 3):
        t.app.wait({'media': new, 'media_page': page})
    t.app.wait({'media': media['Picture']})
    t.app.wait({'media': new, 'media_page': 1})


def s_slides_quit_copying(t: Run) -> None:
    """Quitting while a file is still on its way into Media doesn't wait for it, and nothing of it is left once the app
    has started again."""
    if sys.platform == 'win32':  # the slow file is a named pipe, which has no path in a folder there
        return
    app = t.start()
    media = media_service(t, [('Talk', {})], Talk=5)
    slow = app.dir / 'seed' / 'Slow.pdf'
    os.mkfifo(slow)
    # Open for reading too, so that opening it doesn't wait for the app.
    with open(os.open(slow, os.O_RDWR), 'wb', buffering=0) as pipe:
        pipe.write(pages_pdf(2))
        t.do(f'replace_file/Talk/{slow}', wait={'adding': 'Replacing "Talk"…'})
        end = time.monotonic() + 5
        while not (app.dir / 'media' / 'Slow.pdf').exists():
            t.check(time.monotonic() < end, 'the copy never began')
            time.sleep(.02)
        t.step = 'quit and relaunch'
        app.stop()
    app.launch()
    t.expect(service_items=1, adding=None)
    nothing_left(t, 'Talk.pdf')
    t.do('item/1', 'next', slides=5, media=media['Talk'], media_page=1)


def s_replace_file(t: Run) -> None:
    """*Replace file…* gives a PDF in Media, and every service that holds it, the slides of another file: the page on
    screen stays until the next one, a slide show goes on with the new slides, Undo brings the old ones back, and their
    file goes when the app quits. One that can't be read replaces nothing."""
    app = t.start('songs')
    seed = app.dir / 'seed'
    t.expected_log = ['was told to fail']
    pdf = lambda name: str(app.dir / 'media' / name)
    five, two, one = (presentation(seed / f'{name}.pptx', *'abcde'[:n]) for name, n in (('Five', 5), ('Two', 2), ('One', 1)))
    t.do('deck_converter/ok', f'import/{five}', wait={'dialog': True})
    t.do('key/enter', wait={'media_details': ['PDF · 5 pages'], 'adding': None})
    import_service(t, 'Talk', [{'kind': 'media', 'ids': [1], 'name': 'Talk'}, {'kind': 'media', 'ids': [1], 'name': 'Loop', 'advance': 1}],
                   files={'Talk.pdf': (app.dir / 'media' / 'Five.pdf').read_bytes()},
                   media=[{'id': 1, 'name': 'Talk', 'kind': 'pdf', 'file': 'Talk.pdf', 'pages': 5}])
    pages = lambda n: ['PDF · 5 pages', f'PDF · {n} page{"s" * (n > 1)}']
    t.do('item/1', *['next'] * 4, live_ix=3, slides=5, media=pdf('Talk.pdf'), media_details=pages(5))
    t.do('deck_converter/fail', f'replace_file/Talk/{two}', 'quiet/500', wait={'adding': None}, slides=5, media_details=pages(5))
    nothing_left(t, 'Five.pdf', 'Talk.pdf')
    t.do('deck_converter/slow', f'replace_file/Talk/{two}', wait={'adding': 'Replacing "Talk"…'}, slides=5)
    # Fewer pages, while its fourth is on screen.
    t.do('deck_converter/ok', wait={'media_details': pages(2), 'adding': None}, slides=2, live_ix=1, media=pdf('Talk.pdf'), item=1, live_item=1)
    t.do('next', live_ix=1, media=pdf('Two.pdf'), item=1)
    t.do('next', item=2, slides=2, cue_ix=0, media=pdf('Two.pdf'))
    t.do('key/secondary-z', media_details=pages(5), slides=5, media=pdf('Two.pdf'))
    t.do('item/1', 'next', live_ix=0, media=pdf('Talk.pdf'))
    # A slide show, and a PDF as it is.
    t.do('item/2', 'next', live_item=2, media=pdf('Talk.pdf'))
    t.do(f'replace_file/Talk/{two}', wait={'media_details': pages(2), 'media': pdf('Two-2.pdf')}, live_item=2)
    single = seed / 'Single.pdf'
    single.write_bytes(one_page_pdf((30, 170, 60)))
    t.do(f'replace_file/Talk/{single}', wait={'media_details': pages(1), 'media': pdf('Single.pdf')}, live_ix=0, live_item=2)
    time.sleep(1.5)
    t.expect(media=pdf('Single.pdf'), media_times='', live_ix=0)
    t.do(f'replace_file/Talk/{one}', wait={'media_details': pages(1), 'adding': None}, media=pdf('Single.pdf'))
    t.step = 'quit and relaunch'
    app.stop()
    nothing_left(t, 'Five.pdf', 'One.pdf')
    app.launch()
    t.do('item/1', 'next', live_ix=0, slides=1, media=pdf('One.pdf'), media_details=pages(1))


def s_add_from_menu(t: Run) -> None:
    """The service's + adds a song, a passage or a media file from ⌘K, each after the one before, and loads none."""
    app = t.start('songs,bible,service')
    t.do('song/Doxology', 'next', 'key/secondary-3', 'resize/1280/800', tab='service', text=DOXOLOGY)
    pick = lambda n: ['click/left/252/108', *['key/down'] * n, 'key/enter']
    t.do(*pick(1), 'type/Doxology', 'key/enter', service_items=5, item=None, item_title='Doxology', live_ix=0)
    t.do(*pick(2), 'type/John 3:16', 'key/enter', service_items=6, item_title='Doxology', text=DOXOLOGY)
    t.do(*pick(3), 'type/picture', 'key/enter', service_items=7, item_title='Doxology', text=DOXOLOGY)
    kinds = [row['kind'] for row in service_rows(app)]
    t.check(kinds[-3:] == ['song', 'passage', 'media'], f'the service is {kinds}')
    # Esc adds nothing.
    t.do(*pick(1), 'type/Doxology', 'key/escape', 'key/escape', service_items=7)


def s_replace_item(t: Run) -> None:
    """*Replace with…* puts the pick in a row's place with its note and length, and loads nothing: the words on screen
    stay, and Next at their end goes on to the new item. A header that stands for a song not found is filled the same
    way."""
    app = t.start('songs,bible')
    import_service(t, 'Plan', [
        custom('One', 'First'),
        {**custom('Two', 'Second\n\nThird'), 'note': 'Stand up', 'planned_minutes': 7, 'band_note': 'Capo 2', 'stage_layout': 'timer'},
        # As a list read in Spanish left it.
        {'kind': 'header', 'title': 'Prayer', 'note': 'No está en la biblioteca'},
        custom('Four', 'Fourth'),
    ])
    rows = lambda: [(row.get('title') or row.get('label'), row.get('note', ''), row.get('planned_minutes')) for row in service_rows(app)]
    one, two, header, four = ('One', '', None), ('Two', 'Stand up', 7), ('Prayer', 'No está en la biblioteca', None), ('Four', '', None)
    doxology = ('Doxology', 'Stand up', 7)
    t.check(rows() == [one, two, header, four], f'the service is {rows()}')
    t.do('replace/4', 'key/escape', 'key/secondary-k', 'type/Doxology', 'key/enter', item_title='Doxology', item=None, live_ix=None)
    t.check(rows() == [one, two, header, four], f'Esc left {rows()}')
    t.do('item/2', 'next', live_item=2, live_ix=0, text='Second')
    t.do('replace/2', 'type/Doxology', 'key/enter', live_item=None, live_ix=0, text='Second', item=None, item_title='Two', service_items=3)
    t.check(rows() == [one, doxology, header, four], f'the service is {rows()}')
    replaced = service_rows(app)[1]
    t.check('band_note' not in replaced and 'stage_layout' not in replaced, f'the band was told of the old one: {replaced}')
    t.do('next', text='Third', live_ix=1)
    t.do('next', item=2, item_title='Doxology', cue_ix=0, text='Third')
    t.do('replace/3', 'type/John 3:99', 'key/enter', service_items=3, text='Third')
    t.do('replace/3', 'type/John 3:16', 'key/enter', service_items=4, item=2, text='Third')
    t.check(rows() == [one, doxology, ('John 3:16', '', None), four], f'the service is {rows()}')
    # A misspelled book waits for a second Enter, as the service is saved at once.
    t.do('replace/4', 'type/Jhon 3:17', 'key/enter', 'key/enter', palette_guess='John 3:17', palette_again=True, text='Third')
    t.check(rows() == [one, doxology, ('John 3:16', '', None), four], f'two fast Enters left {rows()}')
    time.sleep(0.8)
    t.do('key/enter', palette_guess=None, service_items=4, text='Third')
    t.check(rows() == [one, doxology, ('John 3:16', '', None), ('John 3:17', '', None)], f'the service is {rows()}')


def s_package_import(t: Run) -> None:
    """A service package from tests/fixtures opens as a service on the Service tab; the output never changes."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', tab='songs', text=VERSE[0], service_items=0)
    t.do(f'import/{ROOT / "tests" / "fixtures" / "ditto-package.wbservice"}', wait={'tab': 'service'}, service_items=0, text=VERSE[0], live_ix=0)
    t.do('key/secondary-1', tab='songs')


def s_package_opened(t: Run) -> None:
    """The app started with a service package (a double-click): it is imported and opened, and nothing is live."""
    app = t.start()
    app.stop()
    write_package(app.dir / 'Sunday service.wbservice', 'Sunday', [{'kind': 'custom', 'title': 'Welcome', 'text': 'Welcome home'}])
    t.step = 'launch with a package'
    app.launch(opened='Sunday service.wbservice')  # beside the app's working folder
    app.wait({'service_items': 1})
    t.expect(tab='service', item_title='', live_ix=None, text='', bad=0)
    t.do('item/1', item_title='Welcome', live_ix=None)


def s_restart(t: Run) -> None:
    """Quit and relaunch on the same library: the open service, the songs and the settings are still there."""
    app = t.start('window,service')
    t.do('item/2', 'next', live_item=2, service_items=4, songs=2, outputs=1)
    t.step = 'quit'
    result = app.stop()
    t.check(result['exit_code'] == 0 and not result['killed'], f'the first run ended with {result}')
    t.step = 'relaunch'
    first, second = app.pid, app.launch()['pid']
    t.check(first != second, 'the relaunch reports the first run\'s pid')
    t.expect(service_items=4, songs=2, outputs=1, live_ix=None, text='', seq=0)
    t.do('item/2', item_title='Bilingual Hymn', item=2)
    t.do('output', wait={'outputs_open': 1})


@alone
def s_reopen_at_once(t: Run) -> None:
    """Opened again while it still quits, the app opens. Windows and Linux: a second process there hands its launch to
    the one running, which used to take it and then end. macOS starts no second one."""
    if sys.platform == 'darwin':
        return
    app = t.start('service')
    for after in (0, .02, .04, .06, .08, .1, .15, .2):
        t.step = f'opened {after:g} s into the quit'
        old = app.pid
        t.check(app.quit_and_reopen(after)['pid'] != old, 'the first run still writes the state')
        t.expect(service_items=4, bad=0)


def s_pdf_quits(t: Run) -> None:
    """Once a PDF's page was drawn for the first time, the app still ends when it quits and (Windows) when the session
    ends, and the service comes back: on some PCs Windows' PDF library never let the process end
    (`platform::end_process`)."""
    app = t.start('window')
    for name, colour in (('Quit', (30, 170, 60)), ('Session end', (60, 120, 200)))[:2 if sys.platform == 'win32' else 1]:
        # A new file each time, so its page is never in the cache.
        import_service(t, name, [{'kind': 'media', 'ids': [1], 'name': name}], files={f'{name}.pdf': one_page_pdf(colour)},
                       media=[{'id': 1, 'name': name, 'kind': 'pdf', 'file': f'{name}.pdf', 'pages': 1}])
        t.do('output', wait={'outputs_open': 1})
        t.do('item/1', 'next', live_item=1)
        if PIXELS:
            middle = lambda: grab(app, 'pdf-quits')[18][32 * 3:][:3][::-1]
            t.eventually(lambda: max(abs(a - b) for a, b in zip(middle(), colour)) < 45, 'the PDF page is not on the output', 15)
        t.step = name
        if name == 'Session end':
            end_session(app.pid)
            deadline = time.monotonic() + 10
            while app.exit_code() is None and time.monotonic() < deadline:
                time.sleep(0.05)
            t.check(app.exit_code() is not None, 'the session ended, and 10 s later the app still runs')
        result = app.stop()
        t.check(result == {'exit_code': 0, 'killed': False, 'log_lines': []}, f'the app ended with {result}')
        t.step = f'{name}: relaunch'
        app.launch()
        t.expect(service_items=1, outputs=1, live_ix=None)


def s_resume(t: Run) -> None:
    """After a quit or a crash with an output open, Resume opens the service and the item that were on screen with the
    slide cued: nothing goes live and no output opens. Hiding the outputs leaves nothing to resume."""
    app = t.start('service,window')
    t.do('output', wait={'outputs_open': 1})
    t.do('item/3', 'next', 'next', live_ix=1, text='Please stand')
    t.step = 'quit and relaunch'
    app.stop()
    app.launch()
    t.expect(item=None, live_ix=None, text='', outputs_open=0)
    t.do('key/secondary-1', 'action/operator::Resume', tab='service', item=3, cue_ix=1, live_ix=None, text='', outputs_open=0)
    t.do('next', live_ix=1, text='Please stand')
    # A crash, with another service opened by then; the outputs are shown again first, and Resume found with the palette.
    t.do('output', wait={'outputs_open': 1})
    t.do('item/1', 'next', 'next', live_ix=1, text=VERSE[1])
    t.step = 'the place is saved'
    time.sleep(1.5)
    import_service(t, 'Evening', [custom('Evening', 'Good evening')])
    t.step = 'crash and relaunch'
    kill(app.pid)
    while app.exit_code() is None:
        time.sleep(0.01)
    app.launch()
    t.expect(service_items=1, item=None)
    t.do('output', wait={'outputs_open': 1})
    t.do('key/secondary-k', 'type/resume', 'key/enter', service_items=4, item=1, item_title='Amazing Grace', cue_ix=1, live_ix=None, text='')
    t.do('next', live_ix=1, text=VERSE[1])
    # Hidden: the service is over, or it was a rehearsal.
    t.do('output', wait={'outputs_open': 0})
    t.step = 'quit hidden and relaunch'
    app.stop()
    app.launch()
    t.do('action/operator::Resume', item=None, cue_ix=None)
    t.do('output', wait={'outputs_open': 1})
    t.do('item/2', 'next', live_ix=0)
    t.step = 'the place is saved again'
    time.sleep(1.5)
    kill(app.pid)
    while app.exit_code() is None:
        time.sleep(0.01)
    app.launch()
    t.do('key/secondary-3', 'item/2', 'key/backspace', service_items=3)
    t.do('service/Evening', 'action/operator::Resume', service_items=1)


def s_update_copy(t: Run) -> None:
    """An older library is copied to backups/ before its update, once; that copy restores and keeps the media folder."""
    app = t.start('old_library')
    version = lambda file: query(file, 'PRAGMA user_version')
    t.expect(songs=1)
    copies = list((app.dir / 'backups').iterdir())
    t.check(len(copies) == 1 and copies[0].name.startswith('Worship Badi before update ') and copies[0].suffix == '.zip',
            f'backups/ holds {[c.name for c in copies]}')
    t.check(version(app.library) > 2, f'the library is still at version {version(app.library)}')
    # As *Restore…* leaves it for the next start: the copy unpacked beside the library.
    t.step = 'restore the copy'
    app.stop()
    with zipfile.ZipFile(copies[0]) as z:
        z.extractall(app.dir / 'unpacked')
    os.rename(app.dir / 'unpacked' / 'Worship Badi backup', app.dir / 'restore-staged')
    t.check(version(app.dir / 'restore-staged' / 'library.db') == 2, 'the copy is not the library before its update')
    app.launch()
    t.expect(songs=1)
    t.check((app.dir / 'media' / 'QA Overlay.png').is_file(), 'the restore took the media folder away')
    kept = len(list((app.dir / 'backups').iterdir()))
    t.step = 'start again'
    app.stop()
    app.launch()
    t.check(len(list((app.dir / 'backups').iterdir())) == kept, 'a library up to date was copied again')


def s_auto_backup(t: Run) -> None:
    """Automatic backups are on by themselves, into backups/, the database alone; the notice about the folder comes
    once, not while an output is open; turned off stays off, and a chosen folder is never a test's to write to."""
    app = t.start('window,service')
    zips = lambda: [f.name for f in (app.dir / 'backups').glob('*.zip')]
    setting = lambda key: query(app.library, f"SELECT value FROM settings WHERE key = '{key}'")
    t.do('output', wait={'outputs_open': 1})
    t.check(setting('last_backup') is None and not (app.dir / 'backups').exists(), 'a backup before any check')
    t.do('auto_backup')
    t.eventually(lambda: setting('last_backup'), 'last_backup is not set')
    t.check(setting('last_backup') == time.strftime('%Y-%m-%d'), f'last_backup is {setting("last_backup")!r}')
    t.check(len(zips()) == 1 and zips()[0].startswith('Worship Badi backup '), f'backups/ holds {zips()}')
    with zipfile.ZipFile(app.dir / 'backups' / zips()[0]) as z:
        t.check(z.namelist() == ['Worship Badi backup/', 'Worship Badi backup/library.db'], f'the backup holds {z.namelist()}')
    # The notice would follow within a turn of the app.
    time.sleep(0.3)
    t.check(setting('backup_offer') is None, 'the notice came while an output was open')
    t.do('output', wait={'outputs_open': 0})
    t.do('auto_backup')
    t.eventually(lambda: setting('backup_offer') == 'shown', 'the notice never came')
    t.check(len(zips()) == 1, f'a second backup within a day: {zips()}')
    for key, value, allow_bad in (('auto_backup', 'off', False), ('auto_backup_dir', str(app.dir / 'chosen'), True)):
        t.step = f'{key} = {value}'
        app.stop()
        shutil.rmtree(app.dir / 'backups', ignore_errors=True)
        app.settings(**{key: value})
        app.launch()
        t.do('auto_backup', allow_bad=allow_bad, bad=int(allow_bad))
        time.sleep(0.3)
        t.check(not (app.dir / 'backups').exists() and not (app.dir / 'chosen').exists(), 'a backup was written')


def damage(library: Path, how: str) -> None:
    """Of a library no app has open: its header overwritten (it doesn't open), or its search index (it does)."""
    if how == 'header':
        with open(library, 'r+b') as f:
            f.write(b'?' * 100)
        return
    db = sqlite3.connect(library)
    with db:
        db.execute('UPDATE songs_fts_data SET block = zeroblob(length(block)) WHERE id > 10')
    db.close()


def s_damaged_library(t: Run) -> None:
    """A library that doesn't open: its screen refuses a file that is no backup and lets a restore be cancelled, then
    puts the backup in place and restarts with the songs back; the damaged file is kept as it was. A newer library
    is offered no restore."""
    app = t.start('songs')
    t.do('auto_backup')
    zips = lambda: list((app.dir / 'backups').glob('*.zip'))
    t.eventually(zips, 'no backup was written')
    t.step = 'start on the damaged library'
    app.stop()
    damage(app.library, 'header')
    broken = app.library.read_bytes()
    t.expected_log = ["can't open the library", "can't copy the library before updating it", 'Couldn\'t open "notes.zip"']
    app.launch()
    t.expect(startup_restore=True, dialog=False, windows=1)
    (app.dir / 'notes.zip').write_text('not a zip', encoding='utf-8')
    t.do(f'restore/{app.dir / "notes.zip"}')
    t.eventually(lambda: 'notes.zip' in (app.dir / 'errors.log').read_text(encoding='utf-8'), 'a file that is no backup was not refused')
    t.expect(dialog=False)
    # Enter alone is Cancel.
    t.do(f'restore/{zips()[0]}', wait={'dialog': True})
    t.do('key/enter', wait={'dialog': False})
    t.eventually(lambda: not list(app.dir.glob('restore-*')), 'the cancelled copy is still there')
    t.check(app.library.read_bytes() == broken and not list(app.dir.glob('before-restore-*')), 'Cancel changed the library')
    t.do(f'restore/{zips()[0]}', wait={'dialog': True})
    t.step = 'restore and restart'
    app.follow_restart(*DO_IT)
    t.expect(startup_restore=None, songs=3, bad=0)
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    kept = list(app.dir.glob('before-restore-*'))
    t.check(len(kept) == 1 and (kept[0] / 'library.db').read_bytes() == broken, f'the damaged library was not kept: {kept}')
    t.step = 'start on a newer library'
    app.stop()
    db = sqlite3.connect(app.library)
    db.execute('PRAGMA user_version = 99')
    db.close()
    app.launch()
    t.expect(startup_restore=False)
    t.do(f'restore/{zips()[0]}', allow_bad=True, bad=1, dialog=False)


def s_restore_failed(t: Run) -> None:
    """A restore that can't be put in place leaves the library as it was and is given up: the app says so and opens, also
    at the next start. An emptied library with backups beside it is offered a restore, not taken for a new one."""
    app = t.start('songs')
    t.do('auto_backup')
    zips = lambda: list((app.dir / 'backups').glob('*.zip'))
    t.eventually(zips, 'no backup was written')
    app.stop()
    t.step = 'start with a restore that fails'
    staged = app.dir / 'restore-staged'
    staged.mkdir()
    (staged / 'library.db').write_text('never opened', encoding='utf-8')
    t.expected_log = ["can't restore the backup", "can't delete", "can't open the library"]
    # Nothing can be moved out of it: Windows moves no open file, the others nothing out of a read-only folder.
    staged.chmod(0o555)
    try:
        with open(staged / 'library.db', 'rb'):
            app.launch(timeout=30)
            t.expect(songs=3, startup_restore=None)
            app.stop()
    finally:
        staged.chmod(0o755)
    t.step = 'start again'
    app.launch()
    t.expect(songs=3, startup_restore=None)
    t.check(not staged.exists() and not list(app.dir.glob('before-restore-*')), f'left over: {list(app.dir.iterdir())}')
    app.stop()
    t.step = 'start on an emptied library'
    app.library.write_bytes(b'')
    app.launch()
    t.expect(startup_restore=True)
    t.check(app.library.stat().st_size == 0, 'the emptied library was opened')
    t.do(f'restore/{zips()[0]}', wait={'dialog': True})
    app.follow_restart(*DO_IT)
    t.expect(startup_restore=None, songs=3)
    t.step = 'stop'
    t.check(not app.stop()['killed'], 'the restarted app would not quit')
    app.launch()
    t.expect(songs=3)


def s_damage_noticed(t: Run) -> None:
    """A library that opens but is damaged is still backed up, and no older backup is deleted for it; the backup, itself
    damaged, restores from Settings."""
    app = t.start('songs')
    t.step = 'damage the search index'
    app.stop()
    damage(app.library, 'index')
    app.settings(auto_backup_keep='1')
    old = app.dir / 'backups' / 'Worship Badi backup 2020-01-01 0900.zip'
    old.parent.mkdir()
    old.write_text('older', encoding='utf-8')
    t.expected_log = ['a library is damaged']
    app.launch()
    t.do('auto_backup')
    zips = lambda: [z for z in old.parent.glob('*.zip') if z != old]
    t.eventually(lambda: query(app.library, "SELECT value FROM settings WHERE key = 'last_backup'"), 'no backup of a damaged library')
    t.check(len(zips()) == 1 and old.is_file(), f'backups/ holds {list(old.parent.iterdir())}')
    t.check(query(app.library, "SELECT value FROM settings WHERE key = 'backup_offer'") is None, 'the folder notice came over the warning')
    t.do('action/settings::ShowSettings', wait={'settings_open': True})
    t.do('window/settings', f'restore/{zips()[0]}', wait={'settings_dialog': True})
    t.step = 'restore and restart'
    app.follow_restart(*DO_IT)
    t.expect(songs=3, startup_restore=None)
    t.step = 'stop'
    result = app.stop()
    t.check(not result['killed'], 'the restarted app would not quit')
    app.launch()
    t.expect(songs=3)


def s_intel_notice(t: Run) -> None:
    """On a Mac with Apple silicon the Intel version says so until *OK*, in another version again; the notice goes when
    an output opens or a slide goes up, and doesn't come then."""
    app = t.start('window,service')
    dismissed = lambda: query(app.library, "SELECT value FROM settings WHERE key = 'intel_notice'")
    t.expect(intel_notice=False)
    t.do('intel_notice/launch', intel_notice=True)
    t.do('output', wait={'outputs_open': 1, 'intel_notice': False})
    t.do('intel_notice/launch', intel_notice=False)
    t.do('output', wait={'outputs_open': 0})
    t.do('intel_notice/launch', intel_notice=True)
    t.do('item/1', intel_notice=True)
    t.do('next', live_ix=0, intel_notice=False)
    t.step = 'start again'
    app.stop()
    t.check(dismissed() is None, 'a notice taken down for the service counts as dismissed')
    app.launch()
    t.do('intel_notice/launch', intel_notice=True)
    t.do('intel_notice/ok', wait={'intel_notice': False})
    t.check(dismissed() is not None, 'OK is not remembered')
    t.do('intel_notice/launch', intel_notice=False)
    t.step = 'another version'
    app.stop()
    app.settings(intel_notice='0.0.1')
    app.launch()
    t.do('intel_notice/launch', intel_notice=True)


def s_bad_command(t: Run) -> None:
    """Lines the app cannot run are counted in `bad` and harm nothing; a song that is not there is not bad."""
    before = t.start('songs').state()['seq']
    t.do('song/Amazing Grace', 'next', bad=0, last_bad=None, text=VERSE[0])
    t.do('jump', allow_bad=True, bad=1, last_bad='jump', text=VERSE[0], live_ix=0)
    t.do('next/1', 'window/stage', 'key/', 'action/no::SuchAction', 'import/not/absolute', '', allow_bad=True, bad=6, seq=before + 9)
    t.do('next', bad=6, live_ix=1, text=VERSE[1])
    t.expected_log = ['No song matches "No Such Song"']
    t.do('song/No Such Song', bad=6, item_title='Amazing Grace', live_ix=1)


def s_quit_clean(t: Run) -> None:
    """`quit` ends the app with exit code 0, the process gone, and nothing in errors.log or crash.log."""
    app = t.start('songs')
    t.do('song/Amazing Grace', 'next', text=VERSE[0])
    t.step = 'quit'
    result = app.stop()
    t.check(result == {'exit_code': 0, 'killed': False, 'log_lines': []}, f'quit ended with {result}')
    t.check(not alive(app.pid), f'pid {app.pid} is still running')
    t.check(not (app.dir / 'crash.log').exists(), 'crash.log exists')


def s_overlay_clear_bg(t: Run) -> None:
    """The corner overlay and Clear background toggle on and off without changing the live slide's text."""
    t.start('songs,overlay')
    t.do('song/Amazing Grace', 'next', live_ix=0, text=VERSE[0], overlay=False, hide_background=False)
    t.do('overlay', overlay=True, hide_background=False, live_ix=0, text=VERSE[0])
    t.do('action/operator::ToggleOverlay', overlay=False, hide_background=False, live_ix=0, text=VERSE[0])
    t.do('action/operator::ToggleClearBackground', hide_background=True, overlay=False, live_ix=0, text=VERSE[0])
    t.do('overlay', overlay=True, hide_background=True, live_ix=0, text=VERSE[0])
    t.do('next', live_ix=1, text=VERSE[1], overlay=True, hide_background=True)
    t.do('action/operator::ToggleClearBackground', hide_background=False, overlay=True, live_ix=1, text=VERSE[1])
    t.do('overlay', overlay=False, hide_background=False, live_ix=1, text=VERSE[1])


def events(screen: socket.socket):
    """A server-sent event stream's (name, data) pairs, read from `screen` once its request is sent; the response's
    head and the `retry` line come first in one block, which has no event."""
    buf = b''
    while True:
        while b'\n\n' not in buf:
            chunk = screen.recv(65536)
            if not chunk:
                return
            buf += chunk
        block, buf = buf.split(b'\n\n', 1)
        fields = dict(line.split(': ', 1) for line in block.decode().split('\n') if ': ' in line)
        if 'event' in fields:
            yield fields['event'], fields.get('data', '')


def s_remote_stage(t: Run) -> None:
    """The wireless stage display: Enter in "Connect a phone or screen" turns it on, a
    screen's event stream gets the stage at once, then each change; the screen count follows it."""
    t.start('songs')
    t.do('song/Amazing Grace', 'next', live_ix=0, remote_url=None, remote_screens=0)
    t.do('action/operator::ConnectDevices', remote_url=None)
    t.do('key/enter')
    t.step = 'turned on'
    host, port = t.app.wait([('remote_url', False, None)])['remote_url'].removeprefix('http://').split(':')
    lines = lambda verse: [[line, False] for line in verse.split('\n')]
    with socket.create_connection((host, int(port)), timeout=10) as screen:
        screen.sendall(b'GET /events HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n')
        # The time of day and the captions come as events of their own, never inside `stage`.
        seen = {}
        stream = (json.loads(data) for name, data in events(screen) if seen.setdefault(name, data) and name == 'stage')
        t.step = 'first stage event'
        first = next(stream)
        t.check('clock' not in first and 'captions' not in first, f'the stage carried {sorted(first)}')
        t.check(first['now_slide']['lines'] == lines(VERSE[0]), f'it showed {first["now_slide"]["lines"]}')
        t.check(first['title'] == 'Amazing Grace · Verse 1', f'its title was {first["title"]!r}')
        t.app.wait({'remote_screens': 1})
        t.do('next', live_ix=1, text=VERSE[1])
        t.step = 'stage event after next'
        after = next(stream)
        t.check(after['now_slide']['lines'] == lines(VERSE[1]), f'it showed {after["now_slide"]["lines"]}')
        t.check(':' in json.loads(seen.get('clock', '""')) and seen.get('captions') == 'null', f'clock and captions: {seen}')
        # A screen that comes later hears the clock first: the stage it is sent is as old as the last change.
        t.do('key/escape', 'key/secondary-shift-t', sermon_timer='running')
        t.step = 'stage event with the timer'
        next(s for s in stream if s['sermon'])
        time.sleep(1.2)
        with socket.create_connection((host, int(port)), timeout=10) as late:
            late.sendall(b'GET /events HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n')
            t.step = 'a late screen'
            got = events(late)
            first, now = next(got)
            t.check(first == 'now', f'it got {first} first')
            ran = json.loads(now) - next(json.loads(data) for name, data in got if name == 'stage')['sermon']['from']
            t.check(1200 <= ran < 8000, f'its sermon timer would read {ran} ms')
        t.step = 'turn off with a screen connected'
        t.app.wait({'remote_screens': 1})
        t.do('action/operator::ConnectDevices', 'quiet/300', 'key/shift-tab', 'key/enter', 'quiet/300', 'key/enter', remote_url=f'http://{host}:{port}', remote_screens=1)
    t.step = 'screen gone'
    t.app.wait({'remote_screens': 0})
    t.do('key/escape', 'quiet/500', 'action/operator::ConnectDevices', 'quiet/300', 'key/shift-tab', 'key/enter', wait={'remote_url': None})


def stage_events(address: tuple[str, int], kept: list):
    """A stage screen's event stream, open as long as `kept` is (a generator alone would close its socket)."""
    kept.append(socket.create_connection(address, timeout=10))
    kept[-1].sendall(b'GET /events HTTP/1.1\r\nHost: tv\r\nAccept: text/event-stream\r\n\r\n')
    return events(kept[-1])


CHORDED = '[Verse 1]\n[G]Holy [C]holy\n\n[Chorus]\n[D]Sing to the [G]Lord'


def import_song(t: Run, title: str, lyrics: str) -> None:
    path = t.app.dir / f'{title}.txt'
    path.write_text(lyrics, encoding='utf-8')
    t.do(f'import/{path}', wait={'songs': t.app.state()['songs'] + 1})


def s_stage_song_stays(t: Run) -> None:
    """The band reads the song on screen until another slide is shown: its title, section and
    chords stay while the operator loads the next song, or deletes this one."""
    t.start('songs,remote')
    import_song(t, 'Chorded', CHORDED)
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('song/Chorded', 'next', live_ix=0)
    up = until(t, stream, 'stage', lambda s: s['title'] == 'Chorded · Verse 1')
    # The computer is on Lyrics; a tablet may have chosen Chords and its own key for itself.
    t.check(up['layout'] == 'lyrics' and up['now_slide']['chords'] == [{'words': [[['G', 'Holy']], [['C', 'holy']]]}],
            f'chords in every layout: {up}')
    t.check(up['now_slide']['flats'] >> 1 & 1 == 1 and up['now_slide']['flats'] >> 2 & 1 == 0,
            f'G a semitone up is Ab, two up is A: {up["now_slide"]["flats"]:b}')
    for lines in (['song/Doxology'], ['song/Lantern Road'], ['delete_song/Chorded', 'key/enter', 'stage_menu/language/second']):
        t.do(*lines, cue_ix=0, live_ix=None, text='Holy holy')
        # Deleting it changes nothing on the stage, so nothing is sent until the language is.
        loaded = until(t, stream, 'stage', lambda s: s['language'] == 'second' or len(lines) == 1)
        t.check((loaded['title'], loaded['now_slide']) == (up['title'], up['now_slide']), f'{lines}: the stage turned to {loaded}')
    t.do('next', live_ix=0)
    until(t, stream, 'stage', lambda s: s['title'] == 'Lantern Road · Verse 1')


def s_stage_language(t: Run) -> None:
    """*Language* in the Stage menu: the stage is told which one to show and still gets both, so
    a device can choose its own; the audience's slide is untouched, and the choice is saved."""
    t.start('service,remote')
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('item/2', 'next', text='Holy holy holy\nLord God Almighty', second_text='Santo santo santo\nSeñor Dios Todopoderoso')
    both = [['Holy holy holy', False], ['Santo santo santo', True], ['Lord God Almighty', False], ['Señor Dios Todopoderoso', True]]
    shown = until(t, stream, 'stage', lambda s: s['now_slide']['lines'] == both)
    t.check(shown['language'] == 'both', f'it starts with {shown["language"]}')
    for language in ('second', 'first'):
        t.do(f'stage_menu/language/{language}', second_text='Santo santo santo\nSeñor Dios Todopoderoso')
        until(t, stream, 'stage', lambda s: s['language'] == language and s['now_slide']['lines'] == both)
    t.check(query(t.app.dir / 'library.db', "select value from settings where key = 'stage_language'") == 'first', 'not saved')


def s_stage_look(t: Run) -> None:
    """*Text size*, *Next slide* and the colour of the words: a stage screen is told them, and gets the whole next slide and its
    first line whatever they are, so a device can choose its own; they are saved and the audience's slide is untouched."""
    t.start('service,remote')
    import_song(t, 'Opens', '[Verse 1]\n[G]Holy [C]holy\nLord God\n\n[Verse 2]\n[G]Early [C]morning\nSong shall rise')
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('song/Opens', 'next', live_ix=0, text='Holy holy\nLord God')
    up = until(t, stream, 'stage', lambda s: s['title'].startswith('Opens'))
    t.check((up['text'], up['next'], up['color']) == ('normal', 'whole', 'white'), f'it starts with {up}')
    t.check(len(up['next_slide']['lines']) == 2 and up['next_first']['lines'] == [['Early morning', False]], f'next: {up}')
    t.check(up['next_first']['chords'] == [{'words': [[['G', 'Early']], [['C', 'morning']]]}], f'its chords: {up["next_first"]}')
    t.do('stage_menu/text/large', text='Holy holy\nLord God')
    until(t, stream, 'stage', lambda s: (s['text'], s['next']) == ('large', 'whole'))
    t.do('stage_menu/next/first', text='Holy holy\nLord God')
    until(t, stream, 'stage', lambda s: (s['text'], s['next']) == ('large', 'first') and len(s['next_slide']['lines']) == 2)
    t.do('stage_menu/color/warm', text='Holy holy\nLord God')
    until(t, stream, 'stage', lambda s: (s['text'], s['next'], s['color']) == ('large', 'first', 'warm'))
    saved = query(t.app.dir / 'library.db', "select value from settings where key = 'stage_look'")
    t.check(json.loads(saved) == {'text': 'large', 'next': 'first', 'color': 'warm'}, f'saved: {saved}')
    t.do('item/2', 'next', second_text='Santo santo santo\nSeñor Dios Todopoderoso')
    t.do('stage', wait={'stage_open': True})
    for layout in ('lyrics', 'large', 'next', 'timer', 'chords', 'song', 'song_chords'):
        t.do(f'stage_menu/layout/{layout}', 'window/stage', 'draw', stage_open=True)


def s_settings_stage(t: Run) -> None:
    """Settings' *Stage display* page: what an older version saved still counts, each click reaches a stage screen and is
    saved, and the preview shows it: each layout unlike the others, the words in their colour, blue chords only where the
    layout has them, and its 12:34 over in red for a sermon of 10 minutes."""
    app = t.start('service,remote')
    app.stop()
    app.settings(stage_look='{"text":"large","next":"first"}', stage_sermon_minutes='10')
    app.launch()
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    look = lambda s: (s['text'], s['next'], s['color'])
    until(t, stream, 'stage', lambda s: look(s) == ('large', 'first', 'white'))
    t.do('key/secondary-,', wait={'settings_open': True})
    t.do('window/settings', 'resize/960/680', 'click/left/100/201', settings_page='stage')
    for click, want in (('click/left/885/561', ('large', 'first', 'yellow')), ('click/left/798/561', ('large', 'first', 'warm')),
                        ('click/left/826/427', ('normal', 'first', 'warm')), ('click/left/790/495', ('normal', 'whole', 'warm'))):
        t.step = str(want)
        t.do(click)
        until(t, stream, 'stage', lambda s: look(s) == want)
    saved = json.loads(query(app.library, "select value from settings where key = 'stage_look'"))
    t.check(saved == {'text': 'normal', 'next': 'whole', 'color': 'warm'}, f'saved: {saved}')
    if not PIXELS:
        return
    warm = lambda p: p[2] > 200 and p[2] - p[0] > 50 and p[1] > 180
    chord = lambda p: p[0] > 150 and p[0] - p[2] > 70
    red = lambda p: p[2] > 170 and p[2] - p[1] > 70 and p[2] - p[0] > 70

    def preview(name: str) -> tuple[list, dict]:
        # A covered window on a Mac shows what it drew last, which a new size makes it draw.
        t.do('window/settings', 'resize/970/680', 'quiet/200', 'resize/960/680', 'quiet/200', settings_page='stage')
        rows = grab(t.app, f'preview-{name}', window='settings', size=(960, 680))[82:286]
        pixels = [list(zip(row[::3], row[1::3], row[2::3]))[276:644] for row in rows]
        return pixels, {kind: sum(map(seen, sum(pixels, []))) > 8 for kind, seen in (('warm', warm), ('chord', chord), ('red', red))}

    drawn = []
    for layout in ('lyrics', 'large', 'next', 'timer', 'chords', 'song', 'song_chords'):
        t.do(f'stage_menu/layout/{layout}')
        want = {'warm': layout != 'timer', 'chord': layout in ('chords', 'song_chords'), 'red': True}
        t.eventually(lambda: (shown := preview(layout))[1] == want and shown[0] not in drawn and not drawn.append(shown[0]),
                     f'the preview of {layout} is not {want}, or looks as another')


def s_stage_chart_in_view(t: Run) -> None:
    """*Chords* on the stage display with capitals, with more chords in a row than fit and with a long line without spaces:
    in every *Text size* and *Next slide*, each line and each chord is in the window. Counted in its pixels: rows of white
    words and of blue chords."""
    t.start()
    verse = lambda text: f'[Verse 1]\n{text}\n\n[Verse 2]\nHoly'
    import_song(t, 'Capitals', verse('\n'.join(['[G]WORTHY MY LORD AND [D]MY GOD NOW', '[G]WHO MAKES ME WHOLE [D]AND WOMEN'] * 2)))
    import_song(t, 'Nine', verse('[Gmaj7] [Cmaj7] [Em7] [Dsus4] [Gmaj7] [Cmaj7] [Em7] [D7] [G]\nHoly holy'))
    import_song(t, 'Twelve', verse('[Gmaj7] [Cmaj7] [Em7] [Dsus4] ' * 3 + '\nHoly holy'))
    import_song(t, 'Chinese', verse('[G]圣哉圣哉圣哉全能的主神清晨我众歌声穿云上达至尊圣哉\n[D]清晨我众歌声'))
    t.do('stage', wait={'stage_open': True})
    t.do('stage_menu/layout/chords')
    bar = 32 if sys.platform == 'darwin' else 0  # a picture of a Mac's window has its title bar
    looks = [(text, next_) for text in ('normal', 'large') for next_ in ('whole', 'first')]
    # The fewest rows of words and of chords that show all of it: Large, or a system's wider letters, may take more.
    # Capitals break their lines in a 4:3 window, and the Chinese line is one word wider than it.
    wide, square = (960, 540), (1024, 768)
    for song, (w, h), least in (('Capitals', wide, (4, 4)), ('Nine', wide, (1, 1)), ('Twelve', wide, (1, 2)),
                                ('Capitals', square, (4, 4)), ('Chinese', square, (2, 2))):
        t.do(f'song/{song}', 'next', live_ix=0)
        for text, next_ in looks:
            t.do(f'stage_menu/text/{text}', f'stage_menu/next/{next_}', 'window/stage', f'resize/{w}/{h + 1}', 'quiet/100',
                 f'resize/{w}/{h}', 'quiet/100')
            if not PIXELS:
                continue
            # The words now lie under the title's row and above the next slide's.
            shown = grab(t.app, f'chart-{song}-{w}-{text}-{next_}', window='stage', size=(w, h + bar))
            shown = shown[bar + round(h * 0.081):bar + round(h * (0.676 if next_ == 'whole' else 0.816))]
            pixels = [list(zip(row[::3], row[1::3], row[2::3])) for row in shown]  # blue, green, red
            words = [any(min(p) > 200 for p in row) for row in pixels]
            chords = [any(p[0] > 180 and p[0] - p[2] > 80 for p in row) for row in pixels]
            bands = lambda lit: sum(now and not before for before, now in zip([False] + lit, lit))
            seen = bands(words), bands(chords)
            t.check(seen[0] >= least[0] and seen[1] >= least[1], f'{song} at {w}x{h}, {text}, {next_}: {seen} rows of words and of chords, not {least}')
            edge = [p for row in pixels for p in row[:4] + row[-4:] if max(p) > 120]
            t.check(not edge, f'{song} at {w}x{h}, {text}, {next_}: cut at the side')


def s_stage_under_logo(t: Run) -> None:
    """The band keeps the words of the slide and of the next one while the audience sees the logo, and is told of the logo
    and of the test pattern. Before another item, NEXT is named by the item."""
    t.start('service,remote,logo')
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('item/1', 'next', text=VERSE[0])
    up = until(t, stream, 'stage', lambda s: s['now_slide']['lines'])
    t.do('logo', logo=True, text='')
    under = until(t, stream, 'stage', lambda s: s['badge'] == 'logo')
    t.check((under['now_slide'], under['next_slide']) == (up['now_slide'], up['next_slide']), f'under the logo: {under}')
    t.do('logo', 'last', live_ix=2)
    last = until(t, stream, 'stage', lambda s: s['next_section'] == 'Bilingual Hymn')
    t.check(last['next_item'] == 'Bilingual Hymn', f'after it comes {last["next_item"]}')
    t.do('action/operator::ShowTestPattern', test_pattern=True)
    test = until(t, stream, 'stage', lambda s: s['badge'] == 'test')
    t.check(test['now_slide'] == last['now_slide'], f'under the test pattern: {test}')


def s_stage_whole_song(t: Run) -> None:
    """*Whole song*: a stage screen gets every slide of the item on screen once, then only where
    it is. Loading the next item changes neither; a correction, the next item shown and a slide show that moves by
    itself do, and a countdown has no song."""
    t.start('songs,remote')
    song = {'id': 1, 'title': 'Two Verses', 'lyrics': '[Verse 1]\nHoly holy\n\n[Verse 2]\nWorthy worthy'}
    items = [{'kind': 'song', 'song_id': 1, 'title': 'Two Verses'}, {**custom('Notices', 'One\n\nTwo'), 'advance': 1},
             {'kind': 'countdown', 'label': 'Soon', 'minutes': 5}]
    import_service(t, 'Whole', items, songs=[song])
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('stage_menu/layout/song', 'item/1', 'next', live_item=1, text='Holy holy')
    whole = until(t, stream, 'song')
    t.check(whole['slides'] == [['Verse 1', [['Holy holy', False]]], ['Verse 2', [['Worthy worthy', False]]]], f'{whole}')
    until(t, stream, 'stage', lambda s: s['layout'] == 'song' and s['at'] == [whole['token'], 0])
    t.do('next', live_ix=1)
    until(t, stream, 'stage', lambda s: s['at'] == [whole['token'], 1])
    # The next item is loaded, not shown: the band keeps its song. Nothing to send by itself, so the language is.
    t.do('item/2', 'stage_menu/language/second', item=2, live_item=1)
    loaded = until(t, stream, 'stage', lambda s: s['language'] == 'second')
    t.check(loaded['at'] == [whole['token'], 1], f'loading the next item changed the song: {loaded["at"]}')
    t.do('item/1', 'next', 'edit/1', 'key/down', 'type/Ever ', 'key/secondary-s', editor=None, live_ix=0)
    edited = until(t, stream, 'song', lambda s: s['slides'][0][1] == [['Ever Holy holy', False]])
    until(t, stream, 'stage', lambda s: s['at'] == [edited['token'], 0])
    t.do('item/2', 'next', live_item=2)
    notices = until(t, stream, 'song')
    t.check([lines for _, lines in notices['slides']] == [[['One', False]], [['Two', False]]], f'{notices}')
    for ix in (0, 1, 0):
        until(t, stream, 'stage', lambda s: s['at'] == [notices['token'], ix])
    t.do('item/3', 'next', live_item=3)
    until(t, stream, 'stage', lambda s: s['at'] is None and s['countdown'])
    # New lines per slide wait for the next slide: the words up are no slide of the song any more, so none is lit.
    t.do('item/1', 'first', live_item=1, text='Ever Holy holy')
    until(t, stream, 'stage', lambda s: s['at'] is not None)
    t.do('edit/1', 'key/down', 'key/end', 'key/enter', 'type/lord of all', 'key/secondary-s', editor=None, text='Ever Holy holy\nlord of all')
    t.do('lines/1/1', text='Ever Holy holy\nlord of all')
    until(t, stream, 'stage', lambda s: s['at'] is None and 'lord of all' in json.dumps(s['now_slide']))
    t.do('first', text='Ever Holy holy')
    until(t, stream, 'stage', lambda s: s['at'] is not None and s['at'][1] == 0)
    t.do('clear', 'item/2', cleared=True, text='')
    until(t, stream, 'stage', lambda s: s['badge'] == 'cleared' and s['at'] is not None and 'Ever Holy holy' in json.dumps(s['now_slide']))


def s_stage_whole_song_chords(t: Run) -> None:
    """*Whole song, chords*, on the stage display and as a stage screen's page gets it: every slide
    of the song on screen with its chords, chord-only lines too, moved by the band's transpose; a chord corrected follows,
    the next item loaded changes nothing, and what has no chords shows its words."""
    t.start('songs,service,remote')
    song = {'id': 1, 'title': 'Chart', 'key': 'G',
            'lyrics': '[Verse 1]\n[G] [C]\n[G]Holy [C]holy\n\n[Chorus]\nLord of [D]all\n\n[Verse 2]\nNo chords here'}
    import_service(t, 'Band', [{'kind': 'song', 'song_id': 1, 'title': 'Chart'}, custom('Notices', '[G]One [C]two')], songs=[song])
    address, kept = remote_address(t), []
    stream = stage_events(address, kept)
    t.do('stage', wait={'stage_open': True})
    t.do('stage_menu/layout/song', 'item/1', 'next', text='Holy holy', wait={'stage_song': 'Holy holy'})
    words = lambda *parts: {'words': [[list(part)] for part in parts]}
    whole = until(t, stream, 'song')
    t.check(whole['slides'][0][:3] == ['Verse 1', [['Holy holy', False]], [{'chords': ['G', 'C']}, words(('G', 'Holy'), ('C', 'holy'))]],
            f'a device may choose the chords by itself: {whole["slides"][0]}')
    t.check(whole['slides'][1][2] == [words(('', 'Lord'), ('', 'of'), ('D', 'all'))], f'{whole["slides"][1]}')
    t.check(whole['slides'][2] == ['Verse 2', [['No chords here', False]]], f'{whole["slides"][2]}')
    t.do('stage_menu/layout/song_chords', wait={'stage_song': '[G] [C]\n[G]Holy [C]holy'})
    until(t, stream, 'stage', lambda s: s['layout'] == 'song_chords' and s['at'] == [whole['token'], 0])
    t.check(query(t.app.dir / 'library.db', "select value from settings where key = 'stage_layout'") == 'song_chords', 'not saved')
    # A semitone up from G is Ab: flats, as Chords spells them.
    t.do('stage_menu/transpose/1', text='Holy holy', wait={'stage_song': '[Ab] [Db]\n[Ab]Holy [Db]holy'})
    moved = until(t, stream, 'song')
    t.check(moved['slides'][0][2][0] == {'chords': ['Ab', 'Db']} and moved['slides'][1][2][0]['words'][2] == [['Eb', 'all']], f'{moved["slides"]}')
    t.check(moved['token'] != whole['token'], 'the page would keep the old chords')
    until(t, stream, 'stage', lambda s: s['at'] == [moved['token'], 0] and s['transpose'] == 1)
    # The next item is loaded, not shown. Nothing to send by itself, so the language is, which leaves the chords alone.
    t.do('item/2', 'stage_menu/language/second', item=2, live_item=1)
    loaded = until(t, stream, 'stage', lambda s: s['language'] == 'second')
    t.check(loaded['at'] == [moved['token'], 0], f'loading the next item changed the song: {loaded["at"]}')
    t.do('stage_menu/transpose/0', live_item=1, wait={'stage_song': '[G] [C]\n[G]Holy [C]holy'})
    t.do('item/1', 'last', text='No chords here', wait={'stage_song': 'No chords here'})
    t.do('edit/1', 'key/down', 'key/down', 'key/end', 'type/[D]', 'key/secondary-s', editor=None)
    edited = until(t, stream, 'song', lambda s: s['slides'][0][2][1] == {'words': [[['G', 'Holy']], [['C', 'holy'], ['D', '']]]})
    until(t, stream, 'stage', lambda s: s['at'] == [edited['token'], 2])
    t.do('item/2', 'next', text='[G]One [C]two', wait={'stage_song': '[G]One [C]two'})
    notices = until(t, stream, 'song')
    t.check(notices['slides'] == [['', [['[G]One [C]two', False]]]], f'{notices["slides"]}')
    t.do('key/secondary-t', 'type/Welcome', 'key/enter', text='Welcome', wait={'stage_song': None})
    until(t, stream, 'stage', lambda s: s['at'] is None and s['layout'] == 'song_chords')


def s_stage_item_choices(t: Run) -> None:
    """A service item's own note for the band and stage layout: the stage has them while it is on
    screen, also while the operator has something else ready or another service open. No phone, stream or page of words
    gets the note, and nothing at all gets the operator's own."""
    t.start('service,remote')
    item = lambda title, **own: {**custom(title, f'Slide {title}'), **own}
    import_service(t, 'Choices', [
        item('A', note='For me alone', band_note='Capo 2', stage_layout='large'), item('B', stage_layout='hologram'), item('C')])
    address, kept, heard = remote_address(t), [], []

    def recorded(stream):
        for event in stream:
            heard.append(event)
            yield event

    stage = recorded(stage_events(address, kept))
    with phone_stream(address) as signed_in, words_stream(address, 'for=stream') as video:
        t.do('item/1', item=1, live_ix=None)
        until(t, stage, 'note', lambda note: note == 'Capo 2')
        t.do('next', live_item=1)
        until(t, stage, 'stage', lambda s: s['layout'] == 'large' and s['title'] == 'A')

        def stays(*lines: str) -> None:
            """After `lines` the stage is still A's. They change nothing on it, so the language is, for an event to wait for."""
            at, language = len(heard), 'second' if len(lines) == 1 else 'first'
            t.do(*lines, f'stage_menu/language/{language}', text='Slide A')
            now = until(t, stage, 'stage', lambda s: s['language'] == language)
            t.check(now['layout'] == 'large', f'{lines}: the layout turned to {now["layout"]}')
            t.check(not [e for e in heard[at:] if e[0] == 'note'], f'{lines}: the note changed')

        stays('item/2')
        stays('item/1', 'service/QA Service')
        t.do('service/Choices', 'item/2', 'next', text='Slide B')
        until(t, stage, 'note', lambda note: note == '')
        until(t, stage, 'stage', lambda s: s['layout'] == 'lyrics' and s['title'] == 'B')
        # In its editor, after the text: the theme, how it advances, the note, the one for the band and the stage layout.
        t.do('edit/2', *TO_SLIDE_TEXT, *['key/tab'] * 4, 'type/Twice', 'key/secondary-s', editor=None, live_item=2)
        until(t, stage, 'note', lambda note: note == 'Twice')
        t.do('edit/2', *TO_SLIDE_TEXT, *['key/tab'] * 5, 'key/enter', *['key/down'] * 5, 'key/enter', 'key/secondary-s', editor=None, live_item=2)
        until(t, stage, 'stage', lambda s: s['layout'] == 'timer')
        t.do('item/3', 'next', text='Slide C')
        until(t, stage, 'stage', lambda s: s['layout'] == 'lyrics' and s['title'] == 'C')
        for name, stream, last in (('phone', signed_in, 'stage'), ('video stream', video, 'stream')):
            for got, data in events(stream):
                t.check(got != 'note' and 'Capo 2' not in data and 'Twice' not in data, f'the {name} got the note: {got} {data}')
                t.check('For me alone' not in data, f"the {name} got the operator's note: {got}")
                if got == last and 'Slide C' in data:
                    break
    t.check(not [e for e in heard if 'For me alone' in e[1]], "the stage got the operator's note")


REMOTE_PIN = '123456'


def remote_address(t: Run) -> tuple[str, int]:
    t.step = 'remote on'
    host, port = t.app.wait([('remote_url', False, None)])['remote_url'].removeprefix('http://').split(':')
    return host, int(port)


def phone(address: tuple[str, int], body: dict, pin: str | None = REMOTE_PIN) -> tuple[int, dict]:
    """A phone's command, as remote.js sends it: (status, answer)."""
    connection = http.client.HTTPConnection(*address, timeout=10)
    headers = {'Content-Type': 'application/json', **({'X-Pin': pin} if pin is not None else {})}
    try:
        connection.request('POST', '/remote/api', json.dumps(body), headers)
        response = connection.getresponse()
        return response.status, json.loads(response.read() or b'{}')
    finally:
        connection.close()


def phone_stream(address: tuple[str, int], pin: str = REMOTE_PIN, key: str | None = None) -> socket.socket:
    """A phone's event stream as remote.js opens it: `hello` with the PIN gives the stream key, which the stream
    carries (never the PIN). With `key`, that key as it is."""
    if key is None:
        status, answer = phone(address, {'cmd': 'hello'}, pin)
        key = (answer.get('data') or {}).get('key', '') if status == 200 else ''
    screen = socket.create_connection(address, timeout=10)
    screen.sendall(f'GET /events?key={key} HTTP/1.1\r\nHost: phone\r\nAccept: text/event-stream\r\n\r\n'.encode())
    return screen


def until(t: Run, stream, name: str, ok=lambda data: True) -> dict:
    """The next `name` event whose data passes `ok` (events in between are skipped)."""
    t.step = f'{t.step} → {name} event'
    for got, data in stream:
        if got == name and ok(json.loads(data)):
            return json.loads(data)
    raise Failed(f'the stream ended before a {name} event')


def s_remote_pin(t: Run) -> None:
    """The phone remote's sign-in: a wrong or missing PIN is refused, the right one lets a
    phone in and its stream counts as a phone; five wrong ones hold the address back with the time to wait."""
    t.start('songs,remote')
    address = remote_address(t)
    t.step = 'wrong PIN'
    status, answer = phone(address, {'cmd': 'hello'}, '000000')
    t.check(status == 401 and answer == {'ok': False, 'error': 'pin'}, f'a wrong PIN got {status} {answer}')
    status, answer = phone(address, {'cmd': 'next'}, None)
    t.check(status == 401, f'no PIN got {status} {answer}')
    t.expect(live_ix=None)
    t.step = 'wrong stream key'
    # Never a guess at the PIN: twenty wrong keys, and the right PIN still gets in at once.
    for n in range(20):
        with phone_stream(address, key=f'{n:032x}') as refused:
            head = refused.recv(200)
            t.check(head.startswith(b'HTTP/1.1 401 '), f'a wrong key opened a stream: {head[:40]!r}')
    t.step = 'PIN in the address'
    # As a page on another site can send it (an <img>): a screen's stream at most, never a phone's.
    with socket.create_connection(address, timeout=10) as screen:
        screen.sendall(f'GET /events?pin={REMOTE_PIN} HTTP/1.1\r\nHost: tv\r\n\r\n'.encode())
        t.app.wait({'remote_screens': 1, 'remote_phones': 0})
    t.app.wait({'remote_screens': 0})
    t.step = 'right PIN'
    status, answer = phone(address, {'cmd': 'hello'})
    key = (answer.get('data') or {}).get('key', '')
    t.check(status == 200 and answer.get('ok') is True and len(key) == 32, f'the right PIN got {status} {answer}')
    with phone_stream(address) as signed_in:
        until(t, events(signed_in), 'live')
        t.app.wait({'remote_phones': 1, 'remote_screens': 0})
    t.app.wait({'remote_phones': 0})
    t.step = 'five wrong'
    for _ in range(4):
        phone(address, {'cmd': 'hello'}, '000001')
    status, answer = phone(address, {'cmd': 'hello'}, '000001')
    t.check(status == 429 and answer.get('error') == 'blocked' and 0 < answer.get('wait', 0) <= 60, f'{status} {answer}')
    status, answer = phone(address, {'cmd': 'hello'})
    t.check(status == 429, f'a blocked address got in with the right PIN: {status} {answer}')


def s_remote_phone(t: Run) -> None:
    """A phone runs the service: Next and a slide jump reach the output and the phone's
    stream, an old token or list version is refused as stale, moving, removing and Undo change the open service,
    and the output lock refuses what changes the screen. A slide is only called live while the audience sees it."""
    t.start('window,service,remote')
    address = remote_address(t)
    ok = lambda body: phone(address, body)
    with phone_stream(address) as signed_in:
        stream = events(signed_in)
        service = until(t, stream, 'service', lambda s: len([r for r in s['rows'] if r['number']]) == 4)
        ids = {row['title']: row['id'] for row in service['rows']}
        t.do('item/1', item_title='Amazing Grace', slides=3, live_ix=None)
        slides = until(t, stream, 'slides', lambda s: s['title'] == 'Amazing Grace')
        t.step = 'next'
        t.check(ok({'cmd': 'next'}) == (200, {'ok': True}), 'next was refused')
        t.app.wait({'live_ix': 0, 'text': VERSE[0]})
        off = lambda why, hidden=False: until(t, stream, 'live', lambda live: (live['live'], live['off'], live['hidden']) == (0, why, hidden))
        t.check(off('hidden', True)['token'] == slides['token'], 'the slide is of another list')
        t.step = 'why the audience does not see it'
        t.do('output', wait={'outputs_open': 1})
        off(None)
        for command, why in (('clear', 'cleared'), ('black', 'black')):
            t.do(command)
            off(why)
            t.do(command)
            off(None)
        t.do('output', wait={'outputs_open': 0})
        off('hidden', True)
        t.do('action/operator::TogglePractice', wait={'practice': True})
        until(t, stream, 'live', lambda live: (live['off'], live['hidden']) == ('practice', True))
        t.do('action/operator::TogglePractice', practice=False)
        t.do('item/1', 'next', live_ix=0, text=VERSE[0])
        t.step = 'slide jump'
        t.check(ok({'cmd': 'slide', 'index': 2, 'token': slides['token']}) == (200, {'ok': True}), 'the jump was refused')
        t.app.wait({'live_ix': 2, 'text': VERSE[2]})
        until(t, stream, 'live', lambda live: live['live'] == 2)
        status, answer = ok({'cmd': 'slide', 'index': 1, 'token': slides['token'] ^ 1})
        t.check(answer == {'ok': False, 'error': 'stale'}, f'an old token got {status} {answer}')
        status, answer = ok({'cmd': 'slide', 'index': 3, 'token': slides['token']})
        t.check(answer == {'ok': False, 'error': 'stale'}, f'a slide past the end got {status} {answer}')
        t.expect(live_ix=2)
        t.step = 'marks'
        marks = lambda **want: until(t, stream, 'live', lambda live: {k: live[k] for k in want} == want)
        t.do('item/2', 'next', live_item=2)
        marks(item=ids['Bilingual Hymn'], resume=ids['Bilingual Hymn'], up_next=None, live=0, went_back=False)
        t.check(ok({'cmd': 'previous'}) == (200, {'ok': True}), 'previous was refused')
        t.app.wait({'item': 1, 'cue_ix': 2, 'live_item': 2})
        marks(item=ids['Bilingual Hymn'], resume=ids['Amazing Grace'], live=None, next=2, went_back=True)
        t.check(ok({'cmd': 'previous'}) == (200, {'ok': True}), 'previous was refused')
        t.app.wait({'live_ix': 2, 'live_item': 1, 'text': VERSE[2]})
        marks(item=ids['Amazing Grace'], live=2, next=None, went_back=False)
        t.step = 'move'
        version = service['version']
        t.check(ok({'cmd': 'move', 'id': ids['Amazing Grace'], 'by': 1, 'version': version}) == (200, {'ok': True}),
                'the move was refused')
        service = until(t, stream, 'service', lambda s: s['version'] != version)
        t.do('item/1', item_title='Bilingual Hymn')
        status, answer = ok({'cmd': 'move', 'id': ids['Amazing Grace'], 'by': -1, 'version': version})
        t.check(answer == {'ok': False, 'error': 'stale'}, f'an old list version got {status} {answer}')
        t.step = 'remove'
        status, answer = ok({'cmd': 'remove', 'id': ids['Welcome'], 'version': service['version']})
        t.check(status == 200 and answer.get('ok') is True and 'removal' in answer.get('data', {}), f'{status} {answer}')
        t.app.wait({'service_items': 3})
        service = until(t, stream, 'service', lambda s: ids['Welcome'] not in [r['id'] for r in s['rows']])
        t.step = 'undo'
        t.check(ok({'cmd': 'undo', 'removal': answer['data']['removal']}) == (200, {'ok': True}), 'undo was refused')
        t.app.wait({'service_items': 4})
        service = until(t, stream, 'service', lambda s: 'Welcome' in [r['title'] for r in s['rows']])
        t.check({row['title']: row['id'] for row in service['rows']} == ids, 'undo gave the item another id')
        status, answer = ok({'cmd': 'undo', 'removal': answer['data']['removal']})
        t.check(answer == {'ok': False, 'error': 'not_found'}, f'a second undo got {status} {answer}')
        t.step = 'load'
        t.check(ok({'cmd': 'load', 'id': ids['Welcome'], 'version': service['version']}) == (200, {'ok': True}),
                'the load was refused')
        t.app.wait({'item_title': 'Welcome', 'cue_ix': 0, 'live_ix': None, 'text': VERSE[2]})
        t.step = 'locked'
        t.do('lock', locked=True)
        until(t, stream, 'live', lambda live: live['locked'])
        status, answer = ok({'cmd': 'next'})
        t.check(answer == {'ok': False, 'error': 'locked'}, f'next while locked got {status} {answer}')
        t.check(ok({'cmd': 'black'}) == (200, {'ok': True}), 'black was refused while locked')
        t.app.wait({'black': True})
        t.expect(live_ix=None, text=VERSE[2], locked=True)


def countdown_left(state: dict) -> int:
    """The seconds a live countdown shows."""
    minutes, seconds = state['text'].split(':')
    return int(minutes) * 60 + int(seconds)


def s_removed_item_ids(t: Run) -> None:
    """An item taken out of the service keeps its id to itself: one added after it has neither its countdown's clock nor
    the edits of an open editor, and each Undo brings back its own item, still the one on screen or loaded. A phone's
    changes leave the computer's selection alone."""
    t.start('service,remote')
    address = remote_address(t)
    countdown = {'kind': 'countdown', 'label': 'Doors', 'minutes': 5, 'theme_id': None}
    import_service(t, 'Ids', [custom('One', 'First'), custom('Two', 'Second'), countdown])

    def rows() -> dict:
        with phone_stream(address) as screen:
            return until(t, events(screen), 'service')

    def ok(body: dict) -> dict:
        status, answer = phone(address, body)
        t.check(status == 200 and answer.get('ok') is True, f'{body} got {status} {answer}')
        return answer.get('data') or {}

    t.step = 'the songs'
    song = next(s['id'] for s in ok({'cmd': 'find_songs', 'text': ''}) if s['title'] == 'Amazing Grace')
    t.do('item/3', 'next', live_item=3, live_item_title='Doors')
    t.do('item/1', 'next', 'item/3', 'key/backspace', service_items=2, text='First')
    ok({'cmd': 'song', 'id': song, 'to': 'add'})
    t.do('item/3', 'next', item_title='Amazing Grace', live_ix=0, text=VERSE[0])
    t.do('item/2', 'next', text='Second')
    t.do('item/3', 'key/backspace', 'item/2', 'edit/2', *TO_SLIDE_TEXT, 'type/Oh ', editor='item', service_items=2)
    service = rows()
    ids = {row['title']: row['id'] for row in service['rows']}
    removal = ok({'cmd': 'remove', 'id': ids['Two'], 'version': service['version']})['removal']
    ok({'cmd': 'song', 'id': song, 'to': 'add'})
    t.do('key/secondary-s', editor=None, service_items=3, item_title='Two', text='Oh Second')
    t.check('Amazing Grace' in [row['title'] for row in rows()['rows']], 'the edited slide replaced the song')
    ok({'cmd': 'undo', 'removal': removal})
    t.app.wait({'service_items': 4, 'text': 'Oh Second', 'item_title': 'Two'})
    told = {'note': 'Stand', 'planned_minutes': 4, 'band_note': 'Capo 2', 'stage_layout': 'timer'}
    song_item = {'kind': 'song', 'song_id': 7, 'title': 'Amazing Grace'}
    import_service(t, 'Told', [{**custom('Two', 'Second'), **told}, {**song_item, **told}, custom('End', 'Last')],
                   songs=[{'id': 7, 'title': 'Amazing Grace', 'lyrics': SONGS['Amazing Grace']}])
    was_told = lambda title: [{key: row.get(key) for key in told} for row in service_rows(t.app) if row['title'] == title]
    t.do('item/1', 'edit/1', *TO_SLIDE_TEXT, 'type/Oh ', editor='item')
    service = rows()
    ok({'cmd': 'remove', 'id': next(row['id'] for row in service['rows'] if row['title'] == 'Two'), 'version': service['version']})
    t.do('key/secondary-s', editor=None, service_items=3)
    t.check(was_told('Two') == [told], f'the slide added again was told {was_told("Two")}')
    number = [row['title'] for row in service_rows(t.app)].index('Amazing Grace') + 1
    t.do(f'item/{number}', 'key/backspace', service_items=2, item=None)
    t.do('header/add', service_items=3, item_title='Amazing Grace')
    t.check(was_told('Amazing Grace') == [told], f'the song put back was told {was_told("Amazing Grace")}')
    import_service(t, 'Pair', [custom('A', 'Slide A'), custom('B', 'Slide B'), custom('C', 'Slide C')])
    service = rows()
    ids = {row['title']: row['id'] for row in service['rows']}
    t.do('item/1', 'next', text='Slide A')
    first = ok({'cmd': 'remove', 'id': ids['A'], 'version': service['version']})['removal']
    t.do('item/1', 'next', item_title='B', text='Slide B')
    ok({'cmd': 'remove', 'id': ids['B'], 'version': rows()['version']})
    t.app.wait({'service_items': 1, 'item': None, 'live_item': None, 'item_title': 'B'})
    ok({'cmd': 'undo', 'removal': first})
    t.app.wait({'service_items': 2, 'item': None, 'live_item': None, 'item_title': 'B'})
    t.do('item/1', item_title='A', cue_ix=0)
    t.do('previous', item=None, item_title='B', live_ix=0)
    t.do('item/2', item_title='C')
    service = rows()
    ok({'cmd': 'move', 'id': ids['A'], 'by': 1, 'version': service['version']})
    t.do('key/backspace', service_items=1)
    t.do('item/1', item_title='A')
    # With nothing selected there, a phone's Remove and Undo select nothing: Backspace takes no other item along.
    t.do('service/Ids', 'service/Pair', service_items=1)
    service = rows()
    removal = ok({'cmd': 'remove', 'id': ids['A'], 'version': service['version']})['removal']
    ok({'cmd': 'undo', 'removal': removal})
    t.app.wait({'service_items': 1})
    t.do('service/QA Service', 'service/Ids', service_items=4)
    service = rows()
    removal = ok({'cmd': 'remove', 'id': service['rows'][0]['id'], 'version': service['version']})['removal']
    t.do('key/backspace', service_items=3)
    ok({'cmd': 'undo', 'removal': removal})
    t.do('key/backspace', service_items=4)


def s_countdown_runs_on(t: Run) -> None:
    """A countdown on screen keeps its time when Previous goes back to it: after another service was opened, and after it
    was taken out."""
    app = t.start('service,remote')
    countdown = {'kind': 'countdown', 'label': 'Doors', 'minutes': 5, 'theme_id': None}
    import_service(t, 'Doors', [countdown, custom('Notice', 'Hello')])
    t.do('item/1', 'next', live_item=1)
    t.step = 'ticking'
    time.sleep(2.2)
    runs = lambda state: t.check(countdown_left(state) < 299, f'the countdown started over: {state["text"]}')
    t.do('service/QA Service', 'item/1', item_title='Amazing Grace', live_ix=None)
    runs(t.do('previous', 'song_themes/Light', item_title='Doors', live_ix=0))
    t.step = 'it ticks on'
    was = app.state()['text']
    app._poll(lambda s: s['text'] != was, 3, 'the countdown froze')
    t.do('service/Doors', item=1, live_item=1)
    t.do('item/1', 'key/backspace', 'item/1', item_title='Notice', live_ix=None)
    runs(t.do('previous', 'song_themes/', item_title='Doors', live_ix=0))
    was = app.state()['text']
    app._poll(lambda s: s['text'] != was, 3, 'the countdown froze')


def s_countdown_restart(t: Run) -> None:
    """*Restart* starts the countdown on screen over, also under the logo, with the length saved since; it ticks on."""
    app = t.start('service,logo')
    countdown = {'kind': 'countdown', 'label': 'Doors', 'minutes': 5, 'theme_id': None}
    import_service(t, 'Doors', [countdown, custom('Notice', 'Hello')])
    def full(state: dict, seconds: int = 300) -> None:
        t.check(countdown_left(state) >= seconds - 1, f'the countdown did not start over: {state["text"]}')
        was = state['text']
        app._poll(lambda s: s['text'] != was, 3, 'the countdown froze')
    t.do('item/1', 'next', live_item=1)
    time.sleep(2.2)
    full(t.do('header/restart', live_item=1, live_ix=0))
    time.sleep(2.2)
    t.do('logo', logo=True, text='')
    t.do('header/restart', logo=True, text='')
    full(t.do('logo', logo=False, live_item=1, live_ix=0))
    full(t.do('song_themes/Light', 'header/restart', live_ix=0))
    t.do('edit/1', *['key/tab'] * 2, 'key/secondary-a', 'type/8', 'key/secondary-s', editor=None)
    full(t.do('header/restart', live_ix=0), 480)


def s_service_reopened(t: Run) -> None:
    """Looking at another service and coming back: the item on screen is still that service's, so a corrected slide goes
    up, Next goes on to the item after it and so does `]`. The other service's items are not its next ones."""
    t.start('service')
    import_service(t, 'Here', [custom('One', 'First'), custom('Two', 'Second'), custom('Three', 'Third')])
    t.do('item/2', 'next', live_item=2, text='Second')
    t.do('service/QA Service', item=None, live_item=None, item_title='Two', live_ix=0)
    t.do('next', item_title='Two', live_ix=0, text='Second')
    t.do('service/Here', item=2, live_item=2, live_ix=0)
    t.do('edit/2', *TO_SLIDE_TEXT, 'type/Oh ', 'key/secondary-s', text='Oh Second', item=2)
    t.do('next', item=3, cue_ix=0, text='Oh Second')
    t.do('previous', item=2, live_ix=0)
    t.do('service/QA Service', 'song/Amazing Grace', 'service/Here', 'item/next', item=3)


def s_service_elsewhere(t: Run) -> None:
    """With another service open, a correction of an item, its theme or its second translation is saved where the item
    is, and *Add to service* in the slide header puts a copy in the open one: the place in the first stays."""
    app = t.start('service,bible')
    seed_bible(app, 'Second', [(43, 'John', 3, {16: 'Second sixteen'})])
    t.do(f'import/{app.dir / "seed" / "Second.xml"}', wait={'bibles': 2})
    stored = lambda title: query(app.library, 'SELECT data FROM service_items JOIN services ON services.id = service_id '
                                              f"WHERE services.name = 'Here' AND data LIKE '%{title}%'")
    import_service(t, 'Here', [custom('One', 'First'), custom('Two', 'Secnod'), custom('Three', 'Third')])
    import_service(t, 'There', [custom('Other', 'Other')])
    t.do('service/Here', 'item/2', 'next', live_item=2, text='Secnod')
    t.do('edit/2', 'service/There', *TO_SLIDE_TEXT, 'key/secondary-a', 'type/Second', editor='item')
    t.do('key/secondary-s', editor=None, service_items=1, text='Second', live_ix=0)
    t.check('Second' in (stored('Two') or ''), f'the correction was not saved: {stored("Two")}')
    t.do('next', item_title='Two', live_ix=0, text='Second')
    t.do('service/Here', item=2, live_item=2, service_items=3)
    t.do('next', item=3, cue_ix=0, text='Second')
    t.do('service/QA Service', 'item/1', 'next', live_item=1, text=VERSE[0])
    t.do('service/There', 'header/add', service_items=2, item=None, live_item=None, item_title='Amazing Grace')
    t.do('service/QA Service', item=1, live_item=1, service_items=4)
    t.do('last', 'next', item=2, cue_ix=0)
    passage = lambda state: t.check(state['item_title'].startswith('John'), f'no passage: {state["item_title"]}')
    passage(t.do('bible/jn 3:16', 'service/Here', 'header/add', service_items=4))
    passage(t.do('item/4', 'service/There', 'second_bible/QAV', item=None))
    saved = json.loads(stored('John'))
    t.check(saved['second_bible_id'] is not None, f'the second translation was not saved: {saved}')


def s_second_bible_waits(t: Run) -> None:
    """Another second translation, or none, for the passage on screen waits for the next slide, whatever restyles the
    output before it."""
    t.start('bible')
    seed_bible(t.app, 'Second', [(43, 'John', 3, {16: 'Second sixteen', 17: 'Second seventeen'})])
    t.do(f'import/{t.app.dir / "seed" / "Second.xml"}', wait={'bibles': 2})
    t.do('second_bible/', 'bible/jn 3:16', 'next', caption='John 3:16 (Second)', text='Second sixteen', second_text=None)
    t.do('second_bible/QAV', 'lock', 'lock', caption='John 3:16 (Second)', second_text=None)
    t.do('next', text='Second seventeen', second_text=VERSES[2][3][17])
    t.do('second_bible/', 'lock', 'lock', second_text=VERSES[2][3][17])
    t.do('previous', text='Second sixteen', second_text=None)


@alone
def s_nowhere_to_go(t: Run) -> None:
    """Next on the last slide with nothing after it, and Previous on the first, leave the slide on screen as it is (a
    video in it plays on). Esc twice brings back the words also with another item loaded in between. In front: a covered
    window draws no slide change to its end."""
    t.start('logo,service', front=True)
    before = t.do('song/Amazing Grace', 'last', live_ix=2, text=VERSE[2], wait={'slides_moving': False, 'slide_frame': 2})
    after = t.do('next', live_ix=2, text=VERSE[2])
    t.check(counted(before, after)['slides'] == 0, 'Next at the end showed the slide again')
    before = t.do('first', live_ix=0, wait={'slides_moving': False, 'slide_frame': 0})
    t.check(counted(before, t.do('previous', live_ix=0))['slides'] == 0, 'Previous at the start showed the slide again')
    t.do('logo', logo=True, text='')
    t.do('previous', logo=False, live_ix=0, text=VERSE[0])
    t.do('clear', 'item/2', item=2, cleared=True, live_ix=None, text='')
    t.do('clear', cleared=False, text=VERSE[0], item_title='Amazing Grace', live_ix=0)


def s_remote_bible(t: Run) -> None:
    """The phone's Bible tab: a typed reference and words are found, Show puts the verse on
    screen in one step, + verse grows it, Add puts the passage at the end of a service, and the lock refuses Show."""
    t.start('bible,remote')
    address = remote_address(t)
    ok = lambda body: phone(address, body)
    with phone_stream(address) as signed_in:
        bible = until(t, events(signed_in), 'bible', lambda b: b['id'] is not None)['id']
    t.step = 'reference'
    status, answer = ok({'cmd': 'find_verses', 'bible': bible, 'text': 'jn 3 16'})
    found = answer.get('data', {}).get('reference') or {}
    t.check(status == 200 and found.get('label') == 'John 3:16' and found.get('count') == 17, f'{status} {answer}')
    t.step = 'words'
    status, answer = ok({'cmd': 'find_verses', 'bible': bible, 'text': 'shepherd'})
    hits = [v['label'] for v in answer.get('data', {}).get('verses', [])]
    t.check(hits == ['Psalms 23:1'], f'{status} {answer}')
    t.step = 'show'
    passage = {'cmd': 'passage', 'bible': bible, 'book': 43, 'chapter': 3, 'start': 16, 'end': None}
    t.check(ok({**passage, 'to': 'show'}) == (200, {'ok': True}), 'show was refused')
    t.app.wait({'item_title': 'John 3', 'live_ix': 0, 'caption': 'John 3:16 (QAV)', 'text': VERSES[2][3][16]})
    t.step = 'more verse'
    t.check(ok({'cmd': 'more_verse'}) == (200, {'ok': True}), '+ verse was refused')
    t.app.wait({'caption': 'John 3:16–17 (QAV)'})
    t.step = 'list'
    status, answer = ok({'cmd': 'find_verses', 'bible': bible, 'text': 'jn 3:16,17'})
    found = answer.get('data', {}).get('reference') or {}
    t.check(found.get('label') == 'John 3:16, 17' and found.get('more') == [[3, 17, 17]], f'{status} {answer}')
    t.check(ok({**passage, 'more': found['more'], 'to': 'show'}) == (200, {'ok': True}), 'show of a list was refused')
    t.app.wait({'item_title': 'John 3:16, 17', 'live_ix': 0, 'caption': 'John 3:16 (QAV)'})
    t.check(ok({**passage, 'more': [[3, 19, 19]], 'to': 'show'})[1] == {'ok': False, 'error': 'not_found'}, 'a missing part was shown')
    t.check(ok({**passage, 'more': [[3, 2, 2]], 'to': 'show'})[0] == 400, 'parts out of order were a command')
    ok({**passage, 'end': 17, 'to': 'show'})
    t.app.wait({'item_title': 'John 3', 'caption': 'John 3:16–17 (QAV)'})
    t.step = 'past the end'
    # John 3 has 17 verses here: no verse 1 stands in for verse 40, on the phone or through a link.
    for to in ('show', 'load', 'add'):
        status, answer = ok({**passage, 'start': 40, 'end': 45, 'to': to})
        t.check(answer == {'ok': False, 'error': 'not_found'}, f'{to} past the end got {status} {answer}')
    status, answer = ok({**passage, 'chapter': 9, 'start': None, 'to': 'add'})
    t.check(answer == {'ok': False, 'error': 'not_found'}, f'add of a missing chapter got {status} {answer}')
    t.do('bible/John 3:40', item_title='John 3', live_ix=0, caption='John 3:16–17 (QAV)', service_items=0)
    t.step = 'add'
    status, answer = ok({**passage, 'start': 1, 'book': 19, 'chapter': 23, 'end': 2, 'to': 'add'})
    t.check(status == 200 and answer.get('ok') is True and 'service' in answer.get('data', {}), f'{status} {answer}')
    t.app.wait({'service_items': 1})
    t.expect(item_title='John 3', caption='John 3:16–17 (QAV)')
    t.step = 'locked'
    t.do('lock', locked=True)
    status, answer = ok({**passage, 'book': 19, 'chapter': 23, 'start': 1, 'to': 'show'})
    t.check(answer == {'ok': False, 'error': 'locked'}, f'show while locked got {status} {answer}')
    t.check(ok({**passage, 'book': 19, 'chapter': 23, 'start': 1, 'to': 'load'}) == (200, {'ok': True}), 'load was refused')
    t.app.wait({'item_title': 'Psalms 23', 'cue_ix': 0})
    t.expect(caption='John 3:16–17 (QAV)', locked=True)
    status, answer = ok({**passage, 'bible': bible + 1, 'to': 'load'})
    t.check(answer == {'ok': False, 'error': 'stale'}, f'another translation got {status} {answer}')


def s_remote_songs(t: Run) -> None:
    """The phone's Songs tab: an empty search lists the songs, a word finds one, Load cues
    it for the phone's Next, Show puts the first slide on screen in one step, Add appends it, and the lock refuses Show."""
    t.start('songs,remote')
    address = remote_address(t)
    ok = lambda body: phone(address, body)
    t.step = 'search'
    status, answer = ok({'cmd': 'find_songs', 'text': ''})
    titles = [s['title'] for s in answer.get('data', [])]
    t.check(titles == ['Amazing Grace', 'Doxology', 'Lantern Road'], f'{status} {answer}')
    status, answer = ok({'cmd': 'find_songs', 'text': 'lantern'})
    songs = answer.get('data', [])
    t.check([s['title'] for s in songs] == ['Lantern Road'] and songs[0]['line'] == 'The lantern road runs to the sea',
            f'{status} {answer}')
    ids = {s['title']: s['id'] for s in ok({'cmd': 'find_songs', 'text': ''})[1]['data']}
    t.step = 'load, then next'
    t.check(ok({'cmd': 'song', 'id': ids['Lantern Road'], 'to': 'load'}) == (200, {'ok': True}), 'load was refused')
    t.app.wait({'item_title': 'Lantern Road', 'cue_ix': 0, 'live_ix': None})
    t.check(ok({'cmd': 'next'}) == (200, {'ok': True}), 'next was refused')
    t.app.wait({'live_ix': 0, 'text': 'The lantern road runs to the sea'})
    t.step = 'show'
    t.check(ok({'cmd': 'song', 'id': ids['Amazing Grace'], 'to': 'show'}) == (200, {'ok': True}), 'show was refused')
    t.app.wait({'item_title': 'Amazing Grace', 'live_ix': 0, 'text': VERSE[0]})
    t.step = 'add'
    status, answer = ok({'cmd': 'song', 'id': ids['Doxology'], 'to': 'add'})
    t.check(status == 200 and answer.get('ok') is True, f'{status} {answer}')
    t.app.wait({'service_items': 1})
    t.expect(item_title='Amazing Grace', live_ix=0)
    status, answer = ok({'cmd': 'song', 'id': 99999, 'to': 'load'})
    t.check(answer == {'ok': False, 'error': 'not_found'}, f'a gone song got {status} {answer}')
    t.step = 'locked'
    t.do('lock', locked=True)
    status, answer = ok({'cmd': 'song', 'id': ids['Doxology'], 'to': 'show'})
    t.check(answer == {'ok': False, 'error': 'locked'}, f'show while locked got {status} {answer}')
    t.expect(item_title='Amazing Grace', live_ix=0, text=VERSE[0])


def s_remote_tools(t: Run) -> None:
    """A phone's Tools tab: it starts and pauses the sermon timer as ⇧⌘T does,
    sends and clears the stage message; it has no command for an audience message; the output lock refuses the
    overlay and leaves the timers and the stage message alone."""
    t.start('remote')
    address = remote_address(t)
    ok = lambda body: phone(address, body)
    with phone_stream(address) as signed_in:
        stream = events(signed_in)
        tools = until(t, stream, 'tools')
        t.check('messages' not in tools and tools['overlay'] is False and tools['max_text'] == 100, f'{tools}')
        t.step = 'start the sermon timer'
        t.check(ok({'cmd': 'start_timer', 'timer': 'sermon'}) == (200, {'ok': True}), 'start was refused')
        t.app.wait({'sermon_timer': 'running', 'service_timer': None})
        until(t, stream, 'stage', lambda s: 'from' in (s['sermon'] or {}))
        t.check(ok({'cmd': 'start_timer', 'timer': 'sermon'}) == (200, {'ok': True}), 'a second start was refused')
        t.expect(sermon_timer='running')
        t.step = 'pause it'
        t.check(ok({'cmd': 'pause_timer', 'timer': 'sermon'}) == (200, {'ok': True}), 'pause was refused')
        t.app.wait({'sermon_timer': 'paused'})
        until(t, stream, 'stage', lambda s: 'ms' in (s['sermon'] or {}))
        t.step = 'reset it'
        t.check(ok({'cmd': 'reset_timer', 'timer': 'sermon'}) == (200, {'ok': True}), 'reset was refused')
        t.app.wait({'sermon_timer': None})
        until(t, stream, 'stage', lambda s: s['sermon'] is None)
        t.step = 'stage message'
        t.check(ok({'cmd': 'stage_message', 'text': ' Wrap up '}) == (200, {'ok': True}), 'the message was refused')
        t.app.wait({'stage_message': 'Wrap up'})
        until(t, stream, 'stage', lambda s: (s['message'] or [''])[0] == 'Wrap up')
        status, answer = ok({'cmd': 'stage_message', 'text': 'x' * 101})
        t.check(status == 400, f'a 101-character message got {status} {answer}')
        t.expect(stage_message='Wrap up')
        t.check(ok({'cmd': 'stage_message', 'text': ''}) == (200, {'ok': True}), 'Clear was refused')
        t.app.wait({'stage_message': None})
        until(t, stream, 'stage', lambda s: s['message'] is None)
        t.step = 'audience message'
        # The audience message is the computer's (⌘J): a phone's old commands for it are not commands.
        for body in ({'cmd': 'show_message', 'name': 'Nursery', 'value': '12'}, {'cmd': 'hide_message'}):
            status, answer = ok(body)
            t.check(status == 400, f'{body} got {status} {answer}')
        t.expect(message=None)
        t.step = 'captions'
        # This build can't start them (an app run unbundled has no speech permission; off macOS there is no speech):
        # the phone is told at once, while the computer says why.
        status, answer = ok({'cmd': 'captions'})
        t.check(answer == {'ok': False, 'error': 'no_captions'}, f'captions that could not start got {status} {answer}')
        t.expect(captions=False)
        t.step = 'locked'
        t.do('lock', locked=True)
        t.check(ok({'cmd': 'overlay'})[1] == {'ok': False, 'error': 'locked'}, 'overlay ran while locked')
        t.check(ok({'cmd': 'start_timer', 'timer': 'service'}) == (200, {'ok': True}), 'a timer was refused while locked')
        t.check(ok({'cmd': 'stage_message', 'text': 'Locked'}) == (200, {'ok': True}), 'the stage was refused while locked')
        t.app.wait({'service_timer': 'running', 'stage_message': 'Locked'})
        t.expect(message=None, overlay=False, locked=True)


def s_remote_themes(t: Run) -> None:
    """A phone chooses themes: the theme for songs and for Bible passages restyle
    the live slide; a service song item's own theme is saved with the service and never with the song; a song from
    the library or a passage has no item theme; the output lock and an unknown theme are refused."""
    t.start('songs,bible,service,remote')
    address = remote_address(t)
    ok = lambda body: phone(address, body)
    with phone_stream(address) as signed_in:
        latest = {}

        def kept(stream):
            # The newest of each event: an event comes only when it changed, so one waited for may be the one before.
            for name, data in stream:
                latest[name] = json.loads(data)
                yield name, data
        stream = kept(events(signed_in))
        service = until(t, stream, 'service', lambda s: len([r for r in s['rows'] if r['number']]) == 4)
        rows = {row['title']: row['id'] for row in service['rows']}
        themes = until(t, stream, 'themes', lambda s: len(s['themes']) == 3)
        named = {name: id for id, name in themes['themes']}
        t.step = 'theme for songs'
        t.check(themes['item'] is None and themes['song'] == themes['bible'] == named['Default'], f'{themes}')
        t.do('song/Amazing Grace', 'next', item_title='Amazing Grace', live_ix=0, theme_name='Default')
        t.check(ok({'cmd': 'song_theme', 'theme': named['Light']}) == (200, {'ok': True}), 'the song theme was refused')
        t.app.wait({'theme_name': 'Light'})
        until(t, stream, 'themes', lambda s: s['song'] == named['Light'])
        status, answer = ok({'cmd': 'song_theme', 'theme': 999999})
        t.check(answer == {'ok': False, 'error': 'not_found'}, f'an unknown theme got {status} {answer}')
        status, answer = ok({'cmd': 'item_theme', 'id': rows['Amazing Grace'], 'version': service['version'], 'theme': None})
        t.check(answer == {'ok': False, 'error': 'stale'}, f'a library song\'s item theme got {status} {answer}')
        t.expect(theme_name='Light')
        t.step = 'the song item\'s theme'
        t.do('item/1', 'next', item_title='Amazing Grace', live_ix=0, theme_name='Light')
        themes = until(t, stream, 'themes', lambda s: (s['item'] or {}).get('id') == rows['Amazing Grace'])
        t.check(themes['item']['theme'] is None and themes['item']['own'] == "The song's theme", f'{themes["item"]}')
        body = {'cmd': 'item_theme', 'id': rows['Amazing Grace'], 'version': service['version'], 'theme': named['Lower third']}
        t.check(ok(body) == (200, {'ok': True}), 'the item theme was refused')
        t.app.wait({'theme_name': 'Lower third'})
        until(t, stream, 'themes', lambda s: (s['item'] or {}).get('theme') == named['Lower third'])
        t.do('item/3', item_title='Welcome')
        t.do('item/1', 'next', item_title='Amazing Grace', live_ix=0, theme_name='Lower third')
        t.do('song/Amazing Grace', 'next', item_title='Amazing Grace', live_ix=0, theme_name='Light')
        t.step = 'a custom slide\'s theme'
        t.do('item/3', 'next', item_title='Welcome', live_ix=0, theme_name='Light')
        themes = until(t, stream, 'themes', lambda s: (s['item'] or {}).get('id') == rows['Welcome'])
        t.check(themes['item']['own'] == 'Song default: Light', f'{themes["item"]}')
        body = {'cmd': 'item_theme', 'id': rows['Welcome'], 'version': latest['service']['version'], 'theme': named['Default']}
        t.check(ok(body) == (200, {'ok': True}), 'the custom slide\'s theme was refused')
        t.app.wait({'theme_name': 'Default'})
        t.step = 'theme for Bible passages'
        t.do('bible/jn 3:16', 'next', item_title='John 3', live_ix=0, theme_name='Default')
        until(t, stream, 'themes', lambda s: s['item'] is None)
        status, answer = ok({'cmd': 'item_theme', 'id': rows['Welcome'], 'version': latest['service']['version'], 'theme': None})
        t.check(answer == {'ok': False, 'error': 'stale'}, f'an item theme with a passage loaded got {status} {answer}')
        t.expect(theme_name='Default')
        t.check(ok({'cmd': 'bible_theme', 'theme': named['Lower third']}) == (200, {'ok': True}), 'the Bible theme was refused')
        t.app.wait({'theme_name': 'Lower third'})
        until(t, stream, 'themes', lambda s: s['bible'] == named['Lower third'])
        t.step = 'locked'
        t.do('lock', locked=True)
        for body in ({'cmd': 'bible_theme', 'theme': named['Light']}, {'cmd': 'song_theme', 'theme': named['Default']}):
            status, answer = ok(body)
            t.check(answer == {'ok': False, 'error': 'locked'}, f'{body} while locked got {status} {answer}')
        t.expect(theme_name='Lower third', locked=True)


def words_stream(address: tuple[str, int], query: str) -> socket.socket:
    """An event stream, its answer begun: with more requests than that unread at once, one address is refused."""
    stream = socket.create_connection(address, timeout=10)
    stream.sendall(f'GET /events?{query} HTTP/1.1\r\nHost: phone\r\nAccept: text/event-stream\r\n\r\n'.encode())
    stream.recv(1, socket.MSG_PEEK)
    return stream


# In Settings at 960 points wide: its Remote page, and there the switch for the words while the output is hidden.
SETTINGS_REMOTE, WORDS_WHILE_HIDDEN = 'click/left/100/279', f'click/left/900/{636 if sys.platform == "win32" else 643}'


def s_remote_words(t: Run) -> None:
    """The words on people's phones and for a video stream: nothing of the phones' page
    while its switch is off; on, the phones are empty until an output is open, unless a switch says otherwise, and both
    follow the screen through Clear, Black, the logo, a picture, a message and the
    output lock, are empty in practice, and get no event but their own; a room of 200 phones is counted and doesn't
    hold the slides up."""
    def status(path: str) -> int:
        connection = http.client.HTTPConnection(*address, timeout=10)
        try:
            connection.request('GET', path)
            return connection.getresponse().status
        finally:
            connection.close()
    app = t.start('window,songs,service,logo,remote')
    address = remote_address(t)
    t.step = 'switched off'
    for path in ('/words', '/events?for=words'):
        t.check(status(path) == 404, f'{path} answered with the switch off')
    t.check(status('/stream') == 200, 'the page for a video stream needs no switch')
    app.stop()
    app.settings(remote_words='on')
    app.launch()
    address = remote_address(t)
    t.check(status('/words') == 200, '/words is refused with the switch on')
    lines = lambda text: [[line, False] for line in text.split('\n')]
    with words_stream(address, 'for=words&page=1') as reader, words_stream(address, 'for=stream') as video:
        got, sent = set(), []

        def seen(stream):
            for name, data in stream:
                got.add(name)
                if name in ('words', 'stream'):
                    sent.append(data)
                yield name, data
        phones, obs = seen(events(reader)), seen(events(video))
        both = lambda ok: (until(t, phones, 'words', ok), until(t, obs, 'stream', ok))

        def step(name: str, state: str, *commands: str, text: str | None = None) -> tuple[dict, dict]:
            t.step = name
            t.do(*commands)
            t.step = name
            want = lines(text) if text else []
            return both(lambda w: w['state'] == state and w['lines'] == want)
        step('nothing live', 'nothing')
        t.step = 'the output is hidden'
        t.do('song/Amazing Grace', 'next', outputs_open=0)
        until(t, obs, 'stream', lambda w: w['state'] == 'words' and w['lines'] == lines(VERSE[0]))
        t.do('key/secondary-,', wait={'settings_open': True})
        t.do('window/settings', 'resize/960/1000', SETTINGS_REMOTE, WORDS_WHILE_HIDDEN, settings_page='remote')
        until(t, phones, 'words', lambda w: w['state'] == 'words' and w['lines'] == lines(VERSE[0]))
        t.do(WORDS_WHILE_HIDDEN)
        until(t, phones, 'words', lambda w: w['state'] == 'nothing' and not w['lines'])
        t.do('key/secondary-w', wait={'settings_open': False})
        t.step = 'the output opens'
        t.do('output', wait={'outputs_open': 1})
        until(t, phones, 'words', lambda w: w['state'] == 'words' and w['lines'] == lines(VERSE[0]))
        for command in ('clear', 'black', 'logo'):
            step(command, 'nothing', command)
            step(f'{command} off', 'words', command, text=VERSE[0])
        t.step = 'a message'
        t.do('key/secondary-j', 'type/Car <b>AB</b>', 'key/enter', message='Car <b>AB</b>')
        until(t, phones, 'words', lambda w: w['message'] == 'Car <b>AB</b>' and w['lines'] == lines(VERSE[0]))
        _, stream = step('next, with the message up', 'words', 'next', text=VERSE[1])
        t.check(stream['message'] is None, f'the video stream got the message: {stream["message"]!r}')
        t.do('message/hide')
        t.step = 'a picture'
        t.do('item/4', 'next')
        words = until(t, phones, 'words', lambda w: w['state'] == 'picture')
        t.check('QA Picture' not in json.dumps(words), f'the file\'s name was sent: {words}')
        until(t, obs, 'stream', lambda w: w['state'] == 'nothing')
        step('locked', 'words', 'song/Amazing Grace', 'next', 'lock', 'next', text=VERSE[0])
        t.do('lock', locked=False)
        t.do('output', wait={'outputs_open': 0})
        step('practice', 'nothing', 'action/operator::TogglePractice')
        sent.clear()
        t.do('song/Amazing Grace', 'next', 'next', 'key/secondary-j', 'type/Practised', 'key/enter', practice=True,
             text=VERSE[1], message='Practised')
        t.do('action/operator::TogglePractice', practice=False, text='')
        t.do('output', wait={'outputs_open': 1})
        step('after practice', 'words', 'song/Amazing Grace', 'next', text=VERSE[0])
        t.check(len(sent) == 2, f'sent in practice: {sent[:-2]}')
        t.step = 'a full room'
        room = [words_stream(address, f'for=words&page={n:x}') for n in range(100, 299)]
        try:
            app.wait({'remote_readers': 200, 'remote_screens': 1})
            step('next in a full room', 'words', 'next', text=VERSE[1])
            for phone_ in (room[0], room[-1]):
                until(t, events(phone_), 'words', lambda w: w['lines'] == lines(VERSE[1]))
        finally:
            for phone_ in room:
                phone_.close()
        t.step = 'the room empties'
        app.wait({'remote_readers': 1})
        t.check(got <= {'now', 'ping', 'words', 'stream'}, f'the words pages got {sorted(got)}')


def s_words_start(t: Run) -> None:
    """*Colours to start with* and *Church name* in Settings reach the phones: the name only while there are no words, never
    the video stream, and not before it is typed out."""
    t.start('songs,remote,words,window')
    address = remote_address(t)
    with words_stream(address, 'for=words&page=1') as reader, words_stream(address, 'for=stream') as video:
        phones, obs = events(reader), events(video)
        first = until(t, phones, 'words', lambda w: True)
        t.check(first['colors'] == 'dark' and 'church' not in first, f'it starts with {first}')
        t.do('key/secondary-,', wait={'settings_open': True})
        t.do('window/settings', 'resize/960/1000', SETTINGS_REMOTE, 'click/left/885/708', settings_page='remote')
        until(t, phones, 'words', lambda w: w['colors'] == 'warm')
        t.do('click/left/807/809', 'type/Grace Chapel', 'key/enter')
        named = until(t, phones, 'words', lambda w: 'church' in w)
        t.check((named['church'], named['state']) == ('Grace Chapel', 'nothing'), f'the name came as {named}')
        t.do('key/secondary-w', wait={'settings_open': False})
        t.do('output', 'song/Amazing Grace', 'next', wait={'outputs_open': 1}, text=VERSE[0])
        up = until(t, phones, 'words', lambda w: w['state'] == 'words')
        t.check('church' not in up and up['colors'] == 'warm', f'with the words: {up}')
        stream = until(t, obs, 'stream', lambda w: w['state'] == 'words')
        t.check('church' not in stream and 'colors' not in stream, f'the video stream got {stream}')
        t.do('clear')
        until(t, phones, 'words', lambda w: w.get('church') == 'Grace Chapel')


# The least of a browser that words.js needs, with a clock of its own. `say` sends the page an event, `press` is a tap.
WORDS_PAGE = """
var now = 1e6, due = [], made = {}, heard = {}, results = [];
Date.now = function () { return now; };
function setTimeout(does, ms) { due.push({ at: now + (ms || 0), does: does }); return due.length; }
function clearTimeout(id) { if (id) due[id - 1].does = null; }
function setInterval() {}
function pass(ms) {
  for (var end = now + ms; ;) {
    var next = due.filter(function (d) { return d.does && d.at <= end; }).sort(function (a, b) { return a.at - b.at; })[0];
    if (!next) break;
    var does = next.does;
    now = next.at; next.does = null; does();
  }
  now = end;
}
function El(id) { this.id = id; this.has = {}; this.on = {}; this.style = { setProperty: function () {} }; this.textContent = ''; }
El.prototype = {
  setAttribute: function (name, value) { this.has[name] = value; }, removeAttribute: function (name) { delete this.has[name]; },
  hasAttribute: function (name) { return name in this.has; }, getAttribute: function (name) { return this.has[name]; },
  addEventListener: function (name, does) { (this.on[name] = this.on[name] || []).push(does); },
  fire: function (name, event) { (this.on[name] || []).forEach(function (does) { does(event); }); },
  appendChild: function () {}, querySelector: function () { return new El(); }, contains: function () { return true; },
  focus: function () { document.activeElement = this; made.bar.fire('focusin', {}); }
};
var document = new El('document'), window = new El('window'), stored = {};
document.documentElement = new El(); document.createElement = function () { return new El(); };
document.getElementById = function (id) { return made[id] = made[id] || new El(id); };
window.EventSource = EventSource;
function EventSource() { this.addEventListener = function (name, does) { heard[name] = does; }; this.close = function () {}; }
var localStorage = {
  getItem: function (key) { return key in stored ? stored[key] : null; }, removeItem: function (key) { delete stored[key]; },
  setItem: function (key, value) { stored[key] = String(value); }
};
function say(name, data) { heard[name]({ data: JSON.stringify(data) }); }
function press(id) {
  var stopped = false;
  if (made[id].onclick) {
    made.bar.fire('click', { stopPropagation: function () { stopped = true; } });
    if (!stopped) made[id].onclick();
  } else made[id].fire('click', {});
}
function church(colors) { say('words', { state: 'words', lines: [['Holy', false]], count: null, colors: colors, v: CONFIG.v, lang: CONFIG.lang }); }
function open(keep, colors) {
  made = {}; stored = keep; document.on = {}; document.body = new El('body'); document.body.className = 'words';
  document.getElementById('config').textContent = JSON.stringify(CONFIG);
  page();
  church(colors);
}
function colours() { return (/light|warm/.exec(document.body.className) || ['dark'])[0]; }
function picking() { return !made.sets.hasAttribute('hidden') && !/resting/.test(document.body.className); }
function expect(what, is, want) { if (is !== want) results.push(what + ': ' + is + ', not ' + want); }
"""
WORDS_STEPS = """
open({}, 'warm'); expect('the church starts in warm', colours(), 'warm');
church('light'); expect('the church changes to light', colours(), 'light');
open({ 'words.light': '1' }, 'warm'); expect('Light was on before the update', colours(), 'light');
open({ 'words.light': '0' }, 'warm'); expect('Light was turned off before the update', colours(), 'dark');
press('colors'); press('reset'); expect('Reset', colours(), 'warm');
open(stored, 'warm'); expect('Reset, opened again', colours(), 'warm');
press('colors'); press('dark'); expect('dark picked', colours(), 'dark'); expect('closed by the choice', picking(), false);
church('light'); expect('dark picked, the church changes', colours(), 'dark');
open(stored, 'warm'); expect('dark picked, opened again', colours(), 'dark');
press('colors'); pass(60000); expect('open after a minute', picking(), true);
press('page'); expect('closed by a tap on the words', picking(), false);
press('page'); press('colors'); press('reset'); open(stored, 'warm'); expect('dark picked, then Reset, opened again', colours(), 'warm');
"""


def s_words_own_colours(t: Run) -> None:
    """On a phone a person's own colours win over the church's, one picked before an update too, and are kept until Reset;
    the choice of colours stays open until it is made. The page's own script runs in the Mac's JavaScript."""
    if sys.platform != 'darwin':
        return
    t.start('remote,words')
    connection = http.client.HTTPConnection(*remote_address(t), timeout=10)
    connection.request('GET', '/words')
    page = connection.getresponse().read().decode()
    connection.close()
    config = re.search(r'<script type="application/json" id="config">(.*?)</script>', page, re.S).group(1)
    script = re.search(r'<script nonce="[^"]*">(.*?)</script>', page, re.S).group(1)
    source = t.app.dir / 'words_page.js'
    source.write_text(f'var CONFIG = {config};\n{WORDS_PAGE}\nfunction page() {{\n{script}\n}}\n{WORDS_STEPS}\nresults.join("; ");', encoding='utf-8')
    wrong = run(['osascript', '-l', 'JavaScript', str(source)]).strip()
    t.check(not wrong, wrong)


SCENARIOS = {name[2:]: fn for name, fn in list(globals().items()) if name.startswith('s_')}


def run_scenario(run: Run, keep: bool) -> tuple[str, str | None]:
    """Its line of e2e.log, and its failure or None."""
    started, problem = time.monotonic(), None
    try:
        SCENARIOS[run.name](run)
    except (Failed, QaError) as e:
        problem = f'step `{run.step}`: {e}'
    except Exception as e:  # a scenario's own bug must not leave its app running
        problem = f'step `{run.step}`: {type(e).__name__}: {e}'
    except BaseException:  # nor must Ctrl+C
        run.finish()
        raise
    ending = run.finish()
    problem = problem or (f'at the end: {"; ".join(ending)}' if ending else None)
    line = f'{"FAIL" if problem else "ok  "} {run.name} {time.monotonic() - started:.2f}s' + (f' {problem}' if problem else '')
    with open(HOME / 'e2e.log', 'a', encoding='utf-8') as log:  # as they end: a run that is stopped leaves these
        log.write(line + '\n')
    if problem:
        return line, f'{run.name}: {problem}; scratch {short(run.dir)}; log {short(run.dir / "app.log")}'
    if not keep:
        shutil.rmtree(run.dir, ignore_errors=True)
    return line, None


def run_together(runs: list[Run], jobs: int, keep: bool) -> list[tuple[str, str | None]]:
    """The results of `runs`, `jobs` at a time."""
    with ThreadPoolExecutor(jobs) as pool:
        waiting = [pool.submit(run_scenario, run, keep) for run in runs]
        try:
            return [one.result() for one in waiting]
        except BaseException:  # Ctrl+C reaches only this thread: end the apps, and each scenario fails at its next step
            pool.shutdown(wait=False, cancel_futures=True)
            while not all(one.done() for one in waiting):
                for run in runs:
                    if run.app and run.app.proc:
                        run.app.proc.kill()
                time.sleep(0.1)
            raise


def suite_e2e(only: list[str] | None = None, release: bool = False, keep: bool = False, jobs: int = JOBS) -> dict:
    """Runs the scenarios, `jobs` at a time, then those marked `alone` one by one; prints nothing. {"metrics":
    {name: [value, unit]}, "failures": [lines], "log": path}; no metrics when the suite could not run (failures says why)."""
    HOME.mkdir(parents=True, exist_ok=True)
    log = HOME / 'e2e.log'
    unknown = [name for name in only or [] if name not in SCENARIOS]
    try:
        if unknown:
            raise QaError(f'no scenario {unknown[0]!r}; the scenarios: {" ".join(SCENARIOS)}')
        exe = build(release)
        template(exe)
    except QaError as e:
        return {'metrics': {}, 'failures': [f'e2e could not run: {e}'], 'log': short(log)}
    log.write_text('', encoding='utf-8')
    began = time.monotonic()
    names = [name for name in SCENARIOS if not only or name in only]
    solo = [name for name in names if jobs < 2 or hasattr(SCENARIOS[name], 'alone')]
    beside = [name for name in names if name not in solo]
    done = dict(zip(beside, run_together([Run(name, exe) for name in beside], jobs, keep))) if beside else {}
    done.update((name, run_scenario(Run(name, exe), keep)) for name in solo)
    lines, failures = [done[name][0] for name in names], [done[name][1] for name in names if done[name][1]]
    seconds = time.monotonic() - began
    log.write_text('\n'.join(lines) + '\n', encoding='utf-8')
    metrics = {
        'e2e_scenarios_passed': [len(names) - len(failures), 'count'],
        'e2e_scenarios_failed': [len(failures), 'count'],
        'e2e_total_ms': [round(seconds * 1000), 'ms'],
    }
    return {'metrics': metrics, 'failures': failures, 'log': short(log)}



LAUNCHES = 5
SETTLE_S, IDLE_S = 3.0, 10.0
SLIDE_CHANGES = 12
# A slide change's draws are over when the output has drawn nothing for this long. Well over one frame of the
# slowest desktop seen: a Windows VM without a GPU whose compositor ticks 4 times a second (DwmFlush takes 255 ms),
# where a shorter wait ended after the first draw and the next change's draws ran into this one's.
QUIET_S = 0.6
# Idle CPU above this is a redraw loop, whatever earlier runs measured (a healthy idle app is under 1 %).
IDLE_CPU_LIMIT = 5.0
# An idle output asks for no frames; a stray one or two (a notification fading out) is not a loop.
IDLE_DRAW_LIMIT = 3
VIDEO_S, TIMER_S = 10.0, 3.0
# The views `renders` counts (src/qa.rs), and the output's draws.
VIEWS = ('operator', 'toolbar', 'library', 'center', 'slides', 'preview', 'timers', 'stage', 'output', 'remote_feed')


def percentile(values: list[float], p: float) -> float:
    """The nearest-rank percentile, p in 0..100."""
    ranked = sorted(values)
    return ranked[max(0, min(len(ranked) - 1, -(-len(ranked) * p // 100) - 1))] if ranked else 0.0


def missed_refresh(state: dict) -> bool | None:
    """Whether a key's change reached the screen a refresh late: the output's first frame of it presented after the
    end of the first display refresh after the key line. The refreshes are placed by the fade's later frames, which
    run on the display's ticks (the first one can wait behind the main thread). None without a fade long enough."""
    gaps = state['transition_gaps_ms']
    if state['key_render_ms'] is None or len(gaps) < 5:
        return None
    period = statistics.median(gaps[1:])
    ticks = list(itertools.accumulate(gaps, initial=state['key_render_ms']))[2:10]  # ms after the key line
    angles = [t % period / period * 2 * math.pi for t in ticks]
    first = math.atan2(sum(map(math.sin, angles)), sum(map(math.cos, angles))) / (2 * math.pi) * period % period
    return state['key_present_ms'] >= first + period


def first_show_song(app: App) -> str:
    """Imports a song of 13 slides, each with lines no other slide has, so every key through it shows a slide the
    output has never drawn; returns its title."""
    title = 'First Show'
    lines = lambda n: f'Morning number {n} rises over hill {n * 7}\nAnd every field {n * 13} sings again'  # noqa: E731
    verses = '\n\n'.join(f'[Verse {n}]\n{lines(n)}' for n in range(1, SLIDE_CHANGES + 2))
    folder = app.dir / 'seed' / 'first-show'
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f'{title}.txt').write_text(f'{title}\n\n{verses}\n', encoding='utf-8')
    app.send(f'import/{folder}', wait={'songs': app.state()['songs'] + 1})
    return title


def idle(app: App, seconds: float) -> dict:
    """CPU %, wake-ups per second (None where the OS gives none), memory and output draws over `seconds` of quiet:
    the QA channel sleeps through it (`quiet/`), so its 30 ms look is not in the numbers."""
    renders0 = app.send(f'quiet/{int(seconds * 1000) + 1000}')['output_renders']
    (cpu0, _, wake0), t0 = usage(app.pid), time.monotonic()
    time.sleep(seconds)
    (cpu1, memory, wake1), t1 = usage(app.pid), time.monotonic()
    span = t1 - t0
    renders1 = app.send('')['output_renders']  # taken once the channel wakes
    return {'cpu_pct': round((cpu1 - cpu0) / span * 100, 3), 'memory_mb': round(memory, 1), 'draws': renders1 - renders0,
            'wakeups_per_s': None if wake0 is None else round((wake1 - wake0) / span, 1), 'seconds': round(span, 2)}


def settled(app: App, before: int) -> dict:
    """The state once the output has drawn past `before` draws and then stopped drawing."""
    app._poll(lambda s: s['output_renders'] > before, 5, 'the output never drew the slide change')
    last = None
    while (state := app.state())['output_renders'] != last:
        last = state['output_renders']
        time.sleep(QUIET_S)
    return state


def settled_renders(app: App, view: str | None = None, quiet: float = 0.3, timeout: float = 3.0) -> dict:
    """The state once `renders` (only `view`'s, when given) has stayed unchanged for `quiet` s; fails if it keeps
    redrawing past `timeout` s."""
    last, since, end = None, 0.0, time.monotonic() + timeout
    while True:
        state = app.state()
        now = time.monotonic()
        renders = state['renders'] if view is None else state['renders'].get(view, 0)
        if renders != last:
            last, since = renders, now
        elif now - since >= quiet:
            return state
        if now >= end:
            raise QaError(f'{view or "views"} kept redrawing for {timeout:g} s: {last}')
        time.sleep(0.05)


def counted(before: dict, after: dict) -> dict:
    """Renders per view between two states (`renders`, and `output_renders` as `output`)."""
    views = lambda s: s['renders'] | {'output': s['output_renders']}  # noqa: E731
    b, a = views(before), views(after)
    return {view: a.get(view, 0) - b.get(view, 0) for view in VIEWS}


def library_3000() -> Path:
    """The benchmarks' 3,000-song file library (src/perf.rs, `qa_library`: songs, a 31,102-verse Bible, a picture,
    a service), written by its ignored test through a release test build."""
    out = HOME / 'library-3000'
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    log = HOME / 'library-3000.log'
    command = [shutil.which('cargo') or 'cargo', 'test', '--release', '--bin', 'worship-badi', '--', '--ignored', '--exact',
               'perf::qa_library']
    with open(log, 'wb') as f:
        code = subprocess.call(command, cwd=ROOT, stdout=f, stderr=subprocess.STDOUT,
                               env=dict(os.environ, WORSHIP_BADI_QA_LIBRARY=str(out)))
    library = out / 'library' / 'library.db'
    if code or not library.is_file():
        raise QaError(f'the 3,000-song library was not made ({code}): {short(log)}')
    return library


def suite_app(release: bool = True) -> dict:
    """Startup, idle cost, latency, draws, pacing, video and binary size of the release build; prints nothing. Same
    shape as suite_e2e. Two launches come to the front once (they take the keyboard): macOS draws no covered
    operator window, so its draws would not be counted."""
    HOME.mkdir(parents=True, exist_ok=True)
    log = HOME / 'measure.log'
    failures, notes, metrics = [], [], {}
    app = None
    median = statistics.median
    try:
        exe = build(release)
        template(exe)
        dir = HOME / 'measure.d'

        def ended(app: App, what: str) -> None:
            result = app.stop()
            if result['exit_code'] != 0 or result['killed'] or result['log_lines']:
                failures.append(f'app: {what} ended with {result}; scratch {short(app.dir)}')

        def too_busy(what: str, use: dict) -> None:
            if use['cpu_pct'] > IDLE_CPU_LIMIT or use['draws'] > IDLE_DRAW_LIMIT:
                failures.append(
                    f'app: idle {what}, it used {use["cpu_pct"]:.1f} % CPU (limit {IDLE_CPU_LIMIT:g}) and the output drew '
                    f'{use["draws"]} times in {use["seconds"]:g} s (limit {IDLE_DRAW_LIMIT}): something redraws without cause'
                )

        def startups(library: Path | None) -> tuple[list, list, list]:
            starts, firsts, walls = [], [], []
            for _ in range(LAUNCHES):
                app = App.start(dir, exe=exe, library=library)
                state = app.state()
                starts.append(state['startup_ms'])
                firsts.append(state['first_frame_ms'])
                walls.append(app.wall_ms)
                ended(app, 'a startup launch')
            return starts, firsts, walls

        starts, firsts, walls = startups(None)
        notes.append(f'startup_ms {starts} first_frame_ms {firsts} wall_ms {[round(w) for w in walls]}')
        metrics |= {'app_startup_ms': [median(starts), 'ms'], 'app_startup_wall_ms': [round(median(walls), 1), 'ms'],
                    'app_first_frame_ms': [median(firsts), 'ms']}
        starts, firsts, _ = startups(library_3000())
        notes.append(f'3,000 songs: startup_ms {starts} first_frame_ms {firsts}')
        metrics |= {'app_startup_3000_ms': [median(starts), 'ms'], 'app_first_frame_3000_ms': [median(firsts), 'ms']}

        # A capture window (OBS), behind the user's windows.
        app = App.start(dir, seed='window,songs', exe=exe)
        app.send('output', wait={'outputs_open': 1})
        app.send('song/Amazing Grace', 'next')
        time.sleep(SETTLE_S)
        use = idle(app, IDLE_S)
        notes.append(f'idle, capture window: {use}')
        too_busy('with a capture window and a song live', use)
        metrics |= {'app_idle_capture_cpu_pct': [use['cpu_pct'], 'pct'], 'app_idle_memory_mb': [use['memory_mb'], 'mb'],
                    'app_idle_output_draws': [use['draws'], 'count']}
        if use['wakeups_per_s'] is not None:
            metrics['app_idle_capture_wakeups_per_s'] = [use['wakeups_per_s'], 'per_s']
        frames, lengths, gaps = [], [], []
        for i in range(SLIDE_CHANGES):
            before = app.state()['output_renders']
            app.send('next' if i % 2 == 0 else 'previous')
            state = settled(app, before)
            frames.append(state['transition_frames'])
            lengths.append(state['transition_ms'])
            gaps.append(state['transition_max_gap_ms'])
        notes.append(f'transitions, capture window: frames {frames} ms {lengths} max gap {gaps}')
        metrics |= {'app_capture_transition_frames': [median(frames), 'count'],
                    'app_capture_transition_ms': [round(median(lengths), 1), 'ms'],
                    'app_capture_transition_max_gap_ms': [round(median(gaps), 1), 'ms']}
        ended(app, 'the capture window launch')

        # An output that follows the display, the operator window in front: a service as the audience sees it.
        app = App.start(dir, seed='display,songs', exe=exe, front=True)
        app.send('output', wait={'outputs_open': 1})
        app.send('song/Amazing Grace', 'next')
        time.sleep(SETTLE_S)
        use = idle(app, IDLE_S)
        notes.append(f'idle, display output: {use}')
        too_busy('with a display output and a song live', use)
        metrics['app_idle_display_cpu_pct'] = [use['cpu_pct'], 'pct']
        if use['wakeups_per_s'] is not None:
            metrics['app_idle_display_wakeups_per_s'] = [use['wakeups_per_s'], 'per_s']
        frames, intervals, operator, present, first, missed = [], [], [], [], [], []

        def press(key: str) -> dict:
            before = app.state()['output_renders']
            app.send(f'key/{key}')
            state = settled(app, before)
            if state['key_present_ms'] is None:
                raise QaError(f'key/{key} never reached the output: {state["key_render_ms"]=} live_ix {state["live_ix"]}')
            missed.append(missed_refresh(state))
            return state

        for i in range(SLIDE_CHANGES):
            state = press('right' if i % 4 < 2 else 'left')  # across the song and back: slides 1, 2, 1, 0, …
            frames.append(state['transition_frames'])
            intervals += state['transition_gaps_ms']
            present.append(state['key_present_ms'])
            operator.append(state['key_operator_ms'] or 0.0)  # null: the operator did not draw before the output
        notes.append(f'keys, display output: to present {present} operator draw {operator} frames {frames}')
        # Slides the output has never drawn: all but the first of a song nobody has shown yet.
        app.send(f'song/{first_show_song(app)}', 'next')
        time.sleep(SETTLE_S)
        for _ in range(SLIDE_CHANGES):
            first.append(press('right')['key_present_ms'])
        placed = [m for m in missed if m is not None]
        notes.append(f'keys to slides never shown, display output: to present {first}; refresh missed {missed}')
        notes.append(f'frame intervals, display output: {intervals}')
        metrics |= {
            'app_key_to_output_ms': [round(median(present), 1), 'ms'],
            'app_key_to_output_max_ms': [round(max(present), 1), 'ms'],
            'app_key_operator_draw_ms': [round(median(operator), 1), 'ms'],
            'app_key_operator_draw_max_ms': [round(max(operator), 1), 'ms'],
            'app_key_to_output_first_ms': [round(median(first), 1), 'ms'],
            'app_key_to_output_first_max_ms': [round(max(first), 1), 'ms'],
            'app_key_missed_refresh_pct': [round(100 * sum(placed) / max(len(placed), 1), 1), 'pct'],
            'app_display_transition_frames': [median(frames), 'count'],
            'app_display_frame_p50_ms': [percentile(intervals, 50), 'ms'],
            'app_display_frame_p95_ms': [percentile(intervals, 95), 'ms'],
            'app_display_frame_max_ms': [max(intervals), 'ms'],
        }
        ended(app, 'the display output launch')

        # Renders per view: one Next (the median of three), one search keystroke, one second of a running timer; with
        # the stage display open and the local-network server on (a driven app listens on this computer only).
        app = App.start(dir, seed='display,songs,remote', exe=exe, front=True)
        app.send('output', wait={'outputs_open': 1})
        app.send('stage', wait={'stage_open': True})
        app.send('song/Amazing Grace', 'next')
        settled(app, 0)
        nexts = []
        for key in ('right', 'right', 'left'):
            before = app.state()
            app.send(f'key/{key}')
            nexts.append(counted(before, settled(app, before['output_renders'])))
        app.send('key/secondary-f')
        time.sleep(QUIET_S)
        before = app.state()
        app.send('type/a')
        time.sleep(QUIET_S)
        search = counted(before, app.state())
        before = app.send('key/escape', 'action/operator::ToggleSermonTimer', wait={'sermon_timer': 'running'})
        time.sleep(TIMER_S)
        timer = counted(before, app.state())
        app.send('action/operator::ToggleSermonTimer', wait={'sermon_timer': 'paused'})
        notes.append(f'renders: next {nexts} search {search} timer over {TIMER_S:g} s {timer}')
        for view in VIEWS:
            metrics[f'app_renders_next_{view}'] = [median(n[view] for n in nexts), 'count']
            metrics[f'app_renders_search_{view}'] = [search[view], 'count']
            metrics[f'app_renders_timer_{view}_per_s'] = [round(timer[view] / TIMER_S, 1), 'per_s']
        ended(app, 'the render count launch')

        # A service's memory: five photo backgrounds, then 60 slides coming in with Zoom, then at rest.
        app = App.start(dir, seed='window,zoom,songs,photos,long_service', exe=exe)
        app.send('output', wait={'outputs_open': 1})
        app.send('song/Amazing Grace', 'next')
        time.sleep(SETTLE_S)
        marks = [footprint(app.pid)]
        show_photos(app)
        marks.append(footprint(app.pid))
        app.send('song_themes/')
        for i in range(15):
            app.send(f'song/Long {i:02}')
            for _ in range(4):
                app.send('next')
                time.sleep(0.27)
        marks.append(footprint(app.pid))
        app.send('quiet/9000')
        time.sleep(8.0)
        marks.append(footprint(app.pid))
        app.send('')
        notes.append(f'memory in MB: one slide, five photo themes, 60 slides with Zoom, 8 s later: {[round(m, 1) for m in marks]}')
        metrics['app_service_memory_mb'] = [round(marks[-1], 1), 'mb']
        ended(app, 'the long service launch')

        # A video background playing on the display output.
        try:
            app = App.start(dir, seed='display,songs,video', exe=exe, front=True)
        except QaError as e:
            app = None
            notes.append(f'video: not measured: {e}')
        if app:
            app.send('output', wait={'outputs_open': 1})
            app.send('song/Amazing Grace', 'next')
            time.sleep(SETTLE_S)
            use = idle(app, VIDEO_S)
            notes.append(f'video background, display output: {use}')
            metrics |= {'app_video_cpu_pct': [use['cpu_pct'], 'pct'],
                        'app_video_output_draws_per_s': [round(use['draws'] / use['seconds'], 1), 'per_s']}
            if use['wakeups_per_s'] is not None:
                metrics['app_video_wakeups_per_s'] = [use['wakeups_per_s'], 'per_s']
            ended(app, 'the video launch')
            # The same song in the grid view: its thumbnails and NEXT show stills, only the LIVE preview plays.
            app = App.start(dir, seed='display,songs,video,grid', exe=exe, front=True)
            app.send('output', wait={'outputs_open': 1})
            app.send('song/Amazing Grace', 'next')
            time.sleep(SETTLE_S)
            before = app.state()
            use = idle(app, VIDEO_S)
            renders = counted(before, app.state())
            notes.append(f'video background, grid view: {use} renders {renders}')
            metrics['app_grid_video_cpu_pct'] = [use['cpu_pct'], 'pct']
            for part, view in (('center', 'slides'), ('preview', 'preview')):
                metrics[f'app_grid_video_{part}_renders_per_s'] = [round(renders[view] / use['seconds'], 1), 'per_s']
            ended(app, 'the grid video launch')
        shutil.rmtree(dir, ignore_errors=True)
    except QaError as e:
        return {'metrics': {}, 'failures': [f'app could not be measured: {e}'], 'log': short(log)}
    finally:
        if app and app.exit_code() is None:  # an error part-way must not leave it running
            app.stop(2)
        log.write_text('\n'.join(notes) + '\n', encoding='utf-8')
    metrics['app_binary_bytes'] = [exe.stat().st_size, 'bytes']
    return {'metrics': metrics, 'failures': failures, 'log': short(log)}


def report(name: str, result: dict, as_json: bool, seconds: float) -> int:
    """Prints a suite's result and returns the exit code: 0 pass, 1 failed, 2 could not run."""
    code = 2 if not result['metrics'] else 1 if result['failures'] else 0
    if as_json:
        print(json.dumps(result, ensure_ascii=False))
        return code
    for line in result['failures']:
        print(f'FAIL {line}')
    if name == 'e2e' and code != 2:
        passed, failed = (result['metrics'][f'e2e_scenarios_{k}'][0] for k in ('passed', 'failed'))
        print(f'QA e2e: {"FAIL" if failed else "PASS"} {passed}/{passed + failed} in {seconds:.0f}s (log {result["log"]})')
    elif code != 2:
        print('  '.join(f'{k}={v:,g} {unit}' if isinstance(v, float) else f'{k}={v} {unit}' for k, (v, unit) in result['metrics'].items()))
        print(f'QA app: {"FAIL" if code else "PASS"} measured in {seconds:.0f}s (log {result["log"]})')
    else:
        print(f'QA {name}: ERROR could not run')
    return code




def selftest() -> int:
    import tempfile

    global HOME
    a = {'seq': 1, 'text': '', 'black': False, 'live_ix': None, 'output_renders': 3}
    b = {'seq': 2, 'text': 'Amazing\ngrace', 'black': False, 'live_ix': 0, 'output_renders': 9}
    assert diff(a, b) == ['text: "" -> "Amazing\\ngrace"', 'live_ix: null -> 0'], diff(a, b)
    assert diff(a, a) == [] and diff({}, {'bad': 1}) == ['bad: null -> 1']
    assert percentile([], 50) == 0.0 and percentile([5.0], 95) == 5.0
    assert [percentile([4, 1, 3, 2], p) for p in (0, 50, 75, 95, 100)] == [1, 2, 3, 4, 4]
    assert percentile(list(range(1, 101)), 95) == 95 and percentile(list(range(1, 101)), 50) == 50
    views = counted({'renders': {'operator': 2}, 'output_renders': 5}, {'renders': {'operator': 3, 'stage': 1}, 'output_renders': 9})
    assert views == dict.fromkeys(VIEWS, 0) | {'operator': 1, 'stage': 1, 'output': 4}, views
    assert diff(a, b, noise=()) [0] == 'seq: 1 -> 2'
    assert show('é' * 400).endswith('…"') and len(show('é' * 400)) == 159 and show(None) == 'null'
    assert parse_condition('outputs_open=1') == ('outputs_open', True, 1)
    assert parse_condition('stage_open=true') == ('stage_open', True, True)
    assert parse_condition('media!=null') == ('media', False, None)
    assert parse_condition('tab=songs') == ('tab', True, 'songs')
    assert parse_condition('text=a=b') == ('text', True, 'a=b')
    for bad in ('tab', '=1', '!=1'):
        try:
            parse_condition(bad)
            raise AssertionError(bad)
        except QaError:
            pass
    state = {'tab': 'songs', 'media': None, 'songs': 3}
    assert unmet([('tab', True, 'songs'), ('media', False, None)], state) == ['media: expected not null, is null']
    assert unmet(conditions_of({'songs': 4}), state) == ['songs: expected 4, is 3']
    try:
        unmet([('nope', True, 1)], state)
        raise AssertionError('an unknown field must not wait for ever')
    except QaError:
        pass
    assert short(ROOT / 'target' / 'qa' / 'app' / 'e2e.log') == 'target/qa/app/e2e.log'
    outside = Path(tempfile.gettempdir()).resolve() / 'elsewhere' / 'e2e.log'
    assert short(outside) == outside.as_posix()  # an absolute CARGO_TARGET_DIR: no ValueError
    assert HOME == TARGET / 'qa' / 'app'
    # A pid names a process only together with when it started: ours has a start, a finished one has none.
    me = born(os.getpid())
    assert me and me == born(os.getpid()) and alive(os.getpid()), me
    child = subprocess.Popen([sys.executable, '-c', 'pass'])
    child.wait()
    assert born(child.pid) is None and not alive(child.pid)
    assert cpu_seconds('0:01.50') == 1.5 and cpu_seconds('1:02:03') == 3723 and cpu_seconds('2-00:00:01') == 172801
    found = [{'id': 1, 'title': 'Worship Badi', 'w': 10, 'h': 10}, {'id': 2, 'title': 'QA Output', 'w': 5, 'h': 5}, {'id': 3, 'title': '', 'w': 1, 'h': 1}]
    assert pick_window(found, 'operator')['id'] == 1 and pick_window(found, 'output')['id'] == 2
    assert pick_window(found, 'stage', title='qa out')['id'] == 2
    try:
        pick_window(found, 'settings')
        raise AssertionError('no settings window')
    except QaError as e:
        assert "'QA Output'" in str(e)
    picture = png(3, 2, (1, 2, 3))
    assert picture[:8] == b'\x89PNG\r\n\x1a\n' and struct.unpack('>II', picture[16:24]) == (3, 2)
    assert json.loads(WINDOW_OUTPUT)[0]['target'] == 'window'
    assert all(name in SEEDS for names in SEED_SETS.values() for name in names)
    assert all(fn.__doc__ for fn in SCENARIOS.values()) and 12 <= len(SCENARIOS)
    assert hasattr(SCENARIOS['video_background'], 'alone') and not hasattr(SCENARIOS['song_slides'], 'alone')
    try:
        Run('song_slides', Path('bin')).start(front=True)
        raise AssertionError('a scenario that comes to the front must be marked alone')
    except QaError as e:
        assert '@alone' in str(e), e
    with tempfile.TemporaryDirectory() as tmp:
        saved, HOME = HOME, Path(tmp)
        try:
            app = App(HOME / 'session-x.d', Path('bin'), sent=4, pid=12, marks={'errors.log': 7}, born='then')
            app.save('x')
            again = App.load('x')
            assert (again.dir, again.exe, again.sent, again.pid, again.marks) == (app.dir, app.exe, 4, 12, {'errors.log': 7})
            assert again.born == 'then'
            for name in ('', 'a b', '../x', 'a.b'):
                try:
                    session_file(name)
                    raise AssertionError(name)
                except QaError:
                    pass
            try:
                App.load('missing')
                raise AssertionError('a missing session must say so')
            except QaError as e:
                assert 'start' in str(e)
            log = HOME / 'errors.log'
            log.write_bytes(b'old line\nnew \xc3\xa9\nlast\n')
            assert new_lines(log, 9) == ['new é', 'last'] and new_lines(HOME / 'none.log', 0) == []
            # A state file half written or missing reads as None, never raises.
            app.dir.mkdir()
            assert app.state() is None
            (app.dir / 'state.json').write_text('{"seq": 3}', encoding='utf-8')
            assert app.state() == {'seq': 3}
            # A session file left by a crash or a restart: its pid now names another process (here: this one).
            # It is not ours, so the session has ended, and `stop` would not kill it.
            stale = App(app.dir, Path('bin'), pid=os.getpid(), born='another time')
            assert not stale.ours() and not stale.ours(again=True) and stale.exit_code() == -9
            assert not App(app.dir, Path('bin'), pid=os.getpid()).ours()  # a session file from before `born`
            live = App(app.dir, Path('bin'), pid=os.getpid(), born=me)
            assert live.ours() and live.exit_code() is None
            # The exit code is written whole, and one caught half written is not a code.
            leave(app.dir / 'exit_code', '3')
            assert number_in(app.dir / 'exit_code') == 3 and live.exit_code() == 3 and stale.exit_code() == 3
            assert not (app.dir / 'exit_code.tmp').exists() and number_in(app.dir / 'app_pid') is None
            (app.dir / 'exit_code').write_text('', encoding='utf-8')
            assert number_in(app.dir / 'exit_code') is None
            # `reset` gives a fresh folder, whatever was in it.
            app.reset()
            assert app.dir.is_dir() and not any(app.dir.iterdir())
            if os.name != 'nt':
                # A launch that never becomes ready (here: a stand-in that only sleeps) raises and leaves nothing
                # running, started as our child or through the supervisor.
                hung = HOME / 'hung'
                hung.write_text('#!/bin/sh\nexec sleep 30\n', encoding='utf-8')
                hung.chmod(0o755)
                for detach in (False, True):
                    app = App(app.dir, hung)
                    try:
                        app.launch(detach, timeout=0.2)
                        raise AssertionError('a launch with no state.json must fail')
                    except QaError as e:
                        assert 'no state.json' in str(e), e
                    assert app.exit_code() == -9, (detach, app.exit_code(), app.pid)
                    assert bool(app.proc) != detach and not app.ours()
                    assert not detach or (app.pid and not alive(app.pid) and number_in(app.dir / 'app_pid') == app.pid)
        finally:
            HOME = saved
    args = parser().parse_args(['send', 'next', 'song/Amazing Grace', '--wait', 'songs=3', '--wait', 'tab=songs', '--session', 'b'])
    assert (args.lines, args.wait, args.session, args.timeout) == (['next', 'song/Amazing Grace'], ['songs=3', 'tab=songs'], 'b', 10)
    # Several conditions after one --wait are all conditions: none is sent to the app as a command.
    args = parser().parse_args(['send', 'output', '--wait', 'outputs_open=1', 'tab=songs', '--timeout', '5', '--wait', 'songs=3'])
    assert (args.lines, args.wait, args.timeout) == (['output'], ['outputs_open=1', 'tab=songs', 'songs=3'], 5)
    assert parser().parse_args(['send', 'next']).wait == [] and parser().parse_args(['wait', 'a=1', 'b=2', '--timeout', '3']).timeout == 3
    assert action_names(['actions!(operator, [NextSlide, // forward\n  ToggleBlack]);', 'actions!(settings,[ShowSettings])']) == \
        ['operator::NextSlide', 'operator::ToggleBlack', 'settings::ShowSettings']
    args = parser().parse_args(['e2e', '--only', 'palette', 'restart', '--json'])
    assert args.only == ['palette', 'restart'] and args.json and not args.release
    assert parser().parse_args(['shot']).window == 'operator' and parser().parse_args(['state']).fields == []
    assert parser().parse_args(['start', '--seed', 'all', '--front']).front and not parser().parse_args(['start']).front
    print('app.py selftest: ok')
    return 0



def cmd_start(args) -> int:
    file = session_file(args.session)
    if file.is_file():
        old = App.load(args.session)
        if old.pid and old.exit_code() is None:
            raise QaError(f'session {args.session!r} is running (pid {old.pid}): `app.py stop` it, or pick another --session')
    HOME.mkdir(parents=True, exist_ok=True)
    app = App.start(HOME / f'session-{args.session}.d', args.release, args.library, args.seed, detach=True, front=args.front)
    app.save(args.session)
    state = app.state()
    print(f'session {args.session}: pid {app.pid}, startup_ms {state["startup_ms"]}, ready in {app.wall_ms:.0f} ms, scratch {app.dir}')
    return 0


def cmd_send(args) -> int:
    app = App.load(args.session)
    before = app.state() or {}
    try:
        after = app.send(*args.lines, wait=[parse_condition(c) for c in args.wait], timeout=args.timeout)
    finally:
        app.save(args.session)
    print('\n'.join(diff(before, after)) or '(no field changed)')
    return 0


def cmd_state(args) -> int:
    state = App.load(args.session).state()
    if state is None:
        raise QaError('no state.json: the app never became ready')
    for field in args.fields:
        if field not in state:
            raise QaError(f'no state field `{field}`; the fields: {" ".join(state)}')
    fields = args.fields or list(state)
    print('\n'.join(f'{k}: {show(state[k])}' for k in fields) if args.fields else '  '.join(f'{k}={show(state[k])}' for k in fields))
    return 0


def cmd_wait(args) -> int:
    app = App.load(args.session)
    before = app.state() or {}
    print('\n'.join(diff(before, app.wait([parse_condition(c) for c in args.conditions], args.timeout))) or '(already so)')
    return 0


def cmd_shot(args) -> int:
    path, stale = App.load(args.session).shot(args.window, args.out, args.title, args.full)
    print(path)
    if stale:
        print(f'warning: {stale}')
    return 0


def cmd_stop(args) -> int:
    app = App.load(args.session)
    result = app.stop()
    failed = result['exit_code'] != 0 or result['killed'] or bool(result['log_lines'])
    kept = args.keep or failed
    gone = result['exit_code'] == -9 and not result['killed']
    print(f'session {args.session}: exit code {result["exit_code"]}' + ', killed (it would not quit)' * result['killed']
          + ' (it was gone without a code: it crashed, was killed, or the machine restarted)' * gone
          + f', {len(result["log_lines"])} new log line(s)' + (f', scratch kept: {app.dir}' if kept else ''))
    for line in result['log_lines'][:20]:
        print('  ' + line[:300])
    if not kept:
        shutil.rmtree(app.dir, ignore_errors=True)
    session_file(args.session).unlink(missing_ok=True)
    return 1 if failed else 0


def cmd_e2e(args) -> int:
    started = time.monotonic()
    only = [name for names in args.only or [] for name in names.split(',') if name]  # `a b` and `a,b` both
    return report('e2e', suite_e2e(only, args.release, args.keep, args.jobs), args.json, time.monotonic() - started)


def cmd_soak(args) -> int:
    """One app at a time, started anew every 50 rounds, each block told as it ends."""
    exe = args.exe.resolve() if args.exe else build(args.release)
    template(exe)
    done = 0
    while done < args.rounds:
        rounds, run, problem = min(50, args.rounds - done), Run('soak', exe), None
        try:
            run.start(('pair' if args.outputs == 2 else 'window') + ',songs,video')
            video_items(run, 'red')
            open_and_close(run, rounds, args.outputs, args.changing)
        except (Failed, QaError) as e:
            problem = f'step `{run.step}`: {e}'
        ending = run.finish()
        problem = problem or '; '.join(ending)
        if problem:
            print(f'QA soak: FAIL after {done} rounds and part of the next {rounds}: {problem}; scratch {short(run.dir)}')
            return 1
        shutil.rmtree(run.dir, ignore_errors=True)
        done += rounds
        print(f'{done} of {args.rounds} rounds', flush=True)
    print(f'QA soak: PASS {done} rounds')
    return 0


def action_names(sources: list[str]) -> list[str]:
    """Every `namespace::Name` the `actions!(namespace, [Name, …])` lists in the sources declare."""
    return sorted(f'{ns}::{name}' for text in sources
                  for ns, body in re.findall(r'actions!\(\s*(\w+)\s*,\s*\[(.*?)\]', text, re.S)
                  for name in re.findall(r'\b[A-Z]\w*', re.sub(r'//.*', '', body)))


def cmd_actions(args) -> int:
    names = action_names([p.read_text(encoding='utf-8', errors='replace') for p in (ROOT / 'src').rglob('*.rs')])
    print(' '.join(n for n in names if args.text.lower() in n.lower()) or f'no action named like {args.text!r}')
    return 0


def cmd_measure(args) -> int:
    print('measuring the release build (cargo build --release takes about a minute when stale)', file=sys.stderr)
    started = time.monotonic()
    return report('app', suite_app(), args.json, time.monotonic() - started)


def parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog='app.py', description=__doc__.split('\n')[0])
    sub = parser.add_subparsers(dest='command', required=True)

    def command(name: str, run, session: bool = True, **kwargs):
        p = sub.add_parser(name, **kwargs)
        p.set_defaults(run=run)
        if session:
            p.add_argument('--session', default='default', help='which running app (default: default)')
        return p

    p = command('start', cmd_start, help='build if stale, start the app on a scratch library, wait until ready')
    p.add_argument('--release', action='store_true')
    p.add_argument('--library', type=Path, help='start on a copy of this library file (and the media/ beside it)')
    p.add_argument('--seed', default='', help=f'comma-separated: {" ".join([*SEEDS, *SEED_SETS])}')
    p.add_argument('--front', action='store_true', help='bring the app to the front (it takes the keyboard): needed for screenshots of the operator window')
    p = command('send', cmd_send, help='run command lines; prints the state fields that changed')
    p.add_argument('lines', nargs='+', metavar='LINE')
    p.add_argument('--wait', nargs='+', action='extend', default=[], metavar='FIELD=VALUE',
                   help='then wait for these (also FIELD!=VALUE); after the lines, as everything behind it is a condition')
    p.add_argument('--timeout', type=float, default=10)
    p = command('state', cmd_state, help='the named fields, or all of them')
    p.add_argument('fields', nargs='*', metavar='FIELD')
    p = command('wait', cmd_wait, help='wait for fields to take values')
    p.add_argument('conditions', nargs='+', metavar='FIELD=VALUE')
    p.add_argument('--timeout', type=float, default=10)
    p = command('shot', cmd_shot, help='a PNG of one window; prints its path')
    p.add_argument('window', nargs='?', default='operator', choices=list(TITLES))
    p.add_argument('--out', type=Path)
    p.add_argument('--title', help='pick the window by this title instead')
    p.add_argument('--full', action='store_true', help='keep every pixel of a Retina capture (4 times the image)')
    p = command('stop', cmd_stop, help='quit the app, report exit code and new log lines, remove the scratch folder')
    p.add_argument('--keep', action='store_true', help='keep the scratch folder')
    p = command('e2e', cmd_e2e, session=False, help='the scripted suite: exit 0 pass, 1 a scenario failed, 2 could not run')
    p.add_argument('--only', nargs='+', metavar='NAME', help=f'of: {" ".join(SCENARIOS)}')
    p.add_argument('--jobs', type=int, default=JOBS, help=f'scenarios at a time, but for those marked alone (default here: {JOBS})')
    p.add_argument('--release', action='store_true')
    p.add_argument('--keep', action='store_true', help='keep the scratch folders of passing scenarios too')
    p.add_argument('--json', action='store_true', help='one JSON object instead')
    p = command('soak', cmd_soak, session=False, help='outputs open and close while videos start, for as long as asked: exit 0 pass, 1 the app froze, failed or would not quit')
    p.add_argument('--rounds', type=int, default=300, help='about 2 s each (default: 300)')
    p.add_argument('--outputs', type=int, choices=(1, 2), default=1)
    p.add_argument('--changing', action='store_true', help='the video changes too while the outputs open and close')
    p.add_argument('--release', action='store_true')
    p.add_argument('--exe', type=Path, help='this build of the app instead')
    p = command('measure', cmd_measure, session=False, help='startup, idle CPU and memory, transition pacing, binary size (release build)')
    p.add_argument('--json', action='store_true', help='one JSON object instead')
    p = command('actions', cmd_actions, session=False, help='the names `action/<name>` takes, read from src/')
    p.add_argument('text', nargs='?', default='', help='only names containing this')
    command('selftest', lambda args: selftest(), session=False, help='check the driver\'s own logic: no app, under 2 s')
    return parser


def main(argv: list[str]) -> int:
    if argv[:1] == ['_supervise']:
        return supervise(argv[1], argv[2])
    for stream in (sys.stdout, sys.stderr):  # a Windows pipe defaults to the ANSI code page, which has no `…`
        if hasattr(stream, 'reconfigure'):
            stream.reconfigure(encoding='utf-8', errors='replace')
    args = parser().parse_args(argv)
    try:
        return args.run(args)
    except QaError as e:
        print(f'app.py {args.command}: {e}', file=sys.stderr)
        return 2


if __name__ == '__main__':
    sys.exit(main(sys.argv[1:]))

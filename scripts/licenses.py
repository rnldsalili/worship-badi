#!/usr/bin/env python3
"""Writes THIRD-PARTY-LICENSES.txt: the libraries built into the app, on every system, with their license texts.

    python3 -I scripts/licenses.py            write it (run this after a dependency changed)
    python3 -I scripts/licenses.py --check    exit 1 if it is out of date, 2 if cargo can't say (cargo fetch helps)

A library offered under Apache-2.0 among others is used under Apache-2.0, whose text is then there once. Texts a crate's
package leaves out are in scripts/licenses/, copied from its repository.
"""

import json
import re
import subprocess
import sys
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'THIRD-PARTY-LICENSES.txt'
COPIES = ROOT / 'scripts' / 'licenses'
TARGETS = ('aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu',
           'aarch64-unknown-linux-gnu')
RULE = '=' * 80

# Crates whose package has no license text -> the file in scripts/licenses/.
MISSING = {
    'block2': 'objc2', 'harfrust': 'harfrust', 'objc-sys': 'objc2', 'objc2': 'objc2', 'objc2-app-kit': 'objc2',
    'objc2-encode': 'objc2', 'objc2-foundation': 'objc2', 'qrcodegen': 'qrcodegen', 'rust-i18n-support': 'rust-i18n',
    'seahash': 'seahash', 'taffy': 'taffy', 'zed-xim-ctext': 'zed-xim', 'zed-xim-parser': 'zed-xim',
}
# Other people's work inside a crate's package that is built into the app too: glob patterns of its license texts.
INSIDE = {
    'freetype-sys': ('freetype2/LICENSE.TXT', 'freetype2/docs/FTL.TXT', 'freetype2/src/bdf/README',
                     'freetype2/src/pcf/README', 'freetype2/src/gzip/zlib.h'),
    'krilla': ('icc/LICENSE',),
    'regex-syntax': ('src/unicode_tables/LICENSE-UNICODE',),
    'tracing-core': ('src/spin/LICENSE',),
    'wayland-protocols': ('protocols/COPYING',),
    'wayland-protocols-plasma': ('plasma-wayland-protocols/COPYING.LIB', 'plasma-wayland-protocols/LICENSES/*'),
}
# Wayland's protocol files, which these crates turn into code, each name their own authors.
PROTOCOLS = ('wayland-protocols', 'wayland-protocols-plasma', 'wayland-protocols-wlr')
LICENSE_FILE = re.compile(r'(licen[sc]e|copying|notice|copyright|unlicense|patents)(?!.*\.(rs|toml|svg)$)', re.I)
UNUSED_DIRS = {'tests', 'test', 'examples', 'benches', 'html5lib-tests', 'xml5lib-tests', '.cargo'}
# The files of a crate used under Apache-2.0 that say no more than that and what else it was offered under.
OFFERED = re.compile(r'(un)?licen[sc]e([-_.](apache|mit|zlib|bsd|isc|boost|bsl|0bsd|cc0|2\.0|md|txt|llvm|with|lgpl|exception|third|gpl).*)?$'
                     r'|copy(ing|right)(\..*)?$', re.I)

HEAD = f"""Third-party licenses

Worship Badi is built with the libraries below. Each stays under its own license; Worship Badi's own license is in
LICENSE, and NOTICES.md credits its font. Not every library is in the app on every system.

The source code of each library, in the version named, is at https://crates.io/crates/<name>/<version>.

- Rust's standard library is used under Apache-2.0. Copyright The Rust Project Developers
  (https://thanks.rust-lang.org). It holds memchr and data of Unicode, Inc., whose texts are below too.
- SQLite (in libsqlite3-sys) is in the public domain: https://sqlite.org/copyright.html
- Portions of this software are copyright © 2023 The FreeType Project (https://www.freetype.org). All rights reserved.
"""


class Unusable(Exception):
    """cargo cannot list the libraries (exit 2)."""


def cargo(*args: str) -> str:
    try:
        run = subprocess.run(['cargo', *args, '--locked', '--offline'], cwd=ROOT, capture_output=True, encoding='utf-8')
    except OSError as e:
        raise Unusable(f'cargo does not run: {e}') from e
    if run.returncode:
        raise Unusable(run.stderr.strip().splitlines()[-1] if run.stderr.strip() else 'cargo failed')
    return run.stdout


def shipped(target: str) -> set[tuple[str, str]]:
    """(name, version) of every crate linked into the app: no build scripts, macros or test dependencies."""
    out = cargo('tree', '-e', 'normal,no-proc-macro', '--target', target, '--prefix', 'none', '-f', '{p}')
    return {(name, version[1:]) for name, version in (line.split()[:2] for line in out.splitlines() if line)}


def read(path: Path) -> str:
    text = path.read_text(encoding='utf-8', errors='replace').lstrip('\ufeff').expandtabs()
    return '\n'.join(line.rstrip() for line in text.splitlines()).strip('\n')


def under_apache(license: str) -> bool:
    return ' AND ' not in license and 'Apache-2.0' in re.split(r'\s+OR\s+|\s*/\s*', license)


def texts_of(name: str, license: str, folder: Path) -> list[str]:
    files = sorted(f for f in folder.iterdir() if f.is_file() and LICENSE_FILE.match(f.name))
    if under_apache(license):
        files = [f for f in files if not OFFERED.match(f.name)]
    else:
        # "Unlicense OR MIT" and the like: one license is enough.
        files = [f for f in files if not re.match(r'unlicense|copying|.*apache', f.name, re.I)] or files
        if not files:
            if name not in MISSING:
                raise SystemExit(f'{name} has no license text: copy it from its repository to {COPIES}, and name it in MISSING')
            files = [COPIES / f'{MISSING[name]}.txt']
    known = set()
    for pattern in INSIDE.get(name, ()):
        inside = sorted(f for f in folder.glob(pattern) if f.is_file())
        if not inside:
            raise SystemExit(f'{name} no longer has {pattern}: look where its license went, and correct INSIDE')
        known.update(inside)
    for file in folder.rglob('*'):
        parts = file.relative_to(folder).parts
        if (len(parts) > 1 and file not in known and LICENSE_FILE.match(file.name) and file.is_file()
                and not UNUSED_DIRS.intersection(parts)):
            raise SystemExit(f'{name} holds {"/".join(parts)}: if that work is in the app, name the file in INSIDE')
    # As text: paths on Windows sort without regard to case, which gives another order.
    texts = [read(f) for f in [*files, *sorted(known, key=Path.as_posix)]]
    if name == 'freetype-sys':
        texts = [t[:t.index('*/') + 2] if t.startswith('/* zlib.h') else t for t in texts]
    if name in PROTOCOLS:
        found = (re.search(r'<copyright>(.*?)</copyright>', read(f), re.S) for f in sorted(folder.rglob('*.xml')))
        texts += [m[1].replace('<![CDATA[', '').replace(']]>', '').strip('\n').rstrip() for m in found if m]
    return texts


def document() -> str:
    with ThreadPoolExecutor() as pool:
        listing = pool.submit(cargo, 'metadata', '--format-version', '1')
        crates = sorted(set().union(*pool.map(shipped, TARGETS)))
        packages = {(p['name'], p['version']): p for p in json.loads(listing.result())['packages']}
    rows, texts, users, apache = [], {}, defaultdict(list), None
    for name, version in crates:
        package = packages[name, version]
        if package['source'] is None:
            continue
        license, folder = package['license'], Path(package['manifest_path']).parent
        if not license:
            raise SystemExit(f'{name} {version} declares no license')
        rows.append(f'{name} {version}: {"Apache-2.0" if under_apache(license) else license}')
        if apache is None and name == 'anyhow':
            apache = read(folder / 'LICENSE-APACHE')
        for text in texts_of(name, license, folder):
            key = ' '.join(text.split())
            texts.setdefault(key, text)
            if f'{name} {version}' not in users[key]:
                users[key].append(f'{name} {version}')
    if not apache or 'TERMS AND CONDITIONS FOR USE' not in apache:
        raise SystemExit('no Apache-2.0 text found where anyhow had it')
    parts = [HEAD, '\n'.join(rows) + '\n', f'{RULE}\nApache-2.0, for every library listed with it\n{RULE}\n\n{apache}\n']
    parts += [f'{RULE}\n{", ".join(users[key])}\n{RULE}\n\n{text}\n' for key, text in texts.items()]
    return '\n'.join(parts)


def main() -> int:
    try:
        text = document()
    except Unusable as e:
        print(f'cannot list the libraries: {e}', file=sys.stderr)
        return 2
    if '--check' in sys.argv[1:]:
        if OUT.exists() and OUT.read_text(encoding='utf-8') == text:
            return 0
        print(f'{OUT.name} is out of date: run python3 -I scripts/licenses.py and commit it', file=sys.stderr)
        return 1
    OUT.write_text(text, encoding='utf-8', newline='\n')
    print(f'{OUT.name}: {len(text) // 1024} KB')
    return 0


if __name__ == '__main__':
    sys.exit(main())

"""Keeps the website's cache rules true.

    python3 -I site/assets.py            names every file in public/fonts/ and public/img/ after its content
                                         and refreshes the CSP hashes of each page's inline style and script
    python3 -I site/assets.py --fonts    first subsets site/fonts/*.woff2 and the app's interface font into
                                         public/fonts/ (macOS: Core Text reads WOFF2; needs Homebrew's harfbuzz
                                         and brotli)
    python3 -I site/assets.py --avif     first makes the AVIF of each screenshot again from its WebP, which stays
                                         for older browsers (needs Homebrew's ffmpeg)
    python3 -I site/assets.py --check    changes nothing; exits 1 if a name or a hash is stale

public/_headers serves fonts/ and img/ as immutable for a year, so a changed file must get a new name: the first
8 hex digits of its SHA-256 sit before the extension (logo.0123abcd.webp), and index.html, start.html (the source of
"Getting started"), banner.html (the link preview's source) and the repository's README.md (which shows a screenshot)
are rewritten to match.
"""
import base64, ctypes, hashlib, html, os, re, struct, subprocess, sys, tempfile
from pathlib import Path

SITE = Path(__file__).resolve().parent
PUBLIC, PAGE = SITE / 'public', SITE / 'public' / 'index.html'
REFERRERS = [PAGE, SITE / 'start.html', SITE / 'banner.html', SITE.parent / 'README.md']
# The app's interface font, Manrope, for headings and buttons.
APP_FONTS = {'manrope-600-latin': 'SemiBold.ttf', 'manrope-700-latin': 'Bold.ttf'}
# The fonts keep ASCII, the no-break space and the typographic marks English text uses, plus anything else
# index.html holds: new page text in another script or with accents needs `--fonts` again.
KEEP = {*range(0x20, 0x7f), 0xa0, 0x2013, 0x2014, 0x2018, 0x2019, 0x201c, 0x201d, 0x2026}
# The home page's pictures that aren't named like the features page's.
HOME_PICTURES = ('sky-', 'slide-', 'practice', 'stage-tablet', 'check-service', 'lock', 'projector-lost', 'resume', 'search', 'two-languages', 'bible',
                 'listener', 'inbox-package', 'clip-')
HASHED = re.compile(r'^(?P<stem>.+?)(?:\.[0-9a-f]{8})?(?P<ext>\.[a-z0-9]+)$')
# Their names, their CSP and the characters of the fonts are kept true for every page.
PAGES = [PAGE, *sorted(PUBLIC.glob('*/index.html'))]


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()[:8]


def name_files(texts: dict[Path, str], check: bool) -> list[str]:
    stale = []
    for folder in ('fonts', 'img'):
        for f in sorted((PUBLIC / folder).iterdir()):
            m = HASHED.match(f.name)
            if f.suffix == '.json' or not m:
                continue
            want = f'{m["stem"]}.{digest(f.read_bytes())}{m["ext"]}'
            ref = re.compile(rf'{folder}/{re.escape(m["stem"])}(?:\.[0-9a-f]{{8}})?{re.escape(m["ext"])}')
            new = {k: ref.sub(f'{folder}/{want}', v) for k, v in texts.items()}
            if want != f.name or new != texts:
                stale.append(f'{folder}/{f.name} → {want}')
            texts.update(new)
            if not check and want != f.name:
                f.rename(f.with_name(want))
                note = f.with_name(f.name + '.json')
                if note.exists():
                    note.rename(f.with_name(want + '.json'))
    return stale


def csp(page: str) -> str:
    def h(kind):
        return ' '.join(f"'sha256-{base64.b64encode(hashlib.sha256(b.encode()).digest()).decode()}'"
                        for b in re.findall(rf'<{kind}>(.*?)</{kind}>', page, re.S))
    policy = f"default-src 'self'; style-src {h('style')}; script-src {h('script')} https://static.cloudflareinsights.com; " \
             "connect-src 'self' https://cloudflareinsights.com; base-uri 'none'; form-action 'none'"
    return re.sub(r'(<meta http-equiv="Content-Security-Policy" content=")[^"]*', lambda m: m[1] + policy, page)


def decode(woff2: bytes) -> dict[str, bytes]:
    """Through Core Text, which reads WOFF2."""
    cf = ctypes.CDLL('/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation')
    ct = ctypes.CDLL('/System/Library/Frameworks/CoreText.framework/CoreText')
    vp = ctypes.c_void_p
    for f, res, args in [(cf.CFDataCreate, vp, [vp, ctypes.c_char_p, ctypes.c_long]), (cf.CFArrayGetCount, ctypes.c_long, [vp]),
                         (cf.CFArrayGetValueAtIndex, vp, [vp, ctypes.c_long]), (cf.CFDataGetLength, ctypes.c_long, [vp]),
                         (cf.CFDataGetBytePtr, vp, [vp]), (ct.CTFontManagerCreateFontDescriptorsFromData, vp, [vp]),
                         (ct.CTFontCreateWithFontDescriptor, vp, [vp, ctypes.c_double, vp]),
                         (ct.CTFontCopyAvailableTables, vp, [vp, ctypes.c_uint32]),
                         (ct.CTFontCopyTable, vp, [vp, ctypes.c_uint32, ctypes.c_uint32])]:
        f.restype, f.argtypes = res, args
    descs = ct.CTFontManagerCreateFontDescriptorsFromData(cf.CFDataCreate(None, woff2, len(woff2)))
    # A variable font gives one descriptor per named instance; all share the same tables.
    assert descs and cf.CFArrayGetCount(descs), 'Core Text cannot read this font'
    font = ct.CTFontCreateWithFontDescriptor(cf.CFArrayGetValueAtIndex(descs, 0), 12.0, None)
    tags = ct.CTFontCopyAvailableTables(font, 0)  # the tags themselves, not CFNumbers
    tables = {}
    for i in range(cf.CFArrayGetCount(tags)):
        tag = (cf.CFArrayGetValueAtIndex(tags, i) or 0) & 0xFFFFFFFF
        data = ct.CTFontCopyTable(font, tag, 0)
        tables[tag.to_bytes(4, 'big').decode('latin-1')] = ctypes.string_at(cf.CFDataGetBytePtr(data), cf.CFDataGetLength(data))
    return tables


def sfnt(tables: dict[str, bytes]) -> bytes:
    """A TrueType file of these tables (checksums left at zero: only hb-subset reads it)."""
    tags = sorted(tables)
    head, body, offset = struct.pack('>IHHHH', 0x00010000, len(tags), 0, 0, 0), b'', 12 + 16 * len(tags)
    for tag in tags:
        head += struct.pack('>4sIII', tag.encode('latin-1'), 0, offset, len(tables[tag]))
        padded = tables[tag] + b'\0' * (-len(tables[tag]) % 4)
        body, offset = body + padded, offset + len(padded)
    return head + body


def tables_of(ttf: bytes) -> dict[str, bytes]:
    n = struct.unpack('>H', ttf[4:6])[0]
    out = {}
    for i in range(n):
        tag, _, off, length = struct.unpack('>4sIII', ttf[12 + 16 * i:28 + 16 * i])
        out[tag.decode('latin-1')] = ttf[off:off + length]
    return out


def base128(n: int) -> bytes:
    out = [n & 0x7f]
    while n := n >> 7:
        out.insert(0, 0x80 | n & 0x7f)
    return bytes(out)


def woff2(ttf: bytes) -> bytes:
    """WOFF2 with every table stored as is (the null transform), compressed together with brotli."""
    tables = tables_of(ttf)
    # loca right after glyf, as decoders expect; the rest by tag.
    tags = sorted(tables, key=lambda t: ('glyf' if t == 'loca' else t, t == 'loca'))
    directory = b''
    for tag in tags:
        # 63: the tag follows in full. Transform version 3 is the null transform for glyf and loca, 0 for the rest.
        directory += bytes([63 | (3 << 6 if tag in ('glyf', 'loca') else 0)]) + tag.encode('latin-1') + base128(len(tables[tag]))
    with tempfile.NamedTemporaryFile() as raw:
        raw.write(b''.join(tables[t] for t in tags))
        raw.flush()
        packed = subprocess.run(['brotli', '-c', '-q', '11', '-w', '24', raw.name], capture_output=True, check=True).stdout
    sfnt_size = 12 + 16 * len(tags) + sum(len(t) + -len(t) % 4 for t in tables.values())
    length = 48 + len(directory) + len(packed)
    length += -length % 4
    header = struct.pack('>4sIIHHIIHHIIIII', b'wOF2', struct.unpack('>I', ttf[:4])[0], length, len(tags), 0, sfnt_size,
                         len(packed), 1, 0, 0, 0, 0, 0, 0)
    return (header + directory + packed).ljust(length, b'\0')


def subset_fonts(pages: str) -> None:
    text = html.unescape(re.sub(r'<[^>]+>', ' ', pages))
    keep = KEEP | {ord(c) for c in text if ord(c) > 0x7e}
    unicodes = ','.join(f'{c:x}' for c in sorted(keep))
    sources = {src.stem: (src, decode) for src in sorted((SITE / 'fonts').glob('*.woff2'))}
    sources |= {stem: (SITE.parent / 'assets' / 'font' / name, tables_of) for stem, name in APP_FONTS.items()}
    for stem, (src, read) in sources.items():
        tables = read(src.read_bytes())
        # hb-subset cannot cut an old-style kern table (Permanent Marker's only kerning) and drops it: keep the
        # glyph ids instead, so the whole table still points at the right glyphs.
        kern = ['--retain-gids'] if 'kern' in tables else []
        with tempfile.TemporaryDirectory() as tmp:
            full, cut = Path(tmp, 'full.ttf'), Path(tmp, 'cut.ttf')
            full.write_bytes(sfnt(tables))
            # tnum: the demo's slide count uses tabular figures; hb-subset keeps the usual features otherwise.
            subprocess.run(['hb-subset', str(full), f'--unicodes={unicodes}', '--layout-features+=tnum', *kern, '-o', str(cut)], check=True)
            ttf = cut.read_bytes()
        if kern:
            ttf = sfnt({**tables_of(ttf), 'kern': tables['kern']})
        out = woff2(ttf)
        # Decoders recompute head.checkSumAdjustment (bytes 8-11) for the font they rebuild; the rest must match.
        same = lambda t: {k: v[:8] + v[12:] if k == 'head' else v for k, v in t.items()}
        assert same(decode(out)) == same(tables_of(ttf)), f'{src.name}: the WOFF2 does not read back to its tables'
        for old in (PUBLIC / 'fonts').glob(f'{stem}.*woff2'):
            old.unlink()
        (PUBLIC / 'fonts' / f'{stem}.woff2').write_bytes(out)
        print(f'{src.name}: {src.stat().st_size:,} → {len(out):,} B')


def make_avifs() -> None:
    for old in (PUBLIC / 'img').glob('*.avif'):
        old.unlink()
    for src in sorted((PUBLIC / 'img').glob('*.webp')):
        stem = HASHED.match(src.name)['stem']
        if stem.startswith(('window-', 'theme-', 'output', 'panel-', 'phone-', 'feature-', *HOME_PICTURES)):
            subprocess.run(['ffmpeg', '-v', 'error', '-i', str(src), '-c:v', 'libsvtav1', '-preset', '4', '-crf', '32',
                            '-svtav1-params', 'lp=1:avif=1', '-pix_fmt', 'yuv420p10le', '-frames:v', '1',
                            str(src.with_name(f'{stem}.avif'))],
                           env={**os.environ, 'SVT_LOG': '1'}, check=True)


def main() -> int:
    check, fonts = '--check' in sys.argv, '--fonts' in sys.argv
    if '--avif' in sys.argv and not check:
        make_avifs()
    if fonts and not check:
        subset_fonts(''.join(p.read_text(encoding='utf-8') for p in PAGES))
    texts = {f: f.read_text(encoding='utf-8') for f in {*PAGES, *REFERRERS}}
    stale = name_files(texts, check)
    renamed = bool(stale)
    for page in PAGES:
        texts[page] = csp(texts[page])
        if texts[page] != page.read_text(encoding='utf-8') and not renamed:
            stale.append(f'{page.relative_to(PUBLIC)}: the CSP hashes')
    for s in stale:
        print(('stale: ' if check else 'updated: ') + s)
    if check:
        return 1 if stale else 0
    for f, text in texts.items():
        f.write_text(text, encoding='utf-8')
    return 0


if __name__ == '__main__':
    sys.exit(main())

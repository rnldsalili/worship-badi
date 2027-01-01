"""Makes every page of the website but the home page: the features page out of README.md, so there is one guide,
"Getting started", the download page, and the pages that compare other apps.

    python3 -I site/features.py           writes those pages in site/public/
    python3 -I site/features.py --check   changes nothing; exits 1 if a page is stale

The words are README.md's "User guide", "Keys" and "Command URLs"; features.toml groups them, features.html is the page
around them, and the header, footer, sky, fonts and shared style come from public/index.html, with inner.css after them.
"Getting started" is start.html, the download page is download.html with the files of the version in Cargo.toml, and the
pages in compare.toml are compare.html around their file in compare/, with the same parts. It reads only the Markdown
the README uses and stops at anything else, at a guide heading features.toml doesn't name, and at a link that leads nowhere.
"""
import html, importlib.util, re, struct, sys, tomllib
from pathlib import Path

sys.dont_write_bytecode = True  # importing assets.py leaves no __pycache__
SITE = Path(__file__).resolve().parent
README, LANDING = SITE.parent / 'README.md', SITE / 'public' / 'index.html'
REPO = 'https://github.com/rnldsalili/worship-badi'
PARTS = ('User guide', 'Keys', 'Command URLs')
# The home page's style rules every page shares, by what each selector starts with. The header and the footer are cut
# out of the home page with them: the header brings its own `.dusk`, the footer needs one around it.
SHARED = re.compile(r'(\*|html|body|h[1-3]|p|a|code|kbd|footer|:root|::selection|:focus-visible|\[(id|hidden)\]|\.(dusk|wrap|skip|vh|btn|top|name|fine|sky))(?![\w-])')
ITEM = re.compile(r'(-|\d+\.) +(?=\S)')
MODIFIERS = {'⌘': 'Ctrl', '⌃': 'Ctrl', '⌥': 'Alt', '⇧': 'Shift'}
# ⌘ before a full stop ends a sentence: no key of the app is ⌘ and a full stop.
KEY = re.compile(r'([⌃⌥⇧⌘]+)(F\d+|Esc|Enter|Tab|Space|[A-Z0-9,/↑↓←→])?')


def stop(why: str):
    sys.exit(f'features.py: {why}')


def esc(s: str) -> str:
    return html.escape(s, quote=False)


def slug(heading: str) -> str:
    """The anchor GitHub gives a heading."""
    return re.sub(r'[^\w\- ]', '', heading.lower()).replace(' ', '-')


class Markdown:
    def __init__(self, link, mac_keys):
        self.link, self.mac_keys, self.as_written = link, set(mac_keys), False

    def key(self, mac: str) -> str:
        """One key, the Mac way and the Windows and Linux way: the page's switch shows one of them."""
        if mac in self.mac_keys:
            tag = '' if self.as_written else ' <small class="mac">Mac only</small>'
            return f'<kbd>{mac}</kbd>{tag}'
        if self.as_written or not (m := KEY.fullmatch(mac)):
            return f'<kbd>{esc(mac)}</kbd>'
        if '⌃' in mac:
            stop(f'{mac} has no key on Windows and Linux: add it to mac_keys in features.toml')
        names = [MODIFIERS[c] for c in '⌘⌥⇧' if c in m[1]] + ([m[2]] if m[2] else [])
        return f'<kbd><b>{mac}</b><i>{"+".join(names)}</i></kbd>'

    def text(self, s: str) -> str:
        out, at = '', 0
        for m in KEY.finditer(s):
            out, at = out + esc(s[at:m.start()]) + self.key(m[0]), m.end()
        return out + esc(s[at:])

    def inline(self, s: str) -> str:
        out, plain, i = '', '', 0

        def until(mark, start):
            end = s.find(mark, start)
            while mark == '*' and end >= 0 and s[end:end + 2] == '**':
                end = s.find('*', end + 2)
            if end <= start:
                stop(f'no closing {mark} in: {s}')
            return end
        while i < len(s):
            c, piece = s[i], None
            if c == '\\' and s[i + 1:i + 2] in set('\\`*_[]<>|#'):
                plain, i = plain + s[i + 1], i + 2
                continue
            if c == '`':
                end = until('`', i + 1)
                piece, after = f'<code>{esc(s[i + 1:end])}</code>', end + 1
            elif s.startswith('***', i):
                end = until('***', i + 3)
                piece, after = f'<strong><em>{self.inline(s[i + 3:end])}</em></strong>', end + 3
            elif s.startswith('**', i):
                end = until('**', i + 2)
                piece, after = f'<strong>{self.inline(s[i + 2:end])}</strong>', end + 2
            elif c == '*':
                end = until('*', i + 1)
                piece, after = f'<em>{self.inline(s[i + 1:end])}</em>', end + 1
            elif c == '[' and (m := re.compile(r'\[([^\[\]]+)\]\(([^()\s]+)\)').match(s, i)):
                piece, after = f'<a href="{html.escape(self.link(m[2]))}">{self.inline(m[1])}</a>', m.end()
            elif s.startswith('![', i) or re.compile(r'</?[A-Za-z!]|&\w+;|(?<!\w)_\w|\]\(|~~').match(s, i):
                stop(f'Markdown this script cannot read at "{s[i:i + 30]}" in: {s}')
            if piece is None:
                plain, i = plain + c, i + 1
            else:
                out, plain, i = out + self.text(plain) + piece, '', after
        return out + self.text(plain)

    def block(self, s: str) -> str:
        """The text of a paragraph, an item or a cell. One that explains ⌘ as Ctrl keeps its keys as written."""
        was = self.as_written
        self.as_written = was or '⌘' in s and 'Ctrl' in s
        out = self.inline(s)
        self.as_written = was
        return out

    def keys(self, cell: str) -> str:
        """A cell of a table's Key column: every word is a key, except what joins them."""
        out = ''
        for piece in re.split(r'( · | / | or )', cell.replace('`', '')):
            if piece in (' · ', ' / ', ' or '):
                out += piece
            else:
                out += ' '.join(map(self.key, [piece] if piece.endswith(' key') else piece.split()))
        return out

    def table(self, rows: list[str]) -> str:
        cells = [[c.strip() for c in re.split(r'(?<!\\)\|', r.strip())[1:-1]] for r in rows]
        head, rule, *body = cells
        if not all(re.fullmatch('-+', c) for c in rule) or any(len(r) != len(head) for r in cells):
            stop(f'a table this script cannot read: {rows[0]}')
        # The roles stay when a phone's style lays the rows out as blocks.
        out = '<table role="table"><thead role="rowgroup"><tr role="row">'
        out += ''.join(f'<th role="columnheader" scope="col">{self.block(c)}</th>' for c in head) + '</tr></thead><tbody role="rowgroup">\n'
        for r in body:
            out += '<tr role="row">'
            out += ''.join(f'<td role="cell">{self.keys(c) if h == "Key" else self.block(c)}</td>' for h, c in zip(head, r)) + '</tr>\n'
        return out + '</tbody></table>\n'

    def blocks(self, lines: list[str]) -> str:
        out, i = '', 0
        while i < len(lines):
            line = lines[i]
            if not line.strip():
                i += 1
            elif line.startswith('```'):
                end = next((n for n in range(i + 1, len(lines)) if lines[n].rstrip() == '```'), None) or stop('a code block without an end')
                out += f'<pre tabindex="0"><code>{esc(chr(10).join(lines[i + 1:end]))}</code></pre>\n'
                i = end + 1
            elif line.startswith('|'):
                end = i
                while end < len(lines) and lines[end].startswith('|'):
                    end += 1
                out += self.table(lines[i:end])
                i = end
            elif ITEM.match(line):
                made, i = self.list(lines, i)
                out += made
            elif re.match(r'\s|[>+*#=~] |[>#=~]|---|<', line):
                stop(f'Markdown this script cannot read: {line}')
            else:
                end = i + 1
                while end < len(lines) and lines[end].strip() and not re.match(r'- |1\. |\||```|#', lines[end]):
                    end += 1
                out += f'<p>{self.block(" ".join(l.strip() for l in lines[i:end]))}</p>\n'
                i = end
        return out

    def list(self, lines: list[str], i: int) -> tuple[str, int]:
        numbered = lines[i][0].isdigit()
        items = []
        while i < len(lines) and (m := ITEM.match(lines[i])) and m[1][0].isdigit() == numbered:
            if numbered and int(m[1][:-1]) != len(items) + 1:
                stop(f'a list that does not count 1, 2, 3: {lines[i]}')
            indent, item = m.end(), [lines[i][m.end():]]
            i += 1
            while i < len(lines) and (not lines[i].strip() or lines[i].startswith(' ')):
                if lines[i].strip() and not lines[i].startswith(' ' * indent):
                    stop(f'a list item continues at the wrong indent: {lines[i]}')
                item.append(lines[i][indent:])
                i += 1
            if i < len(lines) and item[-1].strip() and not ITEM.match(lines[i]):
                stop(f'indent this line under its list item: {lines[i]}')
            items.append(re.sub(r'^<p>(.*?)</p>\n', r'\1', self.blocks(item), count=1).strip())
        tag = 'ol' if numbered else 'ul'
        def alone(x):
            return ' class="alone"' if re.fullmatch('<a [^>]*>[^<]*</a>', x) else ''
        return f'<{tag}>\n' + ''.join(f'<li{alone(x)}>{x}</li>\n' for x in items) + f'</{tag}>\n', i


def read_guide(text: str, split: list[str]) -> tuple[dict[str, dict], set[str]]:
    """Every section of the guide by its heading, and every anchor README.md has."""
    sections, anchors = {}, set()
    part = current = parent = None
    fenced = False

    def begin(name, anchor):
        nonlocal current
        if name in sections:
            stop(f'README.md has two guide headings "{name}"')
        sections[name] = current = {'id': anchor, 'lines': []}
    for line in text.splitlines():
        fenced ^= line.startswith('```')
        if not fenced and (m := re.match(r'(#+) +(.+?)\s*$', line)):
            level, name = len(m[1]), m[2]
            anchor, n = slug(name), 1
            while anchor in anchors:  # as GitHub does for a second heading of the same name
                anchor, n = f'{slug(name)}-{n}', n + 1
            anchors.add(anchor)
            if level <= 2:
                part, current, parent = name if name in PARTS else None, None, None
                if part and part != 'User guide':
                    begin(name, anchor)
            elif part:
                begin(name, anchor)
                parent = name
        elif parent in split and (m := re.match(r'\*\*([^*]+)\.\*\* +(.*)', line)):
            begin(m[1], f'{slug(parent)}-{slug(m[1])}')
            current['lines'].append(m[2])
        elif current:
            current['lines'].append(line)
        elif part and line.strip():
            stop(f'text before the first heading of "{part}": {line}')
    return sections, anchors


def style_rules(css: str) -> str:
    """The landing page's own rules for what both pages have, with the media queries they stand in."""
    css, out, i = re.sub(r'/\*.*?\*/', '', css, flags=re.S), '', 0
    while (brace := css.find('{', i)) >= 0:
        depth, end = 1, brace + 1
        while depth:
            depth += {'{': 1, '}': -1}.get(css[end], 0)
            end += 1
        head, body = css[i:brace].strip(), css[brace + 1:end - 1]
        i = end
        if head.startswith('@media'):
            inner = style_rules(body)
            out += f'{head} {{\n{inner}}}\n' if inner else ''
        elif head in ('@font-face', '@view-transition') or not head.startswith('@') and all(SHARED.match(s.strip()) for s in head.split(',')):
            out += f'{head} {{ {" ".join(body.split())} }}\n'
    return out


def webp_size(data: bytes) -> tuple[int, int]:
    kind = data[12:16]
    if kind == b'VP8X':
        return int.from_bytes(data[24:27], 'little') + 1, int.from_bytes(data[27:30], 'little') + 1
    if kind == b'VP8L':
        bits = int.from_bytes(data[21:25], 'little')
        return (bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1
    w, h = struct.unpack('<HH', data[26:30])
    return w & 0x3fff, h & 0x3fff


def figure(f: dict, landing: str) -> str:
    def find(ext):
        files = [p for p in (SITE / 'public' / 'img').glob(f'{f["picture"]}.*') if re.fullmatch(rf'(\.[0-9a-f]{{8}})?\.{ext}', p.name[len(f['picture']):])]
        if len(files) > 1 or ext == 'webp' and not files:
            stop(f'{f["picture"]}: {len(files)} .{ext} files in public/img')
        return files[0] if files else None
    webp, avif = find('webp'), find('avif')
    source = f'<source srcset="../img/{avif.name}" type="image/avif">' if avif else ''
    shown = re.search(rf'<img [^>]*src="img/{re.escape(webp.name)}"[^>]*>', landing)
    said = shown and re.search(r'alt="([^"]*)"', shown[0])
    alt = html.escape(f['alt']) if 'alt' in f else said[1] if said else stop(f'{f["picture"]} needs an alt text in features.toml')
    w, h = webp_size(webp.read_bytes())  # screenshots have two pixels to a point
    caption = f'<figcaption>{esc(f["caption"])}</figcaption>' if 'caption' in f else ''
    return (f'<figure><picture>{source}<img src="../img/{webp.name}" '
            f'alt="{alt}" width="{w // 2}" height="{h // 2}" loading="lazy" decoding="async"></picture>{caption}</figure>\n')


def make() -> dict[str, str]:
    data = tomllib.loads((SITE / 'features.toml').read_text(encoding='utf-8'))
    landing = LANDING.read_text(encoding='utf-8')
    sections, anchors = read_guide(README.read_text(encoding='utf-8'), data['split'])
    used, ids = set(), {s['id'] for s in sections.values()}

    def take(name):
        if name not in sections:
            stop(f'features.toml names "{name}", which is no heading of the guide in README.md')
        if name in used:
            stop(f'features.toml names "{name}" twice')
        used.add(name)
        return sections[name]

    def link(to):
        if to.startswith('#'):
            if to[1:] not in anchors:
                stop(f'README.md links to {to}, and has no such heading')
            return to if to[1:] in ids else f'{REPO}{to}'
        return to if to.startswith('https://') else f'{REPO}/blob/main/{to}'
    md = Markdown(link, data['mac_keys'])

    def heading(level, s, name, extra=''):
        name = md.inline(name)
        return f'<div class="head"><h{level}>{name}{extra}</h{level}><a class="hash" href="#{s["id"]}" aria-label="Link to {html.escape(re.sub("<[^>]+>", "", name))}">#</a></div>\n'
    nav = browse = guide = ''
    for g in data['group']:
        intro = take(g['intro']) if 'intro' in g else None
        gid = intro['id'] if intro else slug(g['name'])
        if not intro and gid in anchors:
            stop(f'the group "{g["name"]}" needs another name: README.md has a heading with the link #{gid}')
        name = esc(g['name'])
        nav += f'<li><a href="#{gid}">{name}</a></li>\n'
        browse += f'<section data-group="{gid}">\n<h3>{name}</h3>\n<ul>\n'
        guide += f'<section class="group" id="{gid}">\n<h2>{name}</h2>\n' + (md.blocks(intro['lines']) if intro else '')
        for f in g['features']:
            s, title, mac = take(f['heading']), f.get('name', f['heading']), f.get('mac', False)
            tag = ' <small class="mac">Mac only</small>' if mac else ''
            line = md.inline(f['line'])
            browse += f'<li data-for="{s["id"]}"><a href="#{s["id"]}">{md.inline(title)}</a>{tag}<p>{line}</p></li>\n'
            md.as_written = mac
            guide += f'<article id="{s["id"]}">\n' + heading(3, s, title, tag) + (figure(f, landing) if 'picture' in f else '') + md.blocks(s['lines'])
            for sub in f.get('with', []):
                guide += f'<div id="{sections[sub]["id"] if sub in sections else ""}">\n' + heading(4, take(sub), sub) + md.blocks(sections[sub]['lines']) + '</div>\n'
            md.as_written = False
            guide += '</article>\n'
        browse += '</ul>\n</section>\n'
        guide += '</section>\n'
    if missing := [n for n in sections if n not in used]:
        stop('README.md has guide headings features.toml does not name: ' + ', '.join(missing))

    def cut(pattern):
        found = re.findall(pattern, landing, re.S)
        return '\n'.join(found) if found else stop(f'public/index.html has nothing like {pattern}')

    def moved(part):
        return re.sub(r'(href|src|srcset)="(#|img/|fonts/|features/|start/|download/|[a-z]+(?:-[a-z]+)+/")', r'\1="../\2', part)
    version = tomllib.loads((SITE.parent / 'Cargo.toml').read_text(encoding='utf-8'))['package']['version']
    fill = {k: html.escape(v) for k, v in data.items() if isinstance(v, str)}
    fill |= {'version': version, 'files': f'{REPO}/releases/download/v{version}/Worship-Badi-{version}-'}
    fill |= {'links': moved(cut(r'<link rel="(?:icon|apple-touch-icon|preload)"[^>]*>')), 'social': cut(r'<meta property="og:image[^>]*>'),
             'style': style_rules(cut(r'<style>(.*?)</style>')).replace('url("fonts/', 'url("../fonts/') + (SITE / 'inner.css').read_text(encoding='utf-8'),
             'sky': re.sub(r'srcset="[^"]*"', lambda m: m[0].replace(' img/', ' ../img/'), moved(re.search(r'<div class="sky".*?</div>', landing, re.S)[0])),
             'header': moved(cut(r'<header class="top dusk">.*?</header>')).replace('href="../#main"', 'href="../"'), 'footer': moved(cut(r'<footer>.*?</footer>')),
             'analytics': cut(r'<script type="module"[^>]*></script>'),
             'nav': nav, 'browse': browse, 'guide': guide}
    # -I keeps this folder off the import path.
    spec = importlib.util.spec_from_file_location('assets', SITE / 'assets.py')
    assets = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(assets)

    def page(name, template, fill):
        made = re.sub(r'\{\{(\w+)\}\}', lambda m: fill[m[1]], (SITE / template).read_text(encoding='utf-8'))
        # In the header and the footer, a link to the page itself.
        return assets.csp(made.replace(f'<a href="../{name}/">', '<a href="./" aria-current="page">'))
    pages = {name: page(name, f'{name}.html', fill) for name in ('features', 'start', 'download')}
    for name, about in tomllib.loads((SITE / 'compare.toml').read_text(encoding='utf-8')).items():
        body = (SITE / 'compare' / f'{name}.html').read_text(encoding='utf-8').replace('{{sky}}', fill['sky'])
        own = {k: html.escape(v) for k, v in about.items()} | {'slug': name, 'body': body}
        pages[name] = page(name, 'compare.html', fill | own)
    return pages


def main() -> int:
    stale = False
    for name, page in make().items():
        out = SITE / 'public' / name / 'index.html'
        if out.exists() and out.read_text(encoding='utf-8') == page:
            continue
        stale = True
        if '--check' in sys.argv:
            print(f'stale: {name}/index.html (run python3 -I site/features.py)')
            continue
        out.parent.mkdir(exist_ok=True)
        out.write_text(page, encoding='utf-8')
        print(f'updated: {name}/index.html')
    return int(stale and '--check' in sys.argv)


if __name__ == '__main__':
    sys.exit(main())

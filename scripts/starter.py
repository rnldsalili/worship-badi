#!/usr/bin/env python3
"""Builds the Bible the app downloads, in site/public/bibles/, and the sample service, assets/starter/sample.wbservice.

  python3 -I scripts/starter.py [eng-kjv2006_usfx.zip]

With the zip from https://ebible.org/find/details.php?id=eng-kjv2006 (USFX) it rebuilds the Bible; without it, the
Bible stays as it is. A changed one becomes another file, named after its content, and src/download.rs and the site's
page then name that one. The files of earlier versions stay, unchanged: released apps still ask for them, and the site
must have the new one before an app that asks for it is released.
The service is always rebuilt, from assets/starter/hymns/*.txt and the Bible. It downloads nothing.

A hymn file is "Field: value" lines, a blank line, then the lyrics as in the app's editor. "Arrangement Short: V1 V2"
adds a named arrangement. First published, Source and Link become the song's notes, for the operator only.
"""
import gzip
import hashlib
import json
import pathlib
import re
import sys
import xml.etree.ElementTree as ET
import zipfile
from xml.sax.saxutils import escape

ROOT = pathlib.Path(__file__).resolve().parent.parent
STARTER = ROOT / 'assets' / 'starter'
PUBLIC = ROOT / 'site' / 'public'
DOWNLOAD, PAGE = ROOT / 'src' / 'download.rs', PUBLIC / 'index.html'
BIBLE_FILE = re.compile(r'bibles/kjv-[0-9a-f]{8}\.xml\.gz')
BIBLE_NAME = 'King James Version'
FIELDS = {'Title': 'title', 'Author': 'author', 'Copyright': 'copyright', 'Key': 'key', 'Order': 'arrangement'}
NOTES = ('First published', 'Source', 'Link')
SERVICE_SONGS = ['Holy, Holy, Holy', 'Amazing Grace']
JOHN = 43
# The pilcrow starts a paragraph; brackets stand round "but" in 1 John 2:23, in italics like any added word.
MARKS = str.maketrans('', '', '¶[]')


def read_usfx(zip_path):
    """[(book name, [(chapter, [(verse, text)])])]: only what stands between <v> and <ve/>, so no heading, psalm title
    or epistle ending, and no footnote."""
    with zipfile.ZipFile(zip_path) as z:
        root = ET.fromstring(z.read(next(n for n in z.namelist() if n.endswith('_usfx.xml'))))
    books, open_verse = [], None

    def walk(e):
        nonlocal open_verse
        if e.tag == 'c':
            books[-1][1].append((int(e.get('id')), []))
        elif e.tag == 'v':
            open_verse = []
            books[-1][1][-1][1].append((int(e.get('id')), open_verse))
        elif e.tag == 've':
            open_verse = None
        if e.tag not in ('f', 's', 'd'):
            if open_verse is not None:
                open_verse.append(e.text or '')
            for child in e:
                walk(child)
                if open_verse is not None:
                    open_verse.append(child.tail or '')

    for book in root.iter('book'):
        books.append((book.find('h').text.strip(), []))
        walk(book)
    text = lambda parts: ' '.join(''.join(parts).translate(MARKS).split())
    return [(name, [(c, [(v, text(t)) for v, t in verses]) for c, verses in chapters]) for name, chapters in books]


def write_bible(books):
    verses = [t for _, chapters in books for _, vs in chapters for _, t in vs]
    assert len(books) == 66 and len(verses) == 31102 and all(verses), (len(books), len(verses))
    out = [f'<?xml version="1.0" encoding="UTF-8"?>\n<XMLBIBLE biblename="{BIBLE_NAME}">']
    for number, (name, chapters) in enumerate(books, 1):
        out.append(f'<BIBLEBOOK bnumber="{number}" bname="{name}">')
        for chapter, verses in chapters:
            out.append(f'<CHAPTER cnumber="{chapter}">')
            out += (f'<VERS vnumber="{v}">{escape(text)}</VERS>' for v, text in verses)
            out.append('</CHAPTER>')
        out.append('</BIBLEBOOK>')
    out.append('</XMLBIBLE>\n')
    data = gzip.compress('\n'.join(out).encode(), 9, mtime=0)
    digest = hashlib.sha256(data).hexdigest()
    name = f'bibles/kjv-{digest[:8]}.xml.gz'
    (PUBLIC / name).write_bytes(data)
    code = BIBLE_FILE.sub(name, DOWNLOAD.read_text(encoding='utf-8'))
    code = re.sub(r'const SIZE: usize = \d+;', f'const SIZE: usize = {len(data)};', code)
    code = re.sub(r'const SHA256: &str = "[0-9a-f]{64}";', f'const SHA256: &str = "{digest}";', code)
    DOWNLOAD.write_text(code, encoding='utf-8')
    PAGE.write_text(BIBLE_FILE.sub(name, PAGE.read_text(encoding='utf-8')), encoding='utf-8')


def current_bible():
    name = BIBLE_FILE.search(DOWNLOAD.read_text(encoding='utf-8')).group()
    return gzip.decompress((PUBLIC / name).read_bytes())


def read_hymn(path, song_id):
    head, lyrics = path.read_text(encoding='utf-8').split('\n\n', 1)
    fields = dict(line.split(': ', 1) for line in head.splitlines())
    song = {'id': song_id, 'title': '', 'author': '', 'lyrics': lyrics.strip(), 'arrangement': '', 'copyright': '',
            'ccli': '', 'theme_id': None, 'key': '', 'tempo': 0, 'tags': 'Sample', 'songbook': '',
            'songbook_number': '', 'alt_title': '', 'max_lines': None, 'arrangements': [], 'translation': '',
            'notes': '\n'.join(f'{n}: {fields.pop(n)}' for n in NOTES)}
    for name, value in fields.items():
        if name.startswith('Arrangement '):
            song['arrangements'].append([name.removeprefix('Arrangement '), value])
        else:
            song[FIELDS[name]] = value
    return song


def write_service():
    songs = [read_hymn(p, i) for i, p in enumerate(sorted((STARTER / 'hymns').glob('*.txt')), 1)]
    ids = {s['title']: s['id'] for s in songs}
    root = ET.fromstring(current_bible())
    verses = root.findall(f'BIBLEBOOK[@bnumber="{JOHN}"]/CHAPTER[@cnumber="3"]/VERS')
    items = [
        {'kind': 'countdown', 'label': 'Our service starts soon', 'minutes': 5, 'until': None, 'theme_id': None},
        {'kind': 'header', 'title': 'Worship'},
    ]
    items += [{'kind': 'song', 'song_id': ids[title], 'title': title} for title in SERVICE_SONGS]
    items += [
        {'kind': 'header', 'title': 'Word'},
        {'kind': 'passage', 'bible_id': 1, 'book': JOHN, 'chapter': 3, 'verse_start': 16, 'verse_end': 17,
         'label': 'John 3:16–17'},
        {'kind': 'custom', 'title': 'Thank you for coming', 'text': 'Thank you for coming', 'theme_id': None},
    ]
    passage = next(i for i, item in enumerate(items) if item['kind'] == 'passage')
    content = {'name': 'Sample service', 'date': None, 'items': items, 'songs': songs, 'themes': [], 'media': [],
               'passages': [{'item': passage, 'translation': BIBLE_NAME,
                             'verses': [[int(v.get('vnumber')), v.text] for v in verses
                                        if v.get('vnumber') in ('16', '17')]}]}
    manifest = {'format': 1, 'app_version': 'starter', 'exported': '2026-12-16T00:00:00'}
    # Fixed dates, so the same texts make the same file.
    with zipfile.ZipFile(STARTER / 'sample.wbservice', 'w') as z:
        for name, data in (('manifest.json', manifest), ('service.json', content)):
            entry = zipfile.ZipInfo(name)
            z.writestr(entry, json.dumps(data, ensure_ascii=False, indent=1), zipfile.ZIP_DEFLATED, 9)


if __name__ == '__main__':
    if len(sys.argv) > 1:
        write_bible(read_usfx(sys.argv[1]))
    write_service()

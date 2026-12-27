#!/usr/bin/env python3
"""Builds the Bibles the app downloads, in site/public/bibles/, and the sample service, assets/starter/sample.wbservice.

  python3 -I scripts/starter.py [eng-kjv2006_usfx.zip engbsb_usfx.zip ...]

Each zip given, the USFX file of a Bible in BIBLES from https://ebible.org/find/details.php?id=<its id>, rebuilds that
Bible; the others stay as they are. A changed one becomes another file, named after its content, and src/download.rs,
the site's page and NOTICES.md then name that one. The files of earlier versions stay, unchanged: released apps still
ask for them, and the site must have the new one before an app that asks for it is released.
The service is always rebuilt, from assets/starter/hymns/*.txt and the King James Version. It downloads nothing.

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
DOWNLOAD, PAGE, NOTICES = ROOT / 'src' / 'download.rs', PUBLIC / 'index.html', ROOT / 'NOTICES.md'
FIELDS = {'Title': 'title', 'Author': 'author', 'Copyright': 'copyright', 'Key': 'key', 'Order': 'arrangement'}
NOTES = ('First published', 'Source', 'Link')
SERVICE_SONGS = ['Holy, Holy, Holy', 'Amazing Grace']
JOHN = 43
# USFM's ids of the 66 books, in the order the app numbers them.
BOOKS = ('GEN EXO LEV NUM DEU JOS JDG RUT 1SA 2SA 1KI 2KI 1CH 2CH EZR NEH EST JOB PSA PRO ECC SNG ISA JER LAM EZK DAN HOS '
         'JOL AMO OBA JON MIC NAM HAB ZEP HAG ZEC MAL MAT MRK LUK JHN ACT ROM 1CO 2CO GAL EPH PHP COL 1TH 2TH 1TI 2TI TIT '
         'PHM HEB JAS 1PE 2PE 1JN 2JN 3JN JUD REV').split()
# By the start of its file's name. `verses` counts the texts, `joined` those that hold more than one verse; `notice` goes
# into the file, and is the one src/download.rs shows before the download (a test compares them).
BIBLES = {
    # The released file: no notice in it. The pilcrow starts a paragraph; brackets stand round "but" in 1 John 2:23, in
    # italics like any added word.
    'kjv': {'id': 'eng-kjv2006', 'name': 'King James Version', 'verses': 31102, 'joined': 0, 'drop': '¶[]'},
    'bsb': {'id': 'engbsb', 'name': 'Berean Standard Bible', 'language': 'ENG', 'verses': 31086, 'joined': 0,
            'notice': 'Public domain. The Berean Standard Bible, by BSB Publishing, LLC, from '
                      'https://ebible.org/find/details.php?id=engbsb.'},
    'web': {'id': 'engwebp', 'name': 'World English Bible', 'language': 'ENG', 'verses': 31098, 'joined': 0,
            'notice': 'Public domain. “World English Bible” is a trademark of eBible.org. The text is unchanged, from '
                      'https://ebible.org/find/details.php?id=engwebp.'},
    # Biblica asks for the lines up to "Used with permission." and the sentence on the original as they stand here.
    'ceb': {'id': 'cebocb', 'name': 'Biblica® Open Ang Pulong sa Dios', 'language': 'CEB', 'verses': 30552, 'joined': 457,
            'notice': 'Biblica® Open Ang Pulong sa Dios™. Katungod sa pagmantala © 2009, 2010, 2014, 2024 Biblica, Inc. '
                      'Biblica® Open Cebuano Contemporary Bible™. Copyright © 2009, 2010, 2014, 2024 by Biblica, Inc. '
                      '“Biblica” narehistro kini nga tatak sa United States Patent ug Trademark Office sa Biblica, Inc. '
                      'Gigamit pinaagi sa pagtugot. “Biblica” is a trademark registered in the United States Patent and '
                      'Trademark Office by Biblica, Inc. Used with permission. '
                      'Licence: CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/. '
                      'The original Work by its copyright holders is available for free at www.biblica.com and open.bible. '
                      'This copy comes from https://ebible.org/find/details.php?id=cebocb and was changed by Worship Badi, '
                      'not by Biblica: another file format, without the headings, psalm titles, footnotes and '
                      'cross-references; an opening bracket at the end of a verse now starts the next one. '
                      'It has the same licence.'},
    # "-" stands where a list of names was joined into the verse after it.
    'tgl': {'id': 'tglulb', 'name': 'Tagalog Unlocked Literal Bible', 'language': 'TGL', 'verses': 31095, 'joined': 6,
            'drop': '\x81', 'into_next': '-', 'book_names': {'EZRA': 'Ezra', 'JUAN': 'Juan', 'Mga taga-Efeso': 'Mga Taga-Efeso'},
            'notice': 'Tagalog Unlocked Literal Bible. Copyright © 2018 Door43 World Missions Community, https://door43.org/. '
                      'Licence: CC BY-SA 4.0, https://creativecommons.org/licenses/by-sa/4.0/. '
                      'The original is at https://ebible.org/find/details.php?id=tglulb. Changed by Worship Badi, not by '
                      'Door43: another file format, without the two psalm titles that stood apart; 8 verses that were only '
                      'a dash are joined with the verse after them, which has their text; invisible characters taken out; '
                      'the book names EZRA, JUAN and Mga taga-Efeso written Ezra, Juan and Mga Taga-Efeso. It has the same licence.'},
}
# Paragraphs that are no Bible text: speakers in the Song of Songs, references, the letters of Psalm 119, titles.
HEADINGS = {'sp', 'r', 'qa', 'ms', 'mr', 'mt'}
# Paragraphs of the verse before them, though they come after its end mark: quotations, refrains, the first and last lines
# of lists, greetings of letters.
LAST_LINES = {'qm', 'qc', 'lh', 'lf', 'po'}
NOTE = '\ufffc'


def style(e):
    return (e.get('sfm') or e.get('style') or '').rstrip('0123456789')


def read_usfx(zip_path):
    """The id of the Bible in it, and [(book name, [(chapter, [(first verse, last verse, text)])])] of the 66 books: what
    stands between <v> and <ve/> and the last lines after it, so no heading, psalm title or epistle ending, and no
    footnote."""
    with zipfile.ZipFile(zip_path) as z:
        file = next(n for n in z.namelist() if n.endswith('_usfx.xml'))
        root = ET.fromstring(z.read(file))
    bible = next(b for b in BIBLES.values() if b['id'] == file.removesuffix('_usfx.xml'))
    chapters, open_verse = [], None

    def add(text):
        if open_verse is not None:
            open_verse.append(text or '')

    def walk(e, book):
        nonlocal open_verse
        if e.tag == 'c':
            chapters.append((int(e.get('id')), []))
        elif e.tag == 'v':
            first, _, last = e.get('id').partition('-')
            open_verse = []
            chapters[-1][1].append((int(first), int(last or first), open_verse))
        elif e.tag == 've':
            open_verse = None
        block = e.tag in ('p', 'q', 'd', 'b')
        goes_on = None
        if e.tag in ('p', 'q') and open_verse is None and style(e) in LAST_LINES and chapters[-1][1]:
            goes_on = open_verse = chapters[-1][1][-1][2]
        if block:
            add(' ')
        if e.tag in ('f', 'x'):
            add(NOTE)
        # Outside the Psalms <d> is the end of Habakkuk, part of its last verse.
        elif e.tag != 's' and not (e.tag == 'd' and book == 'PSA') and not (block and style(e) in HEADINGS):
            add(e.text)
            for child in e:
                walk(child, book)
                add(child.tail)
        # A verse that starts in this paragraph may run on in the next.
        if goes_on is not None and open_verse is goes_on:
            open_verse = None

    def text(parts):
        # The file breaks the line round a footnote, also before the comma that follows it.
        said = re.sub(rf'\s*{NOTE}\s*(?=[,.;:?!)\]’”])', '', ''.join(parts)).replace(NOTE, '')
        # A thin space keeps two quotation marks apart in print; here it would let a line end between them.
        said = re.sub('(?<=[“‘’”])[\u00a0\u202f](?=[“‘’”])', '', said)
        return ' '.join(said.translate(str.maketrans('', '', bible.get('drop', ''))).split())

    found = {}
    for book in root.iter('book'):
        if book.get('id') in BOOKS:
            chapters, open_verse = [], None
            walk(book, book.get('id'))
            name = ' '.join(book.find('h').text.split())
            found[book.get('id')] = (bible.get('book_names', {}).get(name, name),
                                     [(c, tidy([(a, b, text(t)) for a, b, t in verses], bible)) for c, verses in chapters])
    return bible, [found[book] for book in BOOKS]


def tidy(verses, bible):
    """A verse that says only that its text is in the next one becomes one with it, one that only a footnote stands for is
    left out, and an opening bracket at a verse's end goes to the verse in the brackets."""
    out, first, bracket = [], None, ''
    for a, b, text in verses:
        if text == bible.get('into_next'):
            first = first or a
            continue
        if not text:
            continue
        text, bracket = bracket + text, ''
        if text.endswith('['):
            text, bracket = text[:-1].rstrip(), '['
        out.append((first or a, b, text))
        first = None
    assert first is None and not bracket, verses[-1]
    return out


def write_bible(bible, books):
    short = next(short for short, b in BIBLES.items() if b is bible)
    verses = [v for _, chapters in books for _, vs in chapters for v in vs]
    joined = sum(last > first for first, last, _ in verses)
    assert (len(books), len(verses), joined) == (66, bible['verses'], bible['joined']), (len(books), len(verses), joined)
    assert all(re.search(r'\w', text) for _, _, text in verses)
    for _, chapters in books:
        assert [c for c, _ in chapters] == list(range(1, len(chapters) + 1))
        assert all(end < start for _, vs in chapters for (_, end, _), (start, _, _) in zip(vs, vs[1:]))
    out = [f'<?xml version="1.0" encoding="UTF-8"?>\n<XMLBIBLE biblename="{bible["name"]}">']
    if 'notice' in bible:
        source = f'https://ebible.org/find/details.php?id={bible["id"]}'
        out.append(f'<INFORMATION>\n<title>{bible["name"]}</title>\n<language>{bible["language"]}</language>\n'
                   f'<source>{source}</source>\n<rights>{escape(bible["notice"])}</rights>\n</INFORMATION>')
    for number, (name, chapters) in enumerate(books, 1):
        out.append(f'<BIBLEBOOK bnumber="{number}" bname="{name}">')
        for chapter, verses in chapters:
            out.append(f'<CHAPTER cnumber="{chapter}">')
            # `e` is Zefania's last verse of a joined text.
            for first, last, text in verses:
                end = f' e="{last}"' if last > first else ''
                out.append(f'<VERS vnumber="{first}"{end}>{escape(text)}</VERS>')
            out.append('</CHAPTER>')
        out.append('</BIBLEBOOK>')
    out.append('</XMLBIBLE>\n')
    data = gzip.compress('\n'.join(out).encode(), 9, mtime=0)
    digest = hashlib.sha256(data).hexdigest()
    name = f'{short}-{digest[:8]}.xml.gz'
    (PUBLIC / 'bibles' / name).write_bytes(data)
    print(f'{bible["name"]}: {bible["verses"]} verses, {joined} joined, {len(data)} bytes, {name}')
    file = rf'{short}-[0-9a-f]{{8}}\.xml\.gz'
    row = re.compile(rf'file: "{file}",(\s*)size: \d+,(\s*)sha256: "[0-9a-f]{{64}}"')
    code, found = row.subn(rf'file: "{name}",\1size: {len(data)},\2sha256: "{digest}"', DOWNLOAD.read_text(encoding='utf-8'))
    assert found == 1, f'src/download.rs has no row for {file}'
    DOWNLOAD.write_text(code, encoding='utf-8')
    for page in (PAGE, NOTICES):
        page.write_text(re.sub(f'bibles/{file}', f'bibles/{name}', page.read_text(encoding='utf-8')), encoding='utf-8')


def king_james():
    name = re.search(r'kjv-[0-9a-f]{8}\.xml\.gz', DOWNLOAD.read_text(encoding='utf-8')).group()
    return gzip.decompress((PUBLIC / 'bibles' / name).read_bytes())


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
    root = ET.fromstring(king_james())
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
               'passages': [{'item': passage, 'translation': BIBLES['kjv']['name'],
                             'verses': [[int(v.get('vnumber')), v.text] for v in verses
                                        if v.get('vnumber') in ('16', '17')]}]}
    manifest = {'format': 1, 'app_version': 'starter', 'exported': '2026-12-16T00:00:00'}
    # Fixed dates, so the same texts make the same file.
    with zipfile.ZipFile(STARTER / 'sample.wbservice', 'w') as z:
        for name, data in (('manifest.json', manifest), ('service.json', content)):
            entry = zipfile.ZipInfo(name)
            z.writestr(entry, json.dumps(data, ensure_ascii=False, indent=1), zipfile.ZIP_DEFLATED, 9)


if __name__ == '__main__':
    for zip_path in sys.argv[1:]:
        write_bible(*read_usfx(zip_path))
    write_service()

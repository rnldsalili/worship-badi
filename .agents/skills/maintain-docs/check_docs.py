#!/usr/bin/env python3
"""Check Worship Badi agent docs for broken links/anchors, routing gaps and size drift.

Usage (from any directory inside the checkout):
    python3 -I .agents/skills/maintain-docs/check_docs.py [--strict]

Errors (exit 1): broken relative links or #anchors in AGENTS.md, docs/*.md
runbooks, docs/agents, docs/features and project skills; a topic or feature doc that docs/agents/README.md does not link to.
Warnings (exit 0, or 1 with --strict): files over their size budget and long
prose paragraphs/bullets in topic files.
"""

from __future__ import annotations

import re
import sys
from pathlib import Path
from urllib.parse import unquote

# .agents/skills/maintain-docs/check_docs.py -> checkout root (also via harness symlinks)
ROOT = Path(__file__).resolve().parents[3]
AGENTS_DIR = ROOT / 'docs/agents'
FEATURES_DIR = ROOT / 'docs/features'
INDEX = AGENTS_DIR / 'README.md'
ROUTING_FILES = {'README.md', 'documentation.md'}

KB = 1024
BUDGETS = {
    'AGENTS.md': 15 * KB,  # loaded on every session
    'routing': 12 * KB,  # docs/agents index, maintenance rules
    'topic': 20 * KB,
    'feature': 20 * KB,
}
TOPIC_MAX_LINES = 200
PROSE_MAX_CHARS = 800  # visible text of one paragraph or bullet in a topic file

# [text](target), [text](<target>), [text](target "title")
LINK_RE = re.compile(r'\]\(\s*(?:<([^>]+)>|([^)\s]+))(?:\s+"[^"]*")?\s*\)')
# [label]: target   (reference-style definitions)
REF_DEF_RE = re.compile(r'^\s{0,3}\[[^\]]+\]:\s*<?([^\s>]+)>?', re.M)
FENCE_RE = re.compile(r'^\s*(```|~~~)')


def slugify(heading: str) -> str:
    text = re.sub(r'\s+#+\s*$', '', heading)  # closing hashes: "## Foo ##"
    text = re.sub(r'!?\[([^\]]*)\]\([^)]*\)', r'\1', text)  # links keep their text
    text = text.strip().lower()
    text = re.sub(r'[^\w\- ]', '', text)
    return text.replace(' ', '-')


def anchors_for(path: Path, cache: dict[Path, set[str]]) -> set[str]:
    if path not in cache:
        seen: dict[str, int] = {}
        out: set[str] = set()
        in_fence = False
        for line in path.read_text(encoding='utf-8').splitlines():
            if FENCE_RE.match(line):
                in_fence = not in_fence
                continue
            if in_fence or not line.startswith('#'):
                continue
            base = slugify(line.lstrip('#'))
            count = seen.get(base, 0)
            out.add(base if count == 0 else f'{base}-{count}')
            seen[base] = count + 1
        cache[path] = out
    return cache[path]


def strip_code(text: str) -> str:
    lines, in_fence = [], False
    for line in text.splitlines():
        if FENCE_RE.match(line):
            in_fence = not in_fence
            lines.append('')
            continue
        lines.append('' if in_fence else re.sub(r'`[^`]*`', '``', line))
    return '\n'.join(lines)


def check_links(path: Path, errors: list[str], cache: dict[Path, set[str]]) -> None:
    text = strip_code(path.read_text(encoding='utf-8'))
    targets = [m.group(1) or m.group(2) for m in LINK_RE.finditer(text)]
    targets += [m.group(1) for m in REF_DEF_RE.finditer(text)]
    for target in targets:
        if re.match(r'^[a-z][a-z0-9+.-]*:', target, re.I):
            continue  # http:, mailto:, t3-thread:, etc.
        file_part, _, anchor = target.partition('#')
        file_part = unquote(file_part)
        dest = (path.parent / file_part).resolve() if file_part else path
        rel = path.relative_to(ROOT)
        if not dest.exists():
            errors.append(f'{rel}: broken link -> {target}')
            continue
        if anchor and dest.suffix == '.md' and anchor not in anchors_for(dest, cache):
            errors.append(f'{rel}: missing anchor -> {target}')


def long_prose(path: Path) -> list[str]:
    """Paragraphs or bullets whose visible text exceeds PROSE_MAX_CHARS (tables/code excluded)."""
    hits, block, start = [], [], 0
    text = strip_code(path.read_text(encoding='utf-8')).splitlines()

    def flush() -> None:
        size = sum(len(re.sub(r'\]\([^)]*\)', ']', line)) for line in block)
        if block and size > PROSE_MAX_CHARS:
            hits.append(f'{path.relative_to(ROOT)}:{start} paragraph/bullet has {size} visible chars (limit {PROSE_MAX_CHARS})')

    for number, line in enumerate(text, 1):
        stripped = line.strip()
        new_item = re.match(r'^([-*]|\d+\.)\s', stripped)
        if not stripped or stripped.startswith(('|', '#')) or new_item:
            flush()
            block = [stripped] if new_item else []
            start = number
            continue
        if not block:
            start = number
        block.append(stripped)
    flush()
    return hits


def main() -> int:
    strict = '--strict' in sys.argv[1:]
    errors: list[str] = []
    warnings: list[str] = []
    cache: dict[Path, set[str]] = {}

    files = [ROOT / 'AGENTS.md']
    files += sorted(AGENTS_DIR.glob('*.md')) + sorted(FEATURES_DIR.glob('*.md'))
    files += sorted((ROOT / 'docs').glob('*.md'))  # runbooks
    files += sorted((ROOT / '.agents/skills').glob('*/SKILL.md'))
    files = list(dict.fromkeys(files))
    for path in files:
        check_links(path, errors, cache)

    index_text = INDEX.read_text(encoding='utf-8')
    for path in sorted(AGENTS_DIR.glob('*.md')):
        routed = f']({path.name}' in index_text or f'](./{path.name}' in index_text
        if path.name != 'README.md' and not routed:
            errors.append(f'docs/agents/README.md does not route to topic {path.name}')
    for path in sorted(FEATURES_DIR.glob('*.md')):
        if f'](../features/{path.name}' not in index_text:
            errors.append(f'docs/agents/README.md "Feature docs" table does not route to {path.name}')

    def over(path: Path, budget: int) -> None:
        size = path.stat().st_size
        if size > budget:
            warnings.append(f'{path.relative_to(ROOT)}: {size // KB} KB exceeds {budget // KB} KB budget')

    over(ROOT / 'AGENTS.md', BUDGETS['AGENTS.md'])
    for path in sorted(AGENTS_DIR.glob('*.md')):
        if path.name in ROUTING_FILES:
            over(path, BUDGETS['routing'])
            continue
        over(path, BUDGETS['topic'])
        lines = len(path.read_text(encoding='utf-8').splitlines())
        if lines > TOPIC_MAX_LINES:
            warnings.append(f'{path.relative_to(ROOT)}: {lines} lines exceeds {TOPIC_MAX_LINES}; split by retrieval need or move feature detail out')
        warnings.extend(long_prose(path))
    for path in sorted(FEATURES_DIR.glob('*.md')):
        over(path, BUDGETS['feature'])

    for line in errors:
        print(f'ERROR   {line}')
    for line in warnings:
        print(f'WARNING {line}')
    print(f'docs check: {len(errors)} error(s), {len(warnings)} warning(s)')
    return 1 if errors or (strict and warnings) else 0


if __name__ == '__main__':
    sys.exit(main())

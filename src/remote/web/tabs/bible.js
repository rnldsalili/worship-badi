/* Passages used here are kept on this phone only. */
(function () {
  'use strict';
  var R = window.Remote, t = R.t, el = R.el;
  var STORE = 'worship-badi-passages', TO_END = 4294967295, KEEP = 12, WAIT = 30;
  var nodes = {}, bible = null, books = [], booksOf = null;
  /* What the list shows: 'home' (pinned and recent), 'result', 'translations', 'books' or 'chapters' (of `picked`). */
  var mode = 'home', picked = null, result = null, asked = 0, timer = null;

  R.tab({ id: 'bible', label: t('Bible'), build: build });

  function button(cls, word, fn, shows) {
    var node = el('button', cls, word);
    node.type = 'button';
    if (shows) node.setAttribute('data-shows', '');
    R.tap(node, fn);
    return node;
  }

  function build(pane) {
    var head = nodes.head = el('div', 'bible-head');
    head.appendChild(nodes.translation = button('small translation', '', function () {
      go(mode === 'translations' ? 'home' : 'translations');
    }));
    head.appendChild(nodes.books = button('small', t('Books'), function () {
      go(mode === 'books' || mode === 'chapters' ? (nodes.field.value.trim() ? 'result' : 'home') : 'books');
    }));
    pane.appendChild(head);
    pane.appendChild(nodes.find = field(t('Reference or words'), find, function () {
      find(true);
    }));
    nodes.field = nodes.find.firstChild;
    pane.appendChild(nodes.list = el('div', 'bible-list scroll'));

    var bar = nodes.bar = el('div', 'loaded-bar');
    bar.appendChild(nodes.loaded = el('span', 'loaded-name'));
    nodes.more = el('button', 'small', t('Add next verse'));
    nodes.more.type = 'button';
    nodes.more.setAttribute('data-shows', '');
    R.press(nodes.more, function () { R.send({ cmd: 'more_verse' }); });
    bar.appendChild(nodes.more);
    var verses = el('button', 'small', t('All verses'));
    verses.type = 'button';
    R.press(verses, function () { $('tab-live').click(); });
    bar.appendChild(verses);
    R.show(bar, false);
    pane.appendChild(bar);
    R.on('bible', drawBible);
  }

  function $(id) {
    return document.getElementById(id);
  }

  function field(word, changed, enter) {
    var box = el('div', 'find');
    var input = el('input');
    input.type = 'search';
    input.placeholder = word;
    input.setAttribute('aria-label', word);
    ['autocapitalize', 'autocorrect', 'autocomplete'].forEach(function (name) { input.setAttribute(name, 'off'); });
    input.setAttribute('spellcheck', 'false');
    input.setAttribute('enterkeyhint', 'search');
    input.addEventListener('input', function () { changed(false); });
    input.addEventListener('keydown', function (e) {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      input.blur();
      enter();
    });
    box.appendChild(input);
    var clear = button('clear', '×', function () {
      input.value = '';
      changed(true);
      input.focus();
    });
    clear.setAttribute('aria-label', t('Clear'));
    box.appendChild(clear);
    return box;
  }

  function drawBible(next) {
    var changed = !bible || bible.id !== next.id;
    bible = next;
    var name = '';
    bible.bibles.forEach(function (b) { if (b[0] === bible.id) name = b[1]; });
    R.setText(nodes.translation, name + (bible.bibles.length > 1 ? ' ▾' : ''));
    nodes.translation.disabled = bible.bibles.length < 2;
    R.show(nodes.head, bible.id !== null);
    R.show(nodes.find, bible.id !== null);
    R.show(nodes.bar, !!bible.passage);
    R.setText(nodes.loaded, bible.passage ? t('On the computer: %{name}', { name: bible.passage }) : '');
    nodes.more.disabled = !bible.more;
    if (!changed) return;
    books = [];
    booksOf = null;
    if (mode === 'translations' || mode === 'chapters') mode = 'home';
    if (bible.id !== null) {
      var id = bible.id;
      R.send({ cmd: 'books', bible: id }, function (answer) {
        if (!answer.ok || !bible || bible.id !== id) return;
        books = answer.data;
        booksOf = id;
        draw();
      });
      if (nodes.field.value.trim()) find(true);
    }
    draw();
  }

  function book(number) {
    return books.filter(function (b) { return b[0] === number; })[0];
  }

  /* An answer to an older question is dropped. */
  function find(now) {
    if (timer) clearTimeout(timer);
    var text = nodes.field.value.trim();
    asked++;
    if (!text) {
      result = null;
      return go('home');
    }
    var n = asked;
    timer = setTimeout(function () {
      R.send({ cmd: 'find_verses', bible: bible.id, text: text }, function (answer) {
        if (n !== asked || !answer.ok) return;
        result = answer.data;
        result.text = text;
        go('result');
      });
    }, now ? 0 : WAIT);
  }

  function look(text) {
    nodes.field.value = text;
    find(true);
  }

  function typed(p) {
    var b = book(p.book);
    var text = (b ? b[1] : p.label.replace(/\s+\d.*$/, '')) + ' ' + p.chapter;
    if (p.start) {
      text += ':' + p.start;
      if (p.end === TO_END) text += '-';
      else if (p.end && p.end !== p.start) text += '-' + p.end;
      var at = p.chapter;
      (p.more || []).forEach(function (part) {
        text += (part[0] === at ? ',' : '; ' + part[0] + ':') + part[1];
        if (part[2] === TO_END) text += '-';
        else if (part[2] !== part[1]) text += '-' + part[2];
        at = part[0];
      });
    }
    return text;
  }

  function go(next) {
    mode = next;
    draw();
  }

  function draw() {
    var list = nodes.list;
    while (list.lastChild) list.removeChild(list.lastChild);
    list.scrollTop = 0;
    nodes.books.classList.toggle('on', mode === 'books' || mode === 'chapters');
    nodes.translation.classList.toggle('on', mode === 'translations');
    if (!bible) return;
    if (bible.id === null) return list.appendChild(el('p', 'empty', t('Import a Bible on the computer first')));
    if (mode === 'translations') return drawTranslations(list);
    if (mode === 'books') return drawBooks(list);
    if (mode === 'chapters') return drawChapters(list, picked);
    if (mode === 'result' && result) return drawResult(list);
    drawHome(list);
  }

  function drawTranslations(list) {
    list.appendChild(el('h3', 'list-title', t('Translation')));
    bible.bibles.forEach(function (b) {
      var row = button('row' + (b[0] === bible.id ? ' current' : ''), b[1], function () {
        if (b[0] === bible.id) return go('home');
        R.send({ cmd: 'translation', bible: b[0] }, function (answer) { if (answer.ok) go('home'); });
      });
      list.appendChild(row);
    });
  }

  function drawBooks(list) {
    if (booksOf !== bible.id) return;
    var parts = [[t('Old Testament'), 1, 39], [t('New Testament'), 40, 66], [t('Other books'), 67, Infinity]];
    parts.forEach(function (part) {
      var these = books.filter(function (b) { return b[0] >= part[1] && b[0] <= part[2]; });
      if (!these.length) return;
      list.appendChild(el('h3', 'list-title', part[0]));
      var grid = el('div', 'grid books');
      these.forEach(function (b) {
        grid.appendChild(button('cell', b[1], function () {
          picked = b[0];
          go('chapters');
        }));
      });
      list.appendChild(grid);
    });
  }

  function drawChapters(list, number) {
    var b = book(number);
    if (!b) return;
    list.appendChild(el('h3', 'list-title', b[1]));
    list.appendChild(numbers(b[2], null, function (n) { look(b[1] + ' ' + n); }));
  }

  function numbers(count, current, fn) {
    var grid = el('div', 'grid numbers');
    for (var n = 1; n <= count; n++) {
      (function (n) {
        grid.appendChild(button('cell' + (n === current ? ' current' : ''), String(n), function () { fn(n); }));
      })(n);
    }
    return grid;
  }

  function drawResult(list) {
    var r = result.reference;
    if (!r) return drawHits(list);
    if (!r.count) return list.appendChild(el('p', 'empty', t("That chapter isn't in this Bible")));
    if (/^\s*\d?\s*[^\d\s][^\d]*$/.test(result.text)) return drawChapters(list, r.book);
    var b = book(r.book);
    if (r.missing) {
      var place = (b ? b[1] : r.label.replace(/\s+\d+:.*$/, '')) + ' ' + r.missing[0];
      list.appendChild(el('p', 'empty', t('%{place} has no verse %{verse}', { place: place, verse: r.missing[1] })));
    } else {
      list.appendChild(card(r));
    }
    list.appendChild(el('h3', 'list-title', t('Verse')));
    list.appendChild(numbers(r.count, r.start, function (n) { look((b ? b[1] : '') + ' ' + r.chapter + ':' + n); }));
  }

  function card(r) {
    var box = el('div', 'card');
    var head = el('div', 'card-head');
    head.appendChild(el('h2', 'card-title', r.label));
    head.appendChild(pin(r));
    box.appendChild(head);
    var words = el('div', 'card-verses');
    r.verses.forEach(function (v) {
      var line = el('p', 'verse');
      line.appendChild(el('sup', '', String(v[0])));
      line.appendChild(document.createTextNode(' ' + v[1]));
      words.appendChild(line);
    });
    box.appendChild(words);
    var actions = el('div', 'actions');
    actions.appendChild(button('act', t('Open'), function () { use(r, 'load'); }));
    actions.appendChild(button('act show', t('Show'), function () { use(r, 'show'); }, true));
    actions.appendChild(button('act', t('Add'), function () { use(r, 'add'); }));
    box.appendChild(actions);
    return box;
  }

  /* Tapped, it is typed as it should have been: nothing loads or shows by itself. */
  function drawSuggestion(list, r) {
    list.appendChild(el('h3', 'list-title', t('Did you mean')));
    var row = button('hit', '', function () { look(typed(r)); });
    row.appendChild(el('span', 'hit-label', r.label));
    list.appendChild(row);
  }

  function drawHits(list) {
    if (result.suggestion) return drawSuggestion(list, result.suggestion);
    if (!result.verses.length) {
      return list.appendChild(el('p', 'empty', t('No reference or verse matches "%{input}"', { input: result.text })));
    }
    if (result.close) list.appendChild(el('h3', 'list-title', t('Closest matches for "%{words}"', { words: result.close })));
    result.verses.forEach(function (v) {
      var row = button('hit', '', function () { look(v.label); });
      row.appendChild(el('span', 'hit-label', v.label));
      row.appendChild(el('span', 'hit-text', v.text));
      list.appendChild(row);
    });
  }

  function use(r, to) {
    var body = { cmd: 'passage', bible: bible.id, book: r.book, chapter: r.chapter, start: r.start, end: r.end,
      more: r.more, to: to };
    R.send(body, function (answer) {
      if (!answer.ok) return;
      remember(r);
      if (to === 'add') R.toast(t('Added to the end of "%{service}"', { service: answer.data.service }));
      else if (to === 'load') R.toast(t('Opened. Next shows it.'));
    });
  }

  function stored() {
    try {
      var list = JSON.parse(localStorage.getItem(STORE) || '[]');
      return Array.isArray(list) ? list : [];
    } catch (e) { return []; }
  }
  function store(list) {
    try { localStorage.setItem(STORE, JSON.stringify(list)); } catch (e) { /* not kept */ }
  }
  function same(a, b) {
    // One stored by an older page has no `more`.
    return a.book === b.book && a.chapter === b.chapter && a.start === b.start && a.end === b.end
      && String(a.more || '') === String(b.more || '');
  }

  /* Puts `r` first (pinned or not as `pinned` says, else as it was); keeps every pinned one and KEEP others. */
  function remember(r, pinned) {
    var list = stored(), old = list.filter(function (p) { return same(p, r); })[0];
    var entry = { book: r.book, chapter: r.chapter, start: r.start, end: r.end, more: r.more, label: r.label };
    entry.pin = pinned === undefined ? !!(old && old.pin) : pinned;
    var others = 0;
    list = [entry].concat(list.filter(function (p) { return !same(p, r); }));
    store(list.filter(function (p) { return p.pin || others++ < KEEP; }));
  }

  function pinned(r) {
    return stored().some(function (p) { return p.pin && same(p, r); });
  }

  function pin(r) {
    var on = pinned(r);
    var node = button('pin' + (on ? ' on' : ''), on ? '★' : '☆', function () {
      remember(r, !pinned(r));
      draw();
    });
    node.setAttribute('aria-label', on ? t('Unpin') : t('Pin'));
    node.setAttribute('aria-pressed', on ? 'true' : 'false');
    return node;
  }

  function drawHome(list) {
    var all = stored();
    var groups = [[t('Pinned'), all.filter(function (p) { return p.pin; })], [t('Recent'), all.filter(function (p) { return !p.pin; })]];
    groups.forEach(function (group) {
      if (!group[1].length) return;
      list.appendChild(el('h3', 'list-title', group[0]));
      group[1].forEach(function (p) {
        var row = el('div', 'recent');
        row.appendChild(pin(p));
        var name = button('recent-name', p.label, function () { look(typed(p)); });
        row.appendChild(name);
        list.appendChild(row);
      });
    });
    if (!all.length) list.appendChild(el('p', 'empty', t('Type a reference such as John 3:16, or words to find.')));
  }
})();

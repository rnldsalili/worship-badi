/* The Songs tab: the library's songs as the operator's song search finds them (an empty field lists the first
   ones), each with its author and the line it was found by, else its first; *Closest matches* when none matches. Tap a song for Load (cued), Show (its first slide on screen at once)
   and Add (to the end of the service); after Load or Show the Live tab opens, to jump to the chorus. Songs are never
   edited here. Asks `find_songs` as the field changes (docs/features/remote-tabs.md); the field's look is bible.css's. */
(function () {
  'use strict';
  var R = window.Remote, t = R.t, el = R.el;
  var WAIT = 30;
  var nodes = {}, songs = null, text = '', open = null, asked = 0, timer = null;

  R.tab({ id: 'songs', label: t('Songs'), build: build, show: function () { find(true); } });

  function button(cls, word, fn, shows) {
    var node = el('button', cls, word);
    node.type = 'button';
    if (shows) node.setAttribute('data-shows', '');
    R.tap(node, fn);
    return node;
  }

  function build(pane) {
    var box = el('div', 'find');
    var input = nodes.field = el('input');
    input.type = 'search';
    input.placeholder = t('Search songs');
    input.setAttribute('aria-label', t('Search songs'));
    ['autocapitalize', 'autocorrect', 'autocomplete'].forEach(function (name) { input.setAttribute(name, 'off'); });
    input.setAttribute('spellcheck', 'false');
    input.setAttribute('enterkeyhint', 'search');
    input.addEventListener('input', function () { find(false); });
    input.addEventListener('keydown', function (e) {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      input.blur();
      find(true);
    });
    box.appendChild(input);
    var clear = button('clear', '×', function () {
      input.value = '';
      find(true);
      input.focus();
    });
    clear.setAttribute('aria-label', t('Clear'));
    box.appendChild(clear);
    pane.appendChild(box);
    pane.appendChild(nodes.list = el('div', 'song-list scroll'));
    nodes.list.setAttribute('role', 'list');
  }

  /* Asks for the field's songs WAIT ms after the last change (at once with `now`); an answer to an older question is
     dropped. */
  function find(now) {
    if (timer) clearTimeout(timer);
    var n = ++asked, typed = nodes.field.value.trim();
    timer = setTimeout(function () {
      R.send({ cmd: 'find_songs', text: typed }, function (answer) {
        if (n !== asked || !answer.ok) return;
        if (typed !== text) nodes.list.scrollTop = 0;
        songs = answer.data;
        text = typed;
        draw();
      });
    }, now ? 0 : WAIT);
  }

  function draw() {
    var list = nodes.list;
    while (list.lastChild) list.removeChild(list.lastChild);
    if (!songs.length) {
      list.appendChild(el('p', 'empty', text ? t('No song matches "%{title}"', { title: text }) : t('No songs yet')));
    }
    if (songs.length && songs[0].close) list.appendChild(el('p', 'close-songs', t('Closest matches')));
    songs.forEach(function (song) {
      var on = song.id === open;
      var row = el('div', 'song' + (on ? ' open' : ''));
      row.setAttribute('role', 'listitem');
      var names = button('song-names', '', function () {
        open = on ? null : song.id;
        draw();
      });
      names.setAttribute('aria-expanded', on ? 'true' : 'false');
      names.appendChild(el('span', 'song-title', song.title));
      var detail = [song.author, song.line].filter(function (part) { return part; }).join(' · ');
      if (detail) names.appendChild(el('span', 'song-detail', detail));
      row.appendChild(names);
      if (on) {
        var actions = el('div', 'actions');
        actions.appendChild(button('act', t('Load'), function () { use(song, 'load'); }));
        actions.appendChild(button('act show', t('Show'), function () { use(song, 'show'); }, true));
        actions.appendChild(button('act', t('Add'), function () { use(song, 'add'); }));
        row.appendChild(actions);
      }
      list.appendChild(row);
    });
  }

  function use(song, to) {
    R.send({ cmd: 'song', id: song.id, to: to }, function (answer) {
      if (!answer.ok) return;
      open = null;
      draw();
      if (to === 'add') return R.toast(t('Added to the end of "%{service}"', { service: answer.data.service }));
      // Its slides, to jump to the chorus.
      document.getElementById('tab-live').click();
    });
  }
})();

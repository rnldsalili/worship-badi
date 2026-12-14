/* The Live tab: what the audience sees and what comes next, Black, Clear, Logo and Clear all, and the loaded item's
   slides: tap one to show it. Draws the `stage` event (words, badges), `slides` (the list) and `live` (which slide
   is on screen and which is cued). */
(function () {
  'use strict';
  var R = window.Remote, t = R.t, el = R.el;
  var nodes = {}, rows = [], slides = null, live = null, offset = 0, ticker = null, touched = 0;

  R.tab({ id: 'live', label: t('Live'), build: build, show: function () { scrollToLive(true); } });

  function button(cls, word, cmd, shows) {
    var node = el('button', cls, word);
    node.type = 'button';
    if (shows) node.setAttribute('data-shows', '');
    R.press(node, function () { R.send({ cmd: cmd }); });
    return node;
  }

  function build(pane) {
    var now = el('div', 'now');
    var head = el('div', 'now-head');
    head.appendChild(nodes.badge = el('span', 'badge'));
    head.appendChild(nodes.title = el('span', 'now-title'));
    now.appendChild(head);
    now.appendChild(nodes.text = el('div', 'now-text'));
    var next = el('div', 'up-next');
    next.appendChild(el('b', '', t('Up next')));
    next.appendChild(nodes.nextSection = el('span', 'next-section'));
    now.appendChild(next);
    now.appendChild(nodes.nextText = el('div', 'next-text'));
    pane.appendChild(now);

    var controls = el('div', 'controls');
    controls.appendChild(nodes.black = button('control', t('Black'), 'black', false));
    controls.appendChild(nodes.clear = button('control', t('Clear'), 'clear', true));
    controls.appendChild(nodes.logo = button('control', t('Logo'), 'logo', true));
    controls.appendChild(button('control', t('Clear all'), 'clear_all', true));
    pane.appendChild(controls);

    var listHead = nodes.listHead = el('div', 'list-head');
    R.show(listHead, false);
    var names = el('div', 'item-names');
    names.appendChild(nodes.item = el('div', 'item-title'));
    names.appendChild(nodes.sub = el('div', 'item-sub'));
    listHead.appendChild(names);
    listHead.appendChild(button('small', t('First'), 'first', true));
    listHead.appendChild(button('small', t('Last'), 'last', true));
    pane.appendChild(listHead);

    nodes.list = el('div', 'slides scroll');
    nodes.list.setAttribute('role', 'list');
    // While the operator scrolls the list, it doesn't jump to the live slide under their finger.
    nodes.list.addEventListener('touchstart', function () { touched = Date.now(); }, { passive: true });
    nodes.list.addEventListener('wheel', function () { touched = Date.now(); }, { passive: true });
    nodes.empty = el('p', 'empty', t('Nothing is loaded yet. Load an item from the Service tab.'));
    nodes.list.appendChild(nodes.empty);
    pane.appendChild(nodes.list);

    R.on('stage', drawStage);
    R.on('slides', drawSlides);
    R.on('live', drawLive);
  }

  /* ---- what is on screen --------------------------------------------------------------------- */

  function words(slide) {
    return slide.lines.filter(function (line) { return !line[1]; }).map(function (line) { return line[0]; }).join('\n');
  }

  function drawStage(stage) {
    offset = stage.now - Date.now();
    var badge = stage.badge;
    R.show(nodes.badge, !!badge);
    if (badge) {
      nodes.badge.className = 'badge ' + badge;
      R.setText(nodes.badge, { black: t('BLACK'), logo: t('LOGO'), cleared: t('CLEARED') }[badge]);
    }
    R.setText(nodes.title, stage.title);
    nodes.black.classList.toggle('on', badge === 'black');
    nodes.clear.classList.toggle('on', badge === 'cleared');
    nodes.logo.classList.toggle('on', badge === 'logo');
    R.setText(nodes.nextSection, stage.next_section);
    if (ticker) clearInterval(ticker);
    ticker = null;
    var counting = stage.now_slide.count !== null || stage.next_slide.count !== null;
    var draw = function () {
      R.setText(nodes.text, text(stage.now_slide));
      R.setText(nodes.nextText, text(stage.next_slide));
    };
    draw();
    if (counting) ticker = setInterval(draw, 500);
  }

  /* A slide's words, or a running countdown's time left. */
  function text(slide) {
    if (slide.count === null) return words(slide);
    var secs = Math.max(0, Math.ceil((slide.count - (Date.now() + offset)) / 1000));
    return Math.floor(secs / 60) + ':' + (secs % 60 < 10 ? '0' : '') + (secs % 60);
  }

  /* ---- the slides ---------------------------------------------------------------------------- */

  function drawSlides(next) {
    slides = next;
    R.setText(nodes.item, next.title);
    R.setText(nodes.sub, next.subtitle);
    R.show(nodes.sub, !!next.subtitle);
    R.show(nodes.listHead, next.slides.length > 0);
    var list = nodes.list;
    while (list.lastChild) list.removeChild(list.lastChild);
    rows = next.slides.map(function (slide, ix) {
      var row = el('button', 'slide');
      row.type = 'button';
      row.setAttribute('data-shows', '');
      var label = el('span', 'label', slide[0]);
      R.show(label, !!slide[0]);
      row.appendChild(label);
      row.appendChild(el('span', 'words', slide[1] || t('Background only')));
      row.appendChild(el('span', 'tag'));
      R.tap(row, function () {
        if (slides) R.send({ cmd: 'slide', index: ix, token: slides.token });
      });
      // A list item holding a button, so a screen reader hears both the list and the button.
      var item = el('div');
      item.setAttribute('role', 'listitem');
      item.appendChild(row);
      list.appendChild(item);
      return row;
    });
    if (!rows.length) list.appendChild(nodes.empty);
    marked = [];
    drawLive(live, true);
  }

  var marked = [];
  function drawLive(next, force) {
    if (!next) return;
    var moved = !live || live.live !== next.live || live.token !== next.token;
    live = next;
    marked.forEach(function (row) {
      row.classList.remove('live', 'cue');
      row.removeAttribute('aria-current');
      row.lastChild.textContent = '';
    });
    marked = [];
    // The position is about the slides this phone has: until those come, nothing is marked.
    if (!slides || live.token !== slides.token) return;
    mark(live.cue, 'cue', t('NEXT'));
    mark(live.live, 'live', t('LIVE'));
    if (moved || force) scrollToLive(false);
  }

  function mark(ix, cls, word) {
    var row = ix === null ? null : rows[ix];
    if (!row) return;
    row.classList.add(cls);
    // The word is in the button's name too ("LIVE", "NEXT"); the slide on screen is also the list's current one.
    if (cls === 'live') row.setAttribute('aria-current', 'true');
    row.lastChild.textContent = word;
    marked.push(row);
  }

  /* Keeps the slide on screen in view, a third of the way down, unless the operator is scrolling the list. */
  function scrollToLive(now) {
    if (!live || !slides || live.token !== slides.token) return;
    var row = rows[live.live === null ? live.cue : live.live];
    if (!row || (!now && Date.now() - touched < 3000)) return;
    var list = nodes.list;
    var top = row.offsetTop - list.offsetTop;
    if (top < list.scrollTop || top + row.offsetHeight > list.scrollTop + list.clientHeight || now) {
      list.scrollTop = Math.max(0, top - list.clientHeight / 3);
    }
  }
})();

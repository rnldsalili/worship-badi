/* Plain ES5, so an old phone or mixer runs it. What it shows is only ever set as text. */
(function () {
  'use strict';

  var config = JSON.parse(document.getElementById('config').textContent);
  var loadedAt = Date.now();
  var stream = document.body.className === 'stream';
  var $ = function (id) { return document.getElementById(id); };

  function t(key) { return config.t[key] || key; }

  function show(el, on) {
    if (on) el.removeAttribute('hidden');
    else el.setAttribute('hidden', '');
  }

  function setText(el, text) {
    if (el.textContent !== text) el.textContent = text;
  }

  var words = null;
  var captions = null;    // the captions' text, null while there are none
  // `new` until something came, then `ok`, `lost`, `full` (too many readers) or `off` (the switch on the computer).
  var connection = 'new';
  var offset = 0;         // the computer's clock (ms) less this device's monotonic one

  function steadyNow() { return window.performance && performance.now ? performance.now() : Date.now(); }

  /* "4:05": minutes past 60 stay minutes, rounded up so 0:00 means the time is up, as the output counts. */
  function countText(end) {
    var secs = Math.max(0, Math.ceil((end - steadyNow() - offset) / 1000));
    return Math.floor(secs / 60) + ':' + (secs % 60 < 10 ? '0' : '') + secs % 60;
  }

  var ticker = null;
  function tick() {
    clearTimeout(ticker);
    if (!words || words.count === null) return;
    var left = words.count - steadyNow() - offset;
    if (left <= 0) return;
    ticker = setTimeout(function () { draw(); tick(); }, (left % 1000) + 8);
  }

  /* Each line an element of its own, made again only when they changed, so a screen reader reads a slide once. */
  var drawn = '';
  function fillLines() {
    var lines = words.count === null ? words.lines : [[countText(words.count), false]];
    var key = JSON.stringify(lines), el = $('lines');
    if (key === drawn) return false;
    drawn = key;
    el.textContent = '';
    for (var i = 0; i < lines.length; i++) {
      var line = document.createElement('div');
      if (lines[i][1]) line.className = 'second';
      line.textContent = lines[i][0] || ' ';
      el.appendChild(line);
    }
    return true;
  }

  function color(rgb, alpha) {
    return 'rgba(' + (rgb >> 16 & 255) + ',' + (rgb >> 8 & 255) + ',' + (rgb & 255) + ',' + alpha + ')';
  }

  function effects(style, size, height) {
    var all = [];
    if (style.outline) {
      var r = size * Math.max(0, style.outline.width) / 100;
      for (var i = 0; i < 8; i++) {
        all.push(r * Math.cos(i * Math.PI / 4) + 'px ' + r * Math.sin(i * Math.PI / 4) + 'px 0 ' + color(style.outline.color, 1));
      }
    }
    if (style.shadow) {
      var at = height * style.shadow.offset / 100 + 'px ';
      all.push(at + at + height * style.shadow.blur / 100 + 'px ' + color(style.shadow.color, style.shadow.opacity));
    }
    return all.join(', ') || 'none';
  }

  var SIDES = { Left: 'flex-start', Center: 'center', Right: 'flex-end' };
  var PLACES = { Top: 'flex-start', Middle: 'center', Bottom: 'flex-end' };

  function drawStream() {
    var up = !!words && words.state === 'words';
    show($('page'), up);
    if (!up) return;
    fillLines();
    var s = words.style, w = window.innerWidth, h = window.innerHeight;
    var page = $('page').style, box = $('box').style, lines = $('lines'), caption = $('caption'), footer = $('footer');
    var marginX = w * s.margin_x / 100, marginY = h * s.margin_y / 100;
    var bottom = s.footer_room ? Math.max(marginY, h * 0.1) : marginY;
    var captionSize = h * s.caption_size / 100, captionRoom = words.caption ? captionSize * 1.8 : 0;
    // Quoted: a family's name is text, whatever it holds.
    page.fontFamily = s.font ? JSON.stringify(s.font) + ', system-ui, sans-serif' : '';
    page.fontWeight = s.bold ? '700' : '400';
    page.fontStyle = s.italic ? 'italic' : 'normal';
    $('page').setAttribute('data-caption', s.caption_position);

    box.left = box.right = marginX + 'px';
    box.top = marginY + (s.caption_position === 'Top' ? captionRoom : 0) + 'px';
    box.bottom = bottom + (s.caption_position === 'Bottom' ? captionRoom : 0) + 'px';
    box.justifyContent = PLACES[s.position];

    show(caption, !!words.caption);
    setText(caption, words.caption);
    caption.style.fontSize = captionSize + 'px';
    caption.style.color = color(s.caption_color, 1);
    caption.style.textAlign = s.caption_align.toLowerCase();
    caption.style.textShadow = effects(s, captionSize, h);
    caption.style.top = s.caption_position === 'Top' ? -captionRoom + 'px' : '';
    caption.style.bottom = s.caption_position === 'Bottom' ? -captionRoom + 'px' : '';

    lines.style.alignSelf = SIDES[s.align];
    lines.style.textAlign = s.align.toLowerCase();
    lines.style.lineHeight = s.spacing;
    lines.style.color = color(s.color, 1);
    lines.style.textTransform = s.upper ? 'uppercase' : 'none';
    for (var i = 0; i < lines.children.length; i++) {
      var line = lines.children[i].style, second = lines.children[i].className === 'second';
      line.fontSize = second ? s.second_size + '%' : '';
      line.color = second ? color(s.second_color, 1) : '';
      line.fontStyle = second && s.second_italic ? 'italic' : '';
    }
    var max = h * s.size / 100, around = s.outline ? 2 * max * s.outline.width / 100 : 0;
    window.fitText(lines, (w - 2 * marginX) * 0.96, h - marginY - bottom - captionRoom - around, max, words.prose ? 'Big' : s.long_lines);
    lines.style.textShadow = effects(s, parseFloat(lines.style.fontSize), h);

    show(footer, !!words.footer);
    setText(footer, words.footer);
    footer.style.left = footer.style.right = marginX + 'px';
    footer.style.height = bottom + 'px';
    footer.style.fontSize = h * 0.027 + 'px';
    footer.style.color = color(s.color, 1);
    footer.style.textShadow = effects(s, h * 0.027, h);
  }

  function saved(key) {
    try { return localStorage.getItem('words.' + key); } catch (e) { return null; }
  }
  function save(key, value) {
    try { localStorage.setItem('words.' + key, value); } catch (e) { /* private browsing: kept for this visit */ }
  }

  // In rem, so a phone set to larger text starts larger.
  var SIZES = [1.1, 1.35, 1.65, 2, 2.5, 3.1, 3.9, 5];
  var size = Number(saved('size') || 3);
  if (!(SIZES[size] > 0)) size = 3;
  var SETS = ['dark', 'light', 'warm'];
  function known(set) { return SETS.indexOf(set) < 0 ? '' : set; }
  // This person's own colours, '' for the church's. Before there were three, `light` was 1 or 0.
  var own = known(saved('colors')) || { 1: 'light', 0: 'dark' }[saved('light')] || '';
  // The church's, kept so that the page opens in them.
  var church = known(saved('church')) || SETS[0];
  var picking = false;
  var wanted = saved('captions') === '1' && !stream && !$('captions-on').hasAttribute('hidden');

  var root = document.documentElement;
  var REST = 4000;        // ms the buttons stay without use
  var resting = false, idle = null;
  var hinted = false, hinting = false;
  var byKeys = false;     // the last thing used was a keyboard, not a finger or a mouse
  var focused = 0;        // when a faded button got the focus

  function isFull() { return !!(document.fullscreenElement || document.webkitFullscreenElement); }

  function rest(on) {
    clearTimeout(idle);
    resting = on;
    if (on) picking = false;
    // Fading away it stays the hint, or the buttons would flash up in its place.
    if (!on) {
      hinting = false;
      idle = setTimeout(rested, REST);
    }
    draw();
  }

  function rested() {
    if (!words || byKeys && $('bar').contains(document.activeElement)) return rest(false);
    if (hinted) return rest(true);
    hinted = hinting = true;
    picking = false;
    idle = setTimeout(function () { rest(true); }, REST);
    draw();
  }

  function measureBar() { document.body.style.setProperty('--bar', $('bar').offsetHeight + 'px'); }

  /* A button with only a picture: its name is read out, and shown to a mouse that rests on it. */
  function name(button, text) {
    button.setAttribute('aria-label', text);
    button.title = text;
  }

  function pick(open) {
    picking = open;
    draw();
    measureBar();
    $(open ? own || church : 'colors').focus();
  }

  function note(text) {
    setText($('note'), text);
    show($('note'), !!text);
  }

  function drawPhone() {
    var lost = connection === 'lost' || connection === 'full';
    if (words && known(words.colors) && words.colors !== church) save('church', church = words.colors);
    var colors = own || church;
    document.body.className = 'words' + (colors === SETS[0] ? '' : ' ' + colors) + (lost ? ' lost' : '') + (resting ? ' resting' : '') + (hinting ? ' hinting' : '');
    $('lines').style.fontSize = SIZES[size] + 'rem';
    $('smaller').disabled = size === 0;
    $('larger').disabled = size === SIZES.length - 1;
    show($('buttons'), !picking);
    show($('sets'), picking);
    $('colors').setAttribute('aria-expanded', String(picking));
    SETS.forEach(function (set) { $(set).setAttribute('aria-pressed', String(set === colors)); });
    $('reset').disabled = !own;
    $('captions-on').setAttribute('aria-pressed', String(wanted));
    name($('full'), isFull() ? t('Leave full screen') : t('Full screen'));
    $('full').querySelector('path').setAttribute('d', isFull() ? 'M7 3v4H3M17 7h-4V3M13 17v-4h4M3 13h4v4' : 'M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4');
    var status = connection === 'lost' ? t('Reconnecting…')
      : connection === 'full' ? t('Too many people are connected. This page keeps trying.') : '';
    setText($('status'), status);
    show($('status'), !!status);

    var on = connection === 'off' ? null : words;
    var up = !!on && on.state === 'words';
    // A countdown's every second is not read out.
    $('box').setAttribute('aria-live', up && on.count !== null ? 'off' : 'polite');
    if (up && fillLines()) $('page').scrollTop = 0;
    show($('lines'), up);
    setText($('caption'), up ? on.caption : '');
    show($('caption'), up && !!on.caption);
    setText($('footer'), up ? on.footer : '');
    show($('footer'), up && !!on.footer);
    setText($('message'), on && on.message || '');
    show($('message'), !!on && !!on.message);
    var title = on && !up && on.church || '';
    setText($('church'), title);
    show($('church'), !!title);
    if (up) note('');
    else if (on && on.state === 'picture') note(t('A picture or video is on the screen'));
    else if (on) note(title ? t('The words will appear here') : t('Nothing on screen right now'));
    else if (connection === 'off') note(t('The words aren\'t shown on phones right now'));
    else if (connection !== 'new') note('');
    var text = wanted && on ? captions || t('No captions right now') : '';
    setText($('captions'), text);
    show($('captions'), !!text);
  }

  function draw() {
    if (stream) drawStream();
    else drawPhone();
  }

  var source = null, retrying = null, lastHeard = Date.now(), reloading = false;
  // Names this open page, so its new stream replaces one it lost without the computer hearing of it.
  var page = Math.floor(Math.random() * 0xffffffff).toString(16);

  function address() {
    return stream ? '/events?for=stream' : '/events?for=words&page=' + page + (wanted ? '&captions=1' : '');
  }

  function connect() {
    clearTimeout(retrying);
    retrying = null;
    if (source) source.close();
    var me = source = new EventSource(address()), opened = false;
    lastHeard = Date.now();
    function on(name, does) {
      me.addEventListener(name, function (event) {
        if (me !== source) return;
        lastHeard = Date.now();
        does(event.data);
      });
    }
    on('open', function () { opened = true; });
    on('ping', function () {});
    on('now', function (now) { offset = Number(now) - steadyNow(); });
    on(stream ? 'stream' : 'words', function (data) {
      try { words = JSON.parse(data); } catch (e) { return; }
      connection = 'ok';
      if ((words.v !== config.v || words.lang !== config.lang) && !reloading) reload();
      draw();
      tick();
    });
    on('words_captions', function (data) {
      try { captions = JSON.parse(data); } catch (e) { return; }
      draw();
    });
    me.addEventListener('error', function () {
      if (me !== source) return;
      // Never the browser's own retry: every phone in the room would come back in the same moment.
      if (opened || stream) lost('lost');
      else refused();
    });
  }

  /* The app was updated or its language changed: the page it serves now. A room full of phones spreads it out. */
  function reload() {
    reloading = true;
    var after = stream ? 5000 - (Date.now() - loadedAt) : 5000 + Math.random() * 20000;
    setTimeout(function () { location.reload(); }, Math.max(0, after));
  }

  /* An event stream doesn't say why it was refused: ask the same address in a way that does. */
  function refused() {
    var asked = new XMLHttpRequest(), done = false, me = source;
    asked.onreadystatechange = function () {
      if (done || asked.readyState < 2) return;
      done = true;
      var status = 0;
      try { status = asked.status; } catch (e) { /* no answer at all */ }
      asked.abort();
      if (me === source) lost(status === 404 ? 'off' : status === 503 ? 'full' : 'lost');
    };
    asked.open('GET', address());
    asked.send();
  }

  function lost(how) {
    if (source) source.close();
    source = null;
    connection = how;
    if (how === 'off') words = captions = null;
    draw();
    clearTimeout(retrying);
    var soon = how === 'lost';
    retrying = setTimeout(connect, soon ? 2000 + Math.random() * 4000 : 10000 + Math.random() * 20000);
    // Old words over a live picture are worse than none.
    if (stream) {
      setTimeout(function () {
        if (connection === 'ok') return;
        words = null;
        draw();
      }, 5000);
    }
  }

  /* Pings come every 10 s: without one the connection is dead and the browser doesn't know. */
  setInterval(function () {
    if (source && Date.now() - lastHeard > (stream ? 15000 : 25000)) lost('lost');
  }, 2500);

  if (!window.EventSource) {
    if (!stream) note(t('This browser can\'t show the words. Try another one.'));
    return;
  }

  if (stream) {
    window.addEventListener('resize', draw);
  } else {
    $('smaller').setAttribute('aria-label', t('Smaller text'));
    $('larger').setAttribute('aria-label', t('Larger text'));
    name($('colors'), t('Colours'));
    $('sets').setAttribute('aria-label', t('Colours'));
    name($('dark'), t('Dark'));
    name($('light'), t('Light'));
    name($('warm'), t('Warm'));
    setText($('reset'), t('Reset'));
    setText($('captions-on'), t('Captions'));
    $('smaller').onclick = function () { save('size', size = Math.max(0, size - 1)); draw(); };
    $('larger').onclick = function () { save('size', size = Math.min(SIZES.length - 1, size + 1)); draw(); };
    $('colors').onclick = function () { pick(true); };
    SETS.forEach(function (set) {
      $(set).onclick = function () {
        save('colors', own = set);
        pick(false);
      };
    });
    $('reset').onclick = function () {
      own = '';
      try {
        localStorage.removeItem('words.colors');
        localStorage.removeItem('words.light');
      } catch (e) { /* as in save */ }
      pick(false);
    };
    $('captions-on').onclick = function () {
      save('captions', (wanted = !wanted) ? '1' : '0');
      captions = null;
      draw();
      connect();
    };
    show($('full'), document.fullscreenEnabled || document.webkitFullscreenEnabled);
    $('full').onclick = function () {
      var change = isFull() ? document.exitFullscreen || document.webkitExitFullscreen : root.requestFullscreen || root.webkitRequestFullscreen;
      var changing = change.call(isFull() ? document : root);
      // Refused (a phone's own rules): the page stays as it is.
      if (changing && changing['catch']) changing['catch'](function () {});
    };
    ['fullscreenchange', 'webkitfullscreenchange'].forEach(function (name) { document.addEventListener(name, draw); });

    // On each part and not on the document: iPhones send no click from a plain element to there.
    ['page', 'captions'].forEach(function (id) { $(id).addEventListener('click', function () { rest(!resting && !hinting); }); });
    // A faded button only comes back: a screen reader can press one nobody sees, and gives it the focus just before.
    $('bar').addEventListener('click', function (event) {
      if (resting || hinting || Date.now() - focused < 400) event.stopPropagation();
      rest(false);
    }, true);
    $('bar').addEventListener('focusin', function () {
      if (resting || hinting) focused = Date.now();
      rest(false);
    });
    document.addEventListener('keydown', function (event) {
      byKeys = true;
      // Enter's click comes after this has brought the buttons back.
      if ((resting || hinting) && $('bar').contains(document.activeElement)) focused = Date.now();
      // 32 to 40 scroll the words: Space, Page Up and Down, End, Home and the arrows.
      if (event.keyCode < 32 || event.keyCode > 40) rest(false);
      if (event.keyCode === 27 && picking) pick(false);
    });
    ['touchstart', 'mousedown'].forEach(function (name) {
      document.addEventListener(name, function () { byKeys = false; }, { passive: true });
    });
    setText($('hint'), t('Tap the words to show the buttons'));
    measureBar();
    window.addEventListener('resize', measureBar);
    rest(false);

    /* A phone put away gives its place back after a while; looked at again, it has the words at once. The video
       stream's page never does this: a scene shown again would start with old words. */
    var sleeping = null;
    document.addEventListener('visibilitychange', function () {
      clearTimeout(sleeping);
      if (document.hidden) {
        sleeping = setTimeout(function () {
          clearTimeout(retrying);
          if (source) source.close();
          source = null;
          if (connection === 'ok') connection = 'lost';
          draw();
        }, 30000);
      } else if (!source || Date.now() - lastHeard > 12000) {
        if (connection === 'ok') connection = 'lost';
        draw();
        connect();
      }
    });
    // Back from another page with the stream closed behind it (iPhones keep the page as it was).
    window.addEventListener('pageshow', function (event) { if (event.persisted) connect(); });
  }

  draw();
  connect();
})();

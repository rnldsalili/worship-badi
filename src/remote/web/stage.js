/* The wireless stage display. The computer sends what the stage shows as `stage` events (JSON) when it changes,
   and a `ping` every 10 s; this page draws it like the wired stage display and ticks its timers itself. Plain ES5,
   so an old TV's browser runs it: no modules, no build step, nothing loaded from anywhere else. */
(function () {
  'use strict';

  var config = JSON.parse(document.getElementById('config').textContent);
  var words = config.t;
  var loadedAt = Date.now();
  var root = document.documentElement;
  var page = document.getElementById('page');
  var status = document.getElementById('status');
  var full = document.getElementById('full');
  var $ = function (id) { return document.getElementById(id); };

  /* The page's own words, from the app in its language: "Item %{time}" with `time` filled in. */
  function t(key, values) {
    var text = words[key] || key;
    for (var name in values) {
      if (values.hasOwnProperty(name)) text = text.split('%{' + name + '}').join(values[name]);
    }
    return text;
  }

  function show(el, on) {
    if (on) el.removeAttribute('hidden');
    else el.setAttribute('hidden', '');
  }

  /* Writes only when it changed: the timers call this several times a second. */
  function setText(el, text) {
    if (el.textContent !== text) el.textContent = text;
  }

  if (!window.EventSource || !window.JSON || !document.querySelector || !Array.prototype.forEach) {
    status.textContent = t("This browser can't show the stage display. Try another one.");
    status.className = 'stuck';
    show(status, true);
    return;
  }

  /* ---- time ---------------------------------------------------------------------------------- */

  /* The computer's clock (ms) as this device's monotonic clock plus an offset, so a TV set to the wrong time still
     counts right. The largest offset seen is the one that came quickest; a jump means the app restarted. */
  var offset = null;
  function heardNow(now) {
    var seen = now - perfNow();
    if (offset === null || Math.abs(seen - offset) > 2000 || seen > offset) offset = seen;
  }
  function perfNow() {
    return window.performance && performance.now ? performance.now() : Date.now();
  }
  function opNow() {
    return perfNow() + (offset || 0);
  }

  function pad(n) { return n < 10 ? '0' + n : '' + n; }
  /* "4:05", or "1:02:05" past an hour. */
  function clockText(secs) {
    secs = Math.max(0, secs);
    var h = Math.floor(secs / 3600), m = Math.floor(secs / 60) % 60, s = secs % 60;
    return h > 0 ? h + ':' + pad(m) + ':' + pad(s) : m + ':' + pad(s);
  }
  /* A countdown: minutes past 60 stay minutes, rounded up so 0:00 means the time is up. */
  function countText(end) {
    var secs = Math.max(0, Math.ceil((end - opNow()) / 1000));
    return Math.floor(secs / 60) + ':' + pad(secs % 60);
  }
  function watchMs(watch) {
    return watch.from !== undefined ? opNow() - watch.from : watch.ms;
  }

  /* ---- state --------------------------------------------------------------------------------- */

  var stage = null, reloading = false;
  var drawn = { now: null, next: null, layout: null, flashed: null };

  function draw(next) {
    var old = stage;
    stage = next;
    if ((next.v !== config.v || next.lang !== config.lang) && !reloading) {
      reloading = true;
      // The app was updated or its language changed: load the page it serves now (at most every 5 s).
      setTimeout(function () { location.reload(); }, Math.max(0, 5000 - (Date.now() - loadedAt)));
    }
    if (!old || old.layout !== next.layout) {
      page.className = next.layout;
      drawn.now = drawn.next = null;
    }
    // "Amazing Grace · Verse 1": the section stays whole, the title takes the cut.
    var title = next.layout === 'timer' ? '' : next.title, cut = title.lastIndexOf(' · ');
    setText($('title-name'), cut < 0 ? title : title.slice(0, cut));
    setText($('title-section'), cut < 0 ? '' : title.slice(cut));
    show($('practice'), next.practice);
    setText($('practice'), t('PRACTICE'));
    var badge = $('badge');
    show(badge, !!next.badge);
    if (next.badge) {
      badge.className = next.badge;
      setText(badge, t({ black: 'BLACK', logo: 'LOGO', cleared: 'CLEARED' }[next.badge]));
    }
    show($('on-screen'), !!next.on_screen);
    if (next.on_screen) setText($('on-screen'), t('On screen: %{text}', { text: next.on_screen }));
    var large = next.layout === 'large' || next.layout === 'timer';
    show($('then'), large && !!next.next_item);
    setText($('then'), t('Then: %{item}', { item: next.next_item }));
    show($('transpose'), next.layout === 'chords' && next.transpose !== 0);
    setText($('transpose'), t('Transpose %{steps}', { steps: (next.transpose > 0 ? '+' : '') + next.transpose }));
    show($('clock'), next.layout !== 'timer');
    widths = '';
    setText($('next-label'), t('NEXT'));
    setText($('next-section'), next.next_section);
    show($('next-then'), !!next.next_item);
    setText($('next-then'), t('Then: %{item}', { item: next.next_item }));
    drawBanner(next.message);
    // The banner changes the slides' room: fit after it.
    drawSlides();
    placeFull();
    tick();
  }

  function drawBanner(message) {
    var banner = $('banner');
    show(banner, !!message);
    if (!message) return;
    setText($('banner-text'), message[0]);
    if (drawn.flashed !== message[1]) {
      drawn.flashed = message[1];
      banner.className = '';
      void banner.offsetWidth; // restarts the animation for each message sent, as the wired display does
      banner.className = 'flash';
    }
  }

  /* The time of day, its own `clock` event: the operator's computer writes it, once a minute. */
  function drawClock(text) {
    setText($('clock'), text);
    setText($('big-clock'), text);
    if (stage && stage.layout === 'timer') fitWidths();
  }

  /* Live captions, their own `captions` event (null when off): a word redraws only them. */
  function drawCaptions(captions) {
    var box = $('captions');
    show(box, !!captions);
    if (!captions) return;
    box.className = captions.top ? 'top' : '';
    var inner = $('captions-box');
    var size = captions.size / 10 + 'rem';
    if (inner.style.fontSize !== size) inner.style.fontSize = size;
    inner.style.maxHeight = captions.lines * 1.25 + 'em';
    var text = $('captions-text');
    text.style.backgroundColor = 'rgba(0,0,0,' + captions.opacity + ')';
    setText(text, captions.text);
    // The newest words at the bottom; older lines go off the top.
    inner.scrollTop = inner.scrollHeight;
  }

  /* ---- slides ---------------------------------------------------------------------------------- */

  /* What a slide box shows, as a key: redrawn and refitted only when it changed. */
  function slideKey(slide, chords) {
    return JSON.stringify([chords && slide.chords ? slide.chords : slide.lines, slide.count !== null, slide.prose]);
  }

  function drawSlides() {
    var chords = stage.layout === 'chords';
    var nowKey = slideKey(stage.now_slide, chords), nextKey = slideKey(stage.next_slide, chords);
    var resized = boxSizes() !== boxes;
    if (nowKey !== drawn.now || resized) {
      drawn.now = nowKey;
      fill($('now'), stage.now_slide, chords, true);
    }
    if (nextKey !== drawn.next || resized) {
      drawn.next = nextKey;
      fill($('next'), stage.next_slide, chords, false);
    }
    boxes = boxSizes();
  }

  var boxes = '';
  function boxSizes() {
    return [$('now').clientWidth, $('now').clientHeight, $('next').clientWidth, $('next').clientHeight].join();
  }

  function fill(box, slide, chords, isNow) {
    while (box.firstChild) box.removeChild(box.firstChild);
    if (chords && slide.chords && slide.count === null) {
      box.appendChild(chart(slide.chords));
      fitChart(box, (isNow ? 0.9 : 0.6) * innerHeight / 10);
      return;
    }
    var text = document.createElement('div');
    text.className = 'text nowrap';
    var lines = slide.count !== null ? [[countText(slide.count), false]] : slide.lines;
    for (var i = 0; i < lines.length; i++) {
      var line = document.createElement('div');
      if (lines[i][1]) line.className = 'second';
      line.textContent = lines[i][0] || ' ';
      text.appendChild(line);
    }
    box.appendChild(text);
    fit(box, stage.layout === 'large' ? 0.45 : 0.24, slide.prose);
  }

  /* The size that fits every line in the box, as the wired display picks it: lines stay whole unless that makes
     them too small (or it is a Bible passage and wrapping sets it bigger). Margins 3% at the sides, 4% above and
     below, at most `share` of the box's height. */
  function fit(box, share, prose) {
    var text = box.firstChild;
    var w = box.clientWidth * 0.94 * 0.96, h = box.clientHeight * 0.92;
    if (!text || w <= 0 || h <= 0) return;
    var max = box.clientHeight * share;
    text.className = 'text nowrap';
    text.style.width = '';
    text.style.fontSize = '100px';
    var unwrapped = Math.min(max, w * 100 / Math.max(1, text.offsetWidth), h * 100 / Math.max(1, text.offsetHeight));
    if (!prose && unwrapped >= Math.min(max, h / 14)) {
      text.style.fontSize = unwrapped + 'px';
      return;
    }
    text.className = 'text wrap';
    text.style.width = w + 'px';
    var lo = 6, hi = max;
    for (var i = 0; i < 12; i++) {
      var mid = (lo + hi) / 2;
      text.style.fontSize = mid + 'px';
      if (text.scrollHeight <= h && text.scrollWidth <= w + 1) lo = mid;
      else hi = mid;
    }
    var size = Math.max(lo, unwrapped);
    text.style.fontSize = size + 'px';
    if (size === unwrapped) {
      text.className = 'text nowrap';
      text.style.width = '';
    } else if (text.scrollWidth > w + 1) {
      // A word wider than the box even at the smallest size: broken, rather than cut off at the edge.
      text.className = 'text wrap breaking';
    }
  }

  /* The Chords layout's lines: words that never break apart, each part a chord over its syllable. */
  function chart(lines) {
    var el = document.createElement('div');
    el.className = 'chart';
    for (var i = 0; i < lines.length; i++) {
      var line = document.createElement('div');
      line.className = 'cline';
      var kind = Object.keys(lines[i])[0], value = lines[i][kind];
      if (kind === 'plain') {
        line.textContent = value || ' ';
      } else if (kind === 'chords') {
        line.className = 'cline chords';
        for (var c = 0; c < value.length; c++) line.appendChild(chord(value[c]));
      } else {
        for (var w = 0; w < value.length; w++) {
          if (w > 0) line.appendChild(document.createTextNode(' '));
          var word = document.createElement('span');
          word.className = 'word';
          for (var p = 0; p < value[w].length; p++) {
            var part = document.createElement('span');
            part.className = 'part';
            part.appendChild(chord(value[w][p][0]));
            part.appendChild(document.createTextNode(value[w][p][1] || ' '));
            word.appendChild(part);
          }
          line.appendChild(word);
        }
      }
      el.appendChild(line);
    }
    return el;
  }

  function chord(name) {
    var el = document.createElement('span');
    el.className = 'chord';
    el.textContent = name || ' ';
    return el;
  }

  /* The largest size, at most `max` px, at which the chart fits its box with every line whole, as the wired display
     sets it; lines wrap between words only when that would leave the words under half the size. */
  function fitChart(box, max) {
    var el = box.firstChild;
    var w = box.clientWidth * 0.94, h = box.clientHeight;
    if (w <= 0 || h <= 0) return;
    el.className = 'chart whole';
    el.style.width = '';
    el.style.fontSize = '100px';
    var whole = Math.min(max, w * 100 / Math.max(1, el.offsetWidth), h * 100 / Math.max(1, el.offsetHeight));
    if (whole >= max / 2) {
      el.style.fontSize = whole + 'px';
      return;
    }
    el.className = 'chart';
    el.style.width = w + 'px';
    var lo = whole, hi = max;
    for (var i = 0; i < 12; i++) {
      var mid = (lo + hi) / 2;
      el.style.fontSize = mid + 'px';
      if (el.scrollHeight <= h && el.scrollWidth <= w + 1) lo = mid;
      else hi = mid;
    }
    el.style.fontSize = lo + 'px';
  }

  /* ---- ticking ------------------------------------------------------------------------------- */

  var ticker = null;

  /* Pace colours: amber in the last stretch, red past it. */
  function pace(el, closing, over) {
    var name = over ? 'over' : closing ? 'closing' : '';
    if ((el.getAttribute('data-pace') || '') !== name) el.setAttribute('data-pace', name);
  }

  /* One of the Timer layout's big readouts; gives the element showing its value. */
  function readout(id, label, value) {
    var el = $(id);
    show(el, value !== null);
    if (value !== null) {
      setText(el.firstElementChild, t(label));
      setText(el.lastElementChild, value);
    }
    return el.lastElementChild;
  }

  /* Redraws every time on the page; while one of them is counting, again just after the next of their seconds turns:
     a time counts whole seconds from its own end or start, whose ms within the second (`phase`) say when. */
  function tick() {
    if (ticker) clearTimeout(ticker);
    ticker = null;
    if (!stage) return;
    var s = stage, timer = s.layout === 'timer', soonest = Infinity;
    var counting = function (phase) { soonest = Math.min(soonest, ((phase - opNow()) % 1000 + 1000) % 1000); };

    show($('countdown'), s.countdown !== null);
    if (s.countdown !== null) {
      setText($('countdown'), t('Countdown %{time}', { time: countText(s.countdown) }));
      counting(s.countdown);
    }

    var media = [];
    for (var i = 0; i < s.media.length; i++) {
      var clock = s.media[i];
      var left = clock.end !== undefined ? clock.end - opNow() : clock.left;
      // Rounded: it turns at the half second.
      if (clock.end !== undefined) counting(clock.end - 500);
      media.push(t(clock.text, { time: clockText(Math.round(left / 1000)) }));
    }
    show($('media'), media.length > 0);
    setText($('media'), media.join(' · '));

    var item = null, itemClosing = false, itemOver = false;
    if (s.item_end !== null) {
      var secs = Math.ceil((s.item_end - opNow()) / 1000);
      itemOver = secs < 0;
      itemClosing = secs <= 60;
      item = itemOver ? t('+%{time} over', { time: clockText(-secs) }) : t('%{time} left', { time: clockText(secs) });
      counting(s.item_end);
    }
    show($('item'), !timer && item !== null);
    if (item !== null) {
      setText($('item'), t('Item %{time}', { time: item }));
      pace($('item'), itemClosing, itemOver);
    }
    pace(readout('item-readout', 'ITEM', timer ? item : null), itemClosing, itemOver);

    var service = null;
    if (s.service) {
      service = clockText(Math.floor(watchMs(s.service) / 1000));
      if (s.service.from !== undefined) counting(s.service.from);
    }
    show($('service'), !timer && service !== null);
    if (service !== null) setText($('service'), t('Service %{time}', { time: service }));
    readout('service-readout', 'SERVICE', timer ? service : null);

    var sermon = null, sermonClosing = false, sermonOver = false;
    if (s.sermon) {
      var spent = Math.floor(watchMs(s.sermon) / 1000), target = s.sermon_minutes * 60;
      sermonOver = spent > target;
      sermonClosing = spent + 300 >= target;
      sermon = sermonOver ? '+' + clockText(spent - target) : clockText(spent);
      if (s.sermon.from !== undefined) counting(s.sermon.from);
    }
    show($('sermon'), !timer && sermon !== null);
    if (sermon !== null) {
      setText($('sermon'), t('Sermon %{time}', { time: sermon }));
      pace($('sermon'), sermonClosing, sermonOver);
    }
    pace(readout('sermon-readout', 'SERMON', timer ? sermon : null), sermonClosing, sermonOver);

    // A countdown slide's time, refitted only when its width can change (10:00 to 9:59).
    var slides = [[s.now_slide, 'now'], [s.next_slide, 'next']];
    for (var k = 0; k < slides.length; k++) {
      if (slides[k][0].count === null) continue;
      counting(slides[k][0].count);
      var box = $(slides[k][1]), text = box.firstChild, shown = countText(slides[k][0].count);
      if (text && text.className.indexOf('text') === 0 && text.firstChild) {
        var before = text.firstChild.textContent;
        setText(text.firstChild, shown);
        if (before.length !== shown.length) fit(box, s.layout === 'large' ? 0.45 : 0.24, false);
      }
    }

    if (timer) fitWidths();
    // A moment after the second turns, so the time shown is already the new one.
    if (soonest < Infinity) ticker = setTimeout(tick, soonest + 8);
  }

  /* The Timer layout's clock and readouts at their full size unless the screen is too narrow (a tablet held upright):
     then smaller. Measured only when a text's length changes, not at every tick. */
  var widths = '';
  function fitWidths() {
    var clock = $('big-clock'), readouts = $('readouts');
    var key = [clock.textContent.length, readouts.textContent.length, innerWidth].join();
    if (key === widths) return;
    widths = key;
    var room = page.clientWidth * 0.94;
    [[clock, 2.6], [readouts, 0.36]].forEach(function (fit) {
      fit[0].style.fontSize = fit[1] + 'rem';
      var wide = fit[0].scrollWidth;
      if (wide > room) fit[0].style.fontSize = fit[1] * room / wide + 'rem';
    });
  }

  /* ---- the stream ------------------------------------------------------------------------------ */

  var source = null, lastHeard = Date.now(), asleep = false, sleeping = null;

  function connect() {
    if (source) source.close();
    var me = source = new EventSource('/events');
    me.addEventListener('open', heard);
    me.addEventListener('ping', heard);
    me.addEventListener('stage', function (event) {
      heard();
      var next;
      try { next = JSON.parse(event.data); } catch (e) { return; }
      heardNow(next.now);
      draw(next);
    });
    me.addEventListener('clock', function (event) {
      heard();
      try { drawClock(JSON.parse(event.data)); } catch (e) { /* a broken message: the next one draws */ }
    });
    me.addEventListener('captions', function (event) {
      heard();
      try { drawCaptions(JSON.parse(event.data)); } catch (e) { /* a broken message: the next one draws */ }
    });
    me.addEventListener('error', function () {
      if (me !== source) return;
      lost(true);
      // A browser that gave up (the app was closed, then opened again; too many connections) needs a new stream;
      // the others retry.
      if (me.readyState === 2) setTimeout(function () { if (me === source) connect(); }, 2000);
    });
  }

  function heard() {
    lastHeard = Date.now();
    lost(false);
  }

  /* No stream: the words still up may be stale, so they are dimmed under "Reconnecting…" (`body.lost`). */
  function lost(on) {
    show(status, on);
    document.body.classList[on ? 'add' : 'remove']('lost');
  }

  /* Nothing for 25 s (pings come every 10): the connection is dead without the browser knowing. */
  setInterval(function () {
    if (!asleep && Date.now() - lastHeard > 25000) {
      lost(true);
      lastHeard = Date.now();
      connect();
    }
  }, 5000);

  /* Hidden for a while (a forgotten tab): the stream is closed, so it holds none of the computer's connections;
     shown again, it reconnects. */
  document.addEventListener('visibilitychange', function () {
    if (sleeping) clearTimeout(sleeping);
    sleeping = null;
    if (document.hidden) {
      sleeping = setTimeout(function () {
        asleep = true;
        if (source) source.close();
        source = null;
      }, 30000);
    } else if (asleep) {
      asleep = false;
      lastHeard = Date.now();
      connect();
    }
  });

  /* ---- the window ------------------------------------------------------------------------------ */

  /* 1rem is 10% of the visible height: a phone's address bar is not counted, as 100vh would count it. */
  function resize() {
    var size = innerHeight / 10 + 'px';
    if (root.style.fontSize !== size) root.style.fontSize = size;
    if (stage) drawSlides();
    placeFull();
  }
  var resizing = null;
  window.addEventListener('resize', function () {
    if (resizing) clearTimeout(resizing);
    resizing = setTimeout(resize, 100);
  });

  /* Full screen, where the browser has it: a button that fades with the pointer still. */
  var canFull = document.fullscreenEnabled || document.webkitFullscreenEnabled;
  var idle = null;
  function isFull() { return !!(document.fullscreenElement || document.webkitFullscreenElement); }
  function wake() {
    full.className = '';
    document.body.classList.remove('idle');
    show(full, canFull && !isFull());
    placeFull();
    if (idle) clearTimeout(idle);
    idle = setTimeout(function () {
      full.className = 'faded';
      document.body.classList.add('idle');
    }, 3000);
  }

  /* The Full screen button stays clear of the message banner: above it where the banner is at the bottom (the Timer
     layout). */
  function placeFull() {
    var banner = $('banner'), bottom = '';
    if (!banner.hasAttribute('hidden') && !full.hasAttribute('hidden')) {
      var r = banner.getBoundingClientRect();
      if (r.bottom > innerHeight - full.offsetHeight - innerHeight * 0.04) bottom = innerHeight - r.top + innerHeight * 0.02 + 'px';
    }
    if (full.style.bottom !== bottom) full.style.bottom = bottom;
  }
  full.textContent = t('Full screen');
  full.addEventListener('click', function () {
    if (root.requestFullscreen) root.requestFullscreen();
    else if (root.webkitRequestFullscreen) root.webkitRequestFullscreen();
  });
  ['mousemove', 'touchstart', 'keydown'].forEach(function (name) {
    document.addEventListener(name, wake, { passive: true });
  });
  ['fullscreenchange', 'webkitfullscreenchange'].forEach(function (name) {
    document.addEventListener(name, function () { wake(); resize(); });
  });

  status.textContent = t('Reconnecting…');
  resize();
  wake();
  connect();
})();

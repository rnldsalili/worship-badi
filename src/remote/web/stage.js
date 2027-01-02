/* Plain ES5, so an old TV's browser runs it. Every key passed to t must be listed in `http::PAGE_WORDS`. */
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

  /* The computer's clock (ms) as this device's monotonic clock plus an offset, so a TV set to the wrong time still
     counts right. The largest offset seen is the one that came quickest; a jump means the app restarted. */
  var offset = null;
  function heardNow(event) {
    var now = Number(event.data), seen = now - perfNow();
    if (offset === null || Math.abs(seen - offset) > 2000 || seen > offset) offset = seen;
  }
  function perfNow() {
    return window.performance && performance.now ? performance.now() : Date.now();
  }
  function opNow() {
    return perfNow() + (offset || 0);
  }

  function pad(n) { return n < 10 ? '0' + n : '' + n; }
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

  /* `layout`: how the page is laid out, Whole song with chords as without; `charts`: the layout picked has chords. */
  var stage = null, reloading = false, layout = null, charts = false;
  /* `large`: long lines break rather than shrink. `first`: of the next slide, its first line. `captioned`: captions lie
     over the foot of the screen, so the next slide keeps its room, or they would lie over the words now. */
  var large = false, first = false, captioned = false, color = 'white', looks = '';
  var song = null;
  var drawn = { now: null, next: null, song: null, room: null, whole: false, at: null, flashed: null };

  /* What this device chose for itself, kept in its browser only (which may have no storage): '' is as the computer
     has it. `chords`: semitones this device moves the chords by. `text`, `next`, `color`: the values of the stage's
     own. `size`: steps of Whole song's text size. */
  var OWN_KEY = 'worship-badi-stage';
  var LAYOUTS = [['', t('Same as the computer')], ['lyrics', t('Lyrics')], ['large', t('Lyrics, large')], ['next', t('Next up')],
    ['timer', t('Timer')], ['chords', t('Chords')], ['song', t('Whole song')], ['song_chords', t('Whole song, chords')]];
  var LANGUAGES = [['', t('Same as the computer')], ['both', t('Both')], ['first', t('First language only')], ['second', t('Second language only')]];
  var TEXTS = [['', t('Same as the computer')], ['normal', t('Normal')], ['large', t('Large')]];
  var NEXTS = [['', t('Same as the computer')], ['whole', t('Whole slide')], ['first', t('First line')]];
  var COLORS = [['', t('Same as the computer')], ['white', t('White')], ['warm', t('Warm')], ['yellow', t('Yellow')]];
  var own = { layout: '', text: '', next: '', color: '', language: '', chords: 0, size: 0 };
  var SIZES = 5;
  function within(most, value) { return Math.max(-most, Math.min(most, Math.round(value) || 0)); }
  function known(choices, value) {
    return choices.some(function (choice) { return choice[0] === value; }) ? value : '';
  }
  try {
    var saved = JSON.parse(localStorage.getItem(OWN_KEY)) || {};
    own.layout = known(LAYOUTS, saved.layout);
    own.text = known(TEXTS, saved.text);
    own.next = known(NEXTS, saved.next);
    own.color = known(COLORS, saved.color);
    own.language = known(LANGUAGES, saved.language);
    own.chords = within(11, saved.chords);
    own.size = within(SIZES, saved.size);
  } catch (e) { /* no storage, or nothing usable in it */ }

  function draw(next) {
    stage = next;
    layout = own.layout || next.layout;
    charts = layout === 'chords' || layout === 'song_chords';
    if (layout === 'song_chords') layout = 'song';
    // With no item's words on screen (a countdown, a video), or before its `song` has come, as Lyrics.
    if (layout === 'song' && !(song && next.at && next.at[0] === song.token)) layout = 'lyrics';
    if ((next.v !== config.v || next.lang !== config.lang) && !reloading) {
      reloading = true;
      setTimeout(function () { location.reload(); }, Math.max(0, 5000 - (Date.now() - loadedAt)));
    }
    large = (own.text || next.text) === 'large';
    first = (own.next || next.next) === 'first' && shortensNext();
    color = own.color || next.color;
    dress();
    if (chooserOpen()) mark();
    // "Amazing Grace · Verse 1": the section stays whole, the title takes the cut.
    var title = layout === 'timer' ? '' : next.title, cut = title.lastIndexOf(' · ');
    setText($('title-name'), cut < 0 ? title : title.slice(0, cut));
    setText($('title-section'), cut < 0 ? '' : title.slice(cut));
    show($('practice'), next.practice);
    setText($('practice'), t('PRACTICE'));
    var badge = $('badge');
    show(badge, !!next.badge);
    if (next.badge) {
      badge.className = next.badge;
      setText(badge, t({ black: 'BLACK', logo: 'LOGO', test: 'TEST PATTERN', cleared: 'CLEARED' }[next.badge]));
    }
    show($('on-screen'), !!next.on_screen);
    if (next.on_screen) setText($('on-screen'), t('On screen: %{text}', { text: next.on_screen }));
    var nextless = layout === 'large' || layout === 'timer' || layout === 'song';
    show($('then'), nextless && !!next.next_item);
    setText($('then'), t('Then: %{item}', { item: next.next_item }));
    var steps = next.transpose ? [t('Transpose %{steps}', { steps: signed(next.transpose) })] : [];
    if (own.chords) steps.push(t('My chords %{steps}', { steps: chordSteps() }));
    show($('transpose'), charts && steps.length > 0);
    setText($('transpose'), steps.join(' · '));
    show($('clock'), layout !== 'timer');
    widths = '';
    setText($('next-label'), t('NEXT'));
    setText($('next-section'), next.next_section);
    show($('next-then'), !!next.next_item && next.next_item !== next.next_section);
    setText($('next-then'), t('Then: %{item}', { item: next.next_item }));
    drawBanner(next.message);
    // The banner changes the slides' room: fit after it.
    drawSlides();
    placeFull();
    tick();
  }

  function shortensNext() { return layout === 'lyrics' || layout === 'chords'; }

  function dress() {
    var now = layout + (large ? ' breaks' : '') + (first ? ' first' : '') + (captioned ? ' captioned' : '') + ' in-' + color;
    if (now === looks) return;
    page.className = looks = now;
    drawn.now = drawn.next = drawn.at = null;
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

  function drawClock(text) {
    setText($('clock'), text);
    setText($('big-clock'), text);
    if (layout === 'timer') fitWidths();
    // It comes after the first slide, and on a phone may give the header another row.
    else if (stage && layout !== 'song' && boxSizes() !== boxes) drawSlides();
  }

  /* Its own event, so no phone remote gets it. */
  function drawNote(text) {
    setText($('note'), text);
    show($('note'), !!text);
    // It changes the slides' room.
    if (stage) drawSlides();
  }

  function drawCaptions(captions) {
    var box = $('captions');
    show(box, !!captions);
    if (captioned !== (!!captions && !captions.top)) {
      captioned = !captioned;
      if (stage) {
        dress();
        drawSlides();
      }
    }
    if (!captions) return;
    box.className = captions.top ? 'top' : '';
    var inner = $('captions-box');
    var size = captions.size / 10 + 'rem';
    if (inner.style.fontSize !== size) inner.style.fontSize = size;
    inner.style.maxHeight = captions.lines * 1.25 + 'em';
    var text = $('captions-text');
    text.style.backgroundColor = 'rgba(0,0,0,' + captions.opacity + ')';
    setText(text, captions.text);
    inner.scrollTop = inner.scrollHeight;
  }

  /* A slide's lines in the language shown, the second alone set as the first is. A slide without it shows what it has.
     As `StageLanguage::of`. */
  function spoken(lines) {
    var language = own.language || stage.language;
    if (language === 'both') return lines;
    var kept = lines.filter(function (line) { return line[1] === (language === 'second'); });
    return kept.length ? kept.map(function (line) { return [line[0], false]; }) : lines;
  }

  /* What a slide box shows, as a key: redrawn and refitted only when it changed. */
  function slideKey(slide, chords) {
    var words = chords && slide.chords ? [slide.chords, own.chords, slide.flats] : spoken(slide.lines);
    return JSON.stringify([words, slide.count !== null, slide.prose]);
  }

  function drawSong() {
    if (stage.at[0] !== song.token) return;
    var box = $('song'), key = JSON.stringify([song.token, own.language || stage.language, charts, own.chords]);
    if (drawn.song !== key) {
      drawn.song = key;
      drawn.at = null;
      while (box.firstChild) box.removeChild(box.firstChild);
      // Another song starts at its slide at once; only moves within it glide.
      box.style.scrollBehavior = 'auto';
      song.slides.forEach(function (slide, ix) {
        var verse = document.createElement('div');
        if (slide[0] && (!ix || song.slides[ix - 1][0] !== slide[0])) addLine(verse, 'label', slide[0]);
        if (charts && slide[2]) verse.appendChild(chart(slide[2], slide[3]));
        else spoken(slide[1]).forEach(function (line) { addLine(verse, line[1] ? 'second' : '', line[0]); });
        box.appendChild(verse);
      });
    }
    // At least 14 px: 5% of the height is small on a phone held sideways.
    var size = Math.max(14, innerHeight * 0.05 * Math.pow(1.15, own.size));
    var room = [key, size, box.clientWidth, box.clientHeight].join();
    if (drawn.room !== room) {
      drawn.room = room;
      // Larger where all of it still fits, as the wired display draws it (`song_scale`).
      var last = box.children[box.children.length - 1], larger = 1.6;
      for (; larger > 1; larger *= 0.95) {
        box.style.fontSize = size * larger + 'px';
        if (last.offsetTop + last.offsetHeight <= box.clientHeight) break;
      }
      drawn.whole = larger > 1;
      if (!drawn.whole) box.style.fontSize = size + 'px';
    }
    var at = [stage.at[1], box.style.fontSize, box.clientWidth, box.clientHeight].join();
    if (drawn.at === at) return;
    drawn.at = at;
    for (var i = 0; i < box.children.length; i++) box.children[i].className = i === stage.at[1] ? 'verse on' : 'verse';
    var on = box.children[stage.at[1]];
    box.scrollTop = drawn.whole ? 0 : on.offsetTop - Math.max(0, Math.min(box.clientHeight * 0.25, box.clientHeight - on.offsetHeight));
    void box.scrollTop;
    box.style.scrollBehavior = '';
  }

  function addLine(parent, name, text) {
    var line = document.createElement('div');
    if (name) line.className = name;
    line.textContent = text || ' ';
    parent.appendChild(line);
  }

  function drawSlides() {
    if (layout === 'song') {
      drawSong();
      return;
    }
    var chords = layout === 'chords', next = first ? stage.next_first : stage.next_slide;
    // Its height first: what is left is the slide now's.
    $('next').className = first && lineCount(next, chords) > 1 ? 'slide two' : 'slide';
    var nowKey = slideKey(stage.now_slide, chords), nextKey = slideKey(next, chords);
    var resized = boxSizes() !== boxes;
    if (nowKey !== drawn.now || resized) {
      drawn.now = nowKey;
      fill($('now'), stage.now_slide, chords, true);
    }
    if (nextKey !== drawn.next || resized) {
      drawn.next = nextKey;
      fill($('next'), next, chords, false);
    }
    boxes = boxSizes();
  }

  function lineCount(slide, chords) {
    return slide.count !== null ? 1 : (chords && slide.chords || spoken(slide.lines)).length;
  }

  var boxes = '';
  function boxSizes() {
    return [$('now').clientWidth, $('now').clientHeight, $('next').clientWidth, $('next').clientHeight].join();
  }

  function fill(box, slide, chords, isNow) {
    while (box.firstChild) box.removeChild(box.firstChild);
    if (chords && slide.chords && slide.count === null) {
      box.appendChild(chart(slide.chords, slide.flats));
      var max = (isNow ? 0.9 : 0.6) * innerHeight / 10;
      if (isNow && first) max = Math.max(max, box.clientHeight * 0.15);
      fitChart(box, max, large || first && !isNow);
      return;
    }
    var text = document.createElement('div');
    text.className = 'text nowrap';
    var lines = slide.count !== null ? [[countText(slide.count), false]] : spoken(slide.lines);
    for (var i = 0; i < lines.length; i++) {
      addLine(text, lines[i][1] ? 'second' : '', lines[i][0]);
    }
    box.appendChild(text);
    fit(box, layout === 'large' ? 0.45 : 0.24, slide.prose);
  }

  /* The largest size that fits the box (`fitText`): margins 3% at the sides, 4% above and below, at most `share` of the
     box's height. */
  function fit(box, share, prose) {
    var w = box.clientWidth * 0.94 * 0.96, h = box.clientHeight * 0.92;
    // A first line's letters are as large as a whole next slide's may be.
    var strip = first && box.id === 'next', max = strip ? 0.0576 * innerHeight : box.clientHeight * share;
    if (box.firstChild && w > 0 && h > 0) window.fitText(box.firstChild, w, h, max, prose || large || strip ? 'Big' : 'Automatic');
  }

  function signed(n) { return (n > 0 ? '+' : n < 0 ? '−' : '') + Math.abs(n); }

  /* This device's steps as a player reads them: "+2", or "−2 · Capo 2", since a capo there sounds as written. */
  function chordSteps() {
    var down = own.chords < 0 ? ' · ' + t('Capo %{fret}', { fret: -own.chords }) : '';
    return signed(own.chords) + down;
  }

  var SHARPS = ['C', 'C#', 'D', 'D#', 'E', 'F', 'F#', 'G', 'G#', 'A', 'A#', 'B'];
  var FLATS = ['C', 'Db', 'D', 'Eb', 'E', 'F', 'Gb', 'G', 'Ab', 'A', 'Bb', 'B'];
  /* A chord's root and bass ("F#m7/C#") moved by this device's steps, spelled as `flats` says for them
     (`chords::flats_by_step`). */
  function moved(name, flats) {
    var by = (own.chords + 12) % 12;
    if (!by) return name;
    var names = flats >> by & 1 ? FLATS : SHARPS;
    return name.replace(/(^|\/)([A-G])([#b]?)/g, function (all, before, note, sign) {
      return before + names[(SHARPS.indexOf(note) + (sign === '#' ? 1 : sign ? 11 : 0) + by) % 12];
    });
  }

  function chart(lines, flats) {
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
        for (var c = 0; c < value.length; c++) line.appendChild(chord(moved(value[c], flats)));
      } else {
        for (var w = 0; w < value.length; w++) {
          if (w > 0) line.appendChild(document.createTextNode(' '));
          var word = document.createElement('span');
          word.className = 'word';
          for (var p = 0; p < value[w].length; p++) {
            var part = document.createElement('span');
            part.className = 'part';
            part.appendChild(chord(moved(value[w][p][0], flats)));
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
     sets it; lines wrap between words only when that would leave the words under half the size, or with `wraps`. */
  function fitChart(box, max, wraps) {
    var el = box.firstChild;
    var w = box.clientWidth * 0.94, h = box.clientHeight;
    if (w <= 0 || h <= 0) return;
    el.className = 'chart whole';
    el.style.width = '';
    el.style.fontSize = '100px';
    var whole = Math.min(max, w * 100 / Math.max(1, el.offsetWidth), h * 100 / Math.max(1, el.offsetHeight));
    if (whole >= (wraps ? max : max / 2)) {
      el.style.fontSize = whole + 'px';
      return;
    }
    el.className = 'chart';
    el.style.width = w + 'px';
    // From below `whole`: the system font sets smaller letters wider than they measured at 100px.
    var lo = whole * 0.8, hi = max;
    for (var i = 0; i < 12; i++) {
      var mid = (lo + hi) / 2;
      el.style.fontSize = mid + 'px';
      if (el.scrollHeight <= h && el.scrollWidth <= w + 1) lo = mid;
      else hi = mid;
    }
    el.style.fontSize = lo + 'px';
    if (lo >= whole) return;
    el.className = 'chart whole';
    el.style.width = '';
    el.style.fontSize = whole + 'px';
  }

  var ticker = null;

  function pace(el, closing, over) {
    var name = over ? 'over' : closing ? 'closing' : '';
    if ((el.getAttribute('data-pace') || '') !== name) el.setAttribute('data-pace', name);
  }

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
    var s = stage, timer = layout === 'timer', soonest = Infinity;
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
        if (before.length !== shown.length) fit(box, layout === 'large' ? 0.45 : 0.24, false);
      }
    }

    if (timer) fitWidths();
    fitHeader();
    // On a phone a time that came or went may give the header another row, and the slides less room.
    if (layout !== 'song' && boxSizes() !== boxes) drawSlides();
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

  /* The header at its full size unless the screen is too narrow for the title and the times: then smaller. What comes
     next counts only where that leaves the letters large. Measured when a text's length changes, as above. */
  var headed = '';
  function fitHeader() {
    var header = $('header'), parts = [], key = [innerWidth, innerHeight], i;
    for (i = 0; i < header.children.length; i++) {
      var part = header.children[i];
      if (part.hidden) continue;
      parts.push(part);
      key.push(part.id, part.textContent.length);
    }
    if (key.join() === headed) return;
    headed = key.join();
    header.style.fontSize = '';
    var nexts = [$('on-screen'), $('then')].filter(function (part) {
      part.style.display = part.style.maxWidth = '';
      return !part.hidden;
    });
    // A phone held upright has a row for each (stage.css).
    if (window.matchMedia('(max-width: 600px) and (orientation: portrait)').matches) return;
    var rem = innerHeight / 10, room = page.clientWidth - 0.4 * rem, all = 0, later = 0;
    for (i = 0; i < parts.length; i++) {
      var id = parts[i].id, gap = i ? 0.2 * rem : 0;
      // A title too long for three quarters of the row is cut short.
      var wide = id === 'title' ? Math.min($('title-name').scrollWidth + $('title-section').offsetWidth, room * 0.75) : parts[i].scrollWidth;
      room -= gap;
      all += wide;
      if (nexts.indexOf(parts[i]) >= 0) later += wide;
    }
    var scale = room / all;
    if (scale < 0.75) scale = Math.min(0.75, Math.max(0.5, room / (all - later)));
    if (scale >= 1) return;
    scale *= 0.98;
    header.style.fontSize = 0.36 * scale + 'rem';
    // Exactly the room left: shrinking by itself, the title would lose a hair with them, and with it a letter.
    var left = (room - scale * (all - later)) / nexts.length;
    if (scale * all > room) nexts.forEach(function (part) {
      if (left < rem) part.style.display = 'none';
      else part.style.maxWidth = Math.floor(left) + 'px';
    });
  }

  var source = null, lastHeard = Date.now(), asleep = false, sleeping = null;

  function connect() {
    if (source) source.close();
    var me = source = new EventSource('/events');
    me.addEventListener('open', heard);
    // The clock comes first: the stage sent after it may be minutes old.
    me.addEventListener('now', heardNow);
    me.addEventListener('ping', function (event) {
      heard();
      heardNow(event);
    });
    me.addEventListener('stage', function (event) {
      heard();
      var next;
      try { next = JSON.parse(event.data); } catch (e) { return; }
      draw(next);
    });
    me.addEventListener('note', function (event) {
      heard();
      drawNote(JSON.parse(event.data));
    });
    me.addEventListener('song', function (event) {
      heard();
      try { song = JSON.parse(event.data); } catch (e) { return; }
      // The stage that names it comes right after; until then the old one stays up.
      if (stage && stage.at && stage.at[0] === song.token) draw(stage);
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

  var canFull = document.fullscreenEnabled || document.webkitFullscreenEnabled;
  var buttons = $('buttons'), mine = $('mine'), panel = $('panel');
  var idle = null;
  function isFull() { return !!(document.fullscreenElement || document.webkitFullscreenElement); }
  function wake() {
    buttons.className = '';
    document.body.classList.remove('idle');
    show(full, canFull);
    var name = isFull() ? t('Leave full screen') : t('Full screen');
    full.setAttribute('aria-label', name);
    full.title = name;
    full.querySelector('path').setAttribute('d', isFull() ? 'M7 3v4H3M17 7h-4V3M13 17v-4h4M3 13h4v4' : 'M3 7V3h4M13 3h4v4M17 13v4h-4M7 17H3v-4');
    placeFull();
    if (idle) clearTimeout(idle);
    idle = setTimeout(function () {
      if (chooserOpen()) return;
      buttons.className = 'faded';
      document.body.classList.add('idle');
    }, 3000);
  }

  function placeFull() {
    var banner = $('banner'), bottom = '';
    if (!banner.hasAttribute('hidden')) {
      var r = banner.getBoundingClientRect();
      if (r.bottom > innerHeight - buttons.offsetHeight - innerHeight * 0.04) bottom = innerHeight - r.top + innerHeight * 0.02 + 'px';
    }
    if (buttons.style.bottom !== bottom) buttons.style.bottom = bottom;
  }
  full.addEventListener('click', function () {
    var change = isFull() ? document.exitFullscreen || document.webkitExitFullscreen : root.requestFullscreen || root.webkitRequestFullscreen;
    change.call(isFull() ? document : root);
  });
  ['mousemove', 'touchstart', 'keydown'].forEach(function (name) {
    document.addEventListener(name, wake, { passive: true });
  });
  ['fullscreenchange', 'webkitfullscreenchange'].forEach(function (name) {
    document.addEventListener(name, function () { wake(); resize(); });
  });

  var choices = [];

  function chooserOpen() { return !panel.hasAttribute('hidden'); }

  function choose(open) {
    if (open) mark();
    show(panel, open);
    (open ? choices[0] : mine).focus();
    wake();
  }

  function chosen() {
    try { localStorage.setItem(OWN_KEY, JSON.stringify(own)); } catch (e) { /* no storage: until the page is closed */ }
    if (stage) draw(stage);
    mark();
  }

  function mark() {
    choices.forEach(function (button) {
      if (button.group) button.setAttribute('aria-pressed', own[button.group] === button.choice ? 'true' : 'false');
    });
    setText($('steps'), chordSteps());
    show($('size'), layout === 'song');
    show($('text'), layout !== 'song' && layout !== 'timer');
    show($('first'), shortensNext());
    show($('color'), layout !== 'timer');
  }

  function choice(parent, label, does) {
    var button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    button.addEventListener('click', does);
    parent.appendChild(button);
    choices.push(button);
    return button;
  }

  function group(title) {
    var el = document.createElement('div'), heading = document.createElement('h2');
    heading.textContent = title;
    el.setAttribute('role', 'group');
    el.setAttribute('aria-label', title);
    el.appendChild(heading);
    panel.appendChild(el);
    return el;
  }

  function oneOf(title, name, values) {
    var el = group(title);
    values.forEach(function (value) {
      var button = choice(el, value[1], function () {
        own[name] = value[0];
        chosen();
      });
      button.group = name;
      button.choice = value[0];
    });
    return el;
  }

  function buildChooser() {
    mine.textContent = t('This screen');
    setText($('panel-title'), t('These choices change this screen only.'));
    oneOf(t('Layout'), 'layout', LAYOUTS);
    oneOf(t('Text size'), 'text', TEXTS).id = 'text';
    oneOf(t('Next slide'), 'next', NEXTS).id = 'first';
    oneOf(t('Colour of the words'), 'color', COLORS).id = 'color';
    var el = group(t('My chords')), value = document.createElement('span');
    var step = function (name, most, by) {
      return function () {
        own[name] = within(most, own[name] + by);
        chosen();
      };
    };
    choice(el, '−', step('chords', 11, -1)).setAttribute('aria-label', t('Down a semitone'));
    value.id = 'steps';
    value.className = 'value';
    value.setAttribute('role', 'status');
    el.appendChild(value);
    choice(el, '+', step('chords', 11, 1)).setAttribute('aria-label', t('Up a semitone'));
    el = group(t('Text size'));
    el.id = 'size';
    choice(el, 'A−', step('size', SIZES, -1)).setAttribute('aria-label', t('Smaller text'));
    choice(el, 'A+', step('size', SIZES, 1)).setAttribute('aria-label', t('Larger text'));
    oneOf(t('Language'), 'language', LANGUAGES);
    choice(group(''), t('Done'), function () { choose(false); });
    mark();
    mine.addEventListener('click', function () { choose(true); });
  }

  /* A TV remote's arrows: left and right along a row, up and down to the nearest in another. */
  function arrow(key) {
    var all = (chooserOpen() ? choices : [mine, full]).filter(function (button) { return button.offsetWidth > 0; });
    var at = all.indexOf(document.activeElement), next = null;
    if (at < 0) {
      next = all[0];
    } else if (key === 37 || key === 39) {
      next = all[at + (key === 39 ? 1 : -1)];
    } else {
      var from = all[at].getBoundingClientRect(), best = Infinity;
      all.forEach(function (button) {
        var r = button.getBoundingClientRect(), down = (r.top - from.top) * (key === 40 ? 1 : -1);
        var far = down * 10 + Math.abs(r.left + r.width / 2 - from.left - from.width / 2);
        if (down > from.height / 2 && far < best) {
          best = far;
          next = button;
        }
      });
    }
    if (next) next.focus();
  }

  document.addEventListener('keydown', function (event) {
    var key = event.keyCode;
    if (key >= 37 && key <= 40) {
      event.preventDefault();
      if (layout === 'song' && !chooserOpen() && (key === 38 || key === 40)) $('song').scrollTop += (key - 39) * innerHeight * 0.3;
      else arrow(key);
    } else if ((key === 27 || key === 461 || key === 10009) && chooserOpen()) {
      // Esc, or Back on a TV's remote.
      event.preventDefault();
      choose(false);
    }
  });

  status.textContent = t('Reconnecting…');
  buildChooser();
  resize();
  wake();
  connect();
})();

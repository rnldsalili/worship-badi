/* The Tools tab: the sermon and service timers (start, pause, reset; they tick here from the `stage` event, no
   message per second), the message to the stage (typed, a preset, Clear), the saved audience messages (tap to show,
   Hide), the overlay and captions, and which theme the loaded service item, songs and Bible passages use. Draws `stage`
   (timers, the stage message), `tools` and `themes`. What the audience sees is marked data-shows: the output lock
   refuses it; timers and the stage message work while locked. */
(function () {
  'use strict';
  var R = window.Remote, t = R.t, el = R.el;
  var nodes = {}, stage = null, tools = null, offset = 0, ticker = null, savedJson = '', open = null;

  R.tab({ id: 'tools', label: t('Tools'), build: build });

  function button(cls, word, fn, shows) {
    var node = el('button', cls, word);
    node.type = 'button';
    if (shows) node.setAttribute('data-shows', '');
    R.tap(node, fn);
    return node;
  }

  function section(pane, title, note) {
    var box = el('section', 'tools-section');
    box.appendChild(el('h2', 'tools-head', title));
    if (note) box.appendChild(el('p', 'tools-note', note));
    pane.appendChild(box);
    return box;
  }

  function build(pane) {
    var scroll = el('div', 'tools-tab scroll');
    pane.appendChild(scroll);

    var timers = section(scroll, t('Timers'));
    nodes.sermon = timer(timers, 'sermon', t('SERMON'));
    nodes.service = timer(timers, 'service', t('SERVICE'));

    var toStage = section(scroll, t('Message to the stage'), t('Only the band and the preacher see it.'));
    var now = el('div', 'stage-now');
    var names = el('div', 'stage-now-text');
    names.appendChild(el('span', 'tools-label', t('On the stage now')));
    names.appendChild(nodes.stageText = el('span', 'stage-text'));
    now.appendChild(names);
    now.appendChild(nodes.stageClear = button('small', t('Clear'), function () { stageMessage(''); }));
    toStage.appendChild(now);
    var form = el('form', 'stage-form');
    form.setAttribute('action', '');
    nodes.field = el('input', 'stage-field');
    nodes.field.type = 'text';
    nodes.field.setAttribute('enterkeyhint', 'send');
    nodes.field.setAttribute('autocomplete', 'off');
    nodes.field.placeholder = t('Message for the stage');
    nodes.field.addEventListener('input', function () { nodes.send.disabled = !nodes.field.value.trim(); });
    form.appendChild(nodes.field);
    form.appendChild(nodes.send = button('control', t('Send'), function () {}));
    nodes.send.type = 'submit';
    nodes.send.disabled = true;
    form.addEventListener('submit', function (e) {
      e.preventDefault();
      var text = nodes.field.value.trim();
      if (!text) return;
      stageMessage(text, function () {
        nodes.field.value = '';
        nodes.send.disabled = true;
      });
      // Sent: the keyboard goes, so the phone shows what is on the stage now.
      nodes.field.blur();
    });
    toStage.appendChild(form);
    toStage.appendChild(nodes.presets = el('div', 'presets'));

    var toAudience = section(scroll, t('Message to the audience'));
    toAudience.appendChild(nodes.messages = el('div', 'messages'));
    nodes.hide = button('control wide', t('Hide message'), function () { R.send({ cmd: 'hide_message' }); }, true);
    toAudience.appendChild(nodes.hide);

    var screen = section(scroll, t('On the screen'));
    var row = el('div', 'toggles');
    nodes.overlay = toggle(row, t('Overlay'), 'overlay');
    nodes.captions = toggle(row, t('Captions'), 'captions');
    screen.appendChild(row);
    screen.appendChild(nodes.overlayNote = el('p', 'tools-note', t('No overlay image yet. Choose one in Settings → Outputs → Overlay.')));

    var looks = section(scroll, t('Themes'));
    nodes.item = picker(looks, t('This item'), function (theme) {
      var service = R.state.service;
      return { cmd: 'item_theme', id: R.state.themes.item.id, version: service ? service.version : 0, theme: theme };
    });
    nodes.songs = picker(looks, t('Songs'), function (theme) { return { cmd: 'song_theme', theme: theme }; });
    nodes.bible = picker(looks, t('Bible passages'), function (theme) { return { cmd: 'bible_theme', theme: theme }; });

    R.on('stage', drawStage);
    R.on('tools', drawTools);
    R.on('themes', drawThemes);
    R.on('live', drawThemes);
  }

  /* ---- timers -------------------------------------------------------------------------------- */

  /* A timer's card: its name and time on the left, Start or Pause on the right; Reset small, under the time, far
     from Start. */
  function timer(box, which, name) {
    var card = el('div', 'timer');
    var left = el('div', 'timer-left');
    var head = el('div', 'timer-head');
    head.appendChild(el('span', 'tools-label', name));
    var state = el('span', 'timer-state');
    head.appendChild(state);
    left.appendChild(head);
    var time = el('div', 'timer-time', '0:00');
    left.appendChild(time);
    var target = el('div', 'timer-target');
    left.appendChild(target);
    var reset = button('reset', t('Reset'), function () { R.send({ cmd: 'reset_timer', timer: which }); });
    left.appendChild(reset);
    card.appendChild(left);
    var go = button('go', t('Start'), function () {
      var running = stage && stage[which] && stage[which].from !== undefined;
      R.send({ cmd: running ? 'pause_timer' : 'start_timer', timer: which });
    });
    card.appendChild(go);
    box.appendChild(card);
    return { card: card, state: state, time: time, target: target, reset: reset, go: go };
  }

  function pad(n) { return (n < 10 ? '0' : '') + n; }
  function clockText(secs) {
    secs = Math.max(0, secs);
    var h = Math.floor(secs / 3600), m = Math.floor(secs / 60) % 60, s = secs % 60;
    return h > 0 ? h + ':' + pad(m) + ':' + pad(s) : m + ':' + pad(s);
  }

  /* The times, every half second while one runs; as the stage page counts them, from the operator's clock. */
  function tick() {
    ['sermon', 'service'].forEach(function (which) {
      var watch = stage[which], n = nodes[which];
      var secs = watch ? Math.floor((watch.from !== undefined ? Date.now() + offset - watch.from : watch.ms) / 1000) : 0;
      var text = clockText(secs), paceName = '';
      if (which === 'sermon' && watch) {
        var target = stage.sermon_minutes * 60;
        if (secs > target) {
          text = '+' + clockText(secs - target);
          paceName = 'over';
        } else if (secs + 300 >= target) {
          paceName = 'closing';
        }
      }
      R.setText(n.time, text);
      if ((n.time.getAttribute('data-pace') || '') !== paceName) n.time.setAttribute('data-pace', paceName);
    });
  }

  function drawStage(next) {
    stage = next;
    offset = next.now - Date.now();
    ['sermon', 'service'].forEach(function (which) {
      var watch = next[which], n = nodes[which];
      var running = !!watch && watch.from !== undefined;
      n.card.className = 'timer' + (running ? ' running' : watch ? ' paused' : '');
      R.setText(n.go, running ? t('Pause') : t('Start'));
      R.setText(n.state, running ? '' : watch ? t('Paused') : '');
      n.reset.disabled = !watch;
    });
    R.setText(nodes.sermon.target, t('Sermon length · %{minutes} min', { minutes: next.sermon_minutes }));
    var counting = (next.sermon && next.sermon.from !== undefined) || (next.service && next.service.from !== undefined);
    tick();
    if (counting && !ticker) ticker = setInterval(tick, 500);
    if (!counting && ticker) {
      clearInterval(ticker);
      ticker = null;
    }
    var message = next.message ? next.message[0] : '';
    R.setText(nodes.stageText, message || t('No message on the stage.'));
    nodes.stageText.classList.toggle('none', !message);
    nodes.stageClear.disabled = !message;
  }

  function stageMessage(text, then) {
    R.send({ cmd: 'stage_message', text: text }, function (answer) { if (answer.ok && then) then(); });
  }

  /* ---- the audience message, overlay and captions -------------------------------------------- */

  function drawTools(next) {
    var first = !tools;
    tools = next;
    if (first) {
      nodes.field.maxLength = next.max_text;
      next.presets.forEach(function (text) {
        nodes.presets.appendChild(button('preset', text, function () { stageMessage(text); }));
      });
    }
    // Rebuilt only when the saved messages changed, so a fill-in being typed survives other changes.
    var json = JSON.stringify(next.messages);
    if (json !== savedJson) {
      savedJson = json;
      drawMessages(next.messages);
    }
    var up = matching(next.messages, next.message);
    var rows = nodes.messages.querySelectorAll('.message');
    for (var i = 0; i < rows.length; i++) {
      rows[i].classList.toggle('up', i === up);
      rows[i].querySelector('.tag').textContent = i === up ? t('ON SCREEN') : '';
    }
    nodes.hide.disabled = next.message === null;
    nodes.overlay.set(next.overlay);
    nodes.overlay.node.disabled = !next.overlay_ready && !next.overlay;
    R.show(nodes.overlayNote, !next.overlay_ready && !next.overlay);
    R.show(nodes.captions.node, next.captions !== null);
    if (next.captions !== null) nodes.captions.set(next.captions);
  }

  /* The saved message showing: its text, with what filled its first {} (as the computer fills it). */
  function matching(messages, text) {
    if (text === null) return -1;
    for (var i = 0; i < messages.length; i++) {
      var saved = messages[i][1].trim(), at = saved.indexOf('{}');
      if (at < 0 ? text === saved : fits(text, saved.slice(0, at), saved.slice(at + 2))) return i;
    }
    return -1;
  }
  function fits(text, before, after) {
    return text.length > before.length + after.length && text.slice(0, before.length) === before &&
      text.slice(text.length - after.length) === after;
  }

  function drawMessages(messages) {
    var list = nodes.messages;
    while (list.lastChild) list.removeChild(list.lastChild);
    open = null;
    if (!messages.length) list.appendChild(el('p', 'empty', t('No saved messages yet.')));
    messages.forEach(function (saved) {
      var name = saved[0], text = saved[1], blank = text.indexOf('{}') >= 0;
      var row = el('div', 'message');
      var pick = el('button', 'message-pick');
      pick.type = 'button';
      pick.setAttribute('data-shows', '');
      var names = el('span', 'names');
      names.appendChild(el('span', 'title', name));
      // The {} as a blank to fill in, not code.
      names.appendChild(el('span', 'detail', text.split('{}').join('___')));
      pick.appendChild(names);
      pick.appendChild(el('span', 'tag'));
      row.appendChild(pick);
      list.appendChild(row);
      if (!blank) return R.tap(pick, function () { R.send({ cmd: 'show_message', name: name }); });
      // A {} to fill in first (a child's number): a field opens under it.
      var form = el('form', 'fill');
      form.setAttribute('action', '');
      R.show(form, false);
      var field = el('input', 'stage-field');
      field.type = 'text';
      field.maxLength = tools.max_text;
      field.setAttribute('enterkeyhint', 'done');
      field.setAttribute('autocomplete', 'off');
      field.placeholder = t('Fill in the blank');
      form.appendChild(field);
      var show = button('control', t('Show'), function () {}, true);
      show.type = 'submit';
      show.disabled = true;
      field.addEventListener('input', function () { show.disabled = !field.value.trim(); });
      form.appendChild(show);
      form.addEventListener('submit', function (e) {
        e.preventDefault();
        if (!field.value.trim()) return;
        if (R.locked()) return R.toast(t('Locked by the operator'));
        field.blur();
        R.send({ cmd: 'show_message', name: name, value: field.value.trim() }, function (answer) {
          if (!answer.ok) return;
          field.value = '';
          show.disabled = true;
          R.show(form, false);
          open = null;
        });
      });
      row.appendChild(form);
      R.tap(pick, function () {
        if (open && open !== form) R.show(open, false);
        var opening = form.hasAttribute('hidden');
        R.show(form, opening);
        open = opening ? form : null;
        if (opening) field.focus();
      });
    });
  }

  /* A button that turns something on the output on or off, saying which it is. */
  function toggle(row, word, cmd) {
    var node = el('button', 'toggle');
    node.type = 'button';
    node.setAttribute('data-shows', '');
    node.appendChild(el('span', 'toggle-name', word));
    var state = el('span', 'toggle-state');
    node.appendChild(state);
    R.tap(node, function () { R.send({ cmd: cmd }); });
    row.appendChild(node);
    return {
      node: node,
      set: function (on) {
        node.classList.toggle('on', on);
        node.setAttribute('aria-pressed', on ? 'true' : 'false');
        R.setText(state, on ? t('On') : t('Off'));
      }
    };
  }

  /* ---- themes -------------------------------------------------------------------------------- */

  /* A row with the phone's own picker. `body(theme)` is the command for a choice (null = the item's own default). */
  function picker(box, word, body) {
    var row = el('label', 'theme-row');
    var names = el('span', 'names');
    names.appendChild(el('span', 'theme-name', word));
    var detail = el('span', 'detail');
    names.appendChild(detail);
    row.appendChild(names);
    var wrap = el('span', 'theme-pick');
    var select = el('select');
    select.setAttribute('data-shows', '');
    wrap.appendChild(select);
    row.appendChild(wrap);
    box.appendChild(row);
    // `busy` while the phone's picker is open: events leave it alone, and what changed meanwhile shows once it closes.
    // A choice ends it too, as Android keeps the focus on a select after one.
    var p = { row: row, detail: detail, select: select, options: '', busy: false };
    select.addEventListener('focus', function () { p.busy = true; });
    select.addEventListener('blur', function () {
      p.busy = false;
      drawThemes();
    });
    select.addEventListener('change', function () {
      p.busy = false;
      var theme = select.value === '' ? null : Number(select.value);
      R.send(body(theme), function (answer) { if (!answer.ok) drawThemes(); });
    });
    return p;
  }

  /* The pickers from the newest `themes`; one being used is left alone. */
  function drawThemes() {
    var next = R.state.themes;
    if (!next) return;
    var item = next.item;
    R.show(nodes.item.row, !!item);
    if (item) {
      R.setText(nodes.item.detail, item.title);
      fill(nodes.item, [['', item.own]].concat(next.themes), item.theme === null ? '' : item.theme);
    }
    fill(nodes.songs, next.themes, next.song);
    fill(nodes.bible, next.themes, next.bible);
  }

  function fill(p, choices, current) {
    var select = p.select;
    select.disabled = R.locked();
    if (p.busy) return;
    var json = JSON.stringify(choices);
    if (json !== p.options) {
      p.options = json;
      while (select.lastChild) select.removeChild(select.lastChild);
      choices.forEach(function (choice) {
        var option = el('option', '', choice[1]);
        option.value = String(choice[0]);
        select.appendChild(option);
      });
    }
    select.value = String(current);
  }
})();

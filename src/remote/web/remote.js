/* The phone remote's core: signing in, the event stream, sending commands, the tabs and the toasts. Each tab is a
   file of its own under tabs/ that calls Remote.tab(…) and Remote.on(…): adding one never changes this file
   (docs/features/remote.md). No framework, no build step, nothing loaded from anywhere else. */
(function () {
  'use strict';

  var config = JSON.parse(document.getElementById('config').textContent);
  var $ = function (id) { return document.getElementById(id); };
  var PIN_KEY = 'worship-badi-pin', TAB_KEY = 'worship-badi-tab';
  var loadedAt = Date.now();

  /* The page's words, from the app in its language: "Removed %{name}" with `name` filled in. Every word is a call
     with the English text written out, as t('Undo'): the server finds them in the scripts and sends their
     translations with the page (`http::script_words`), so a word passed around in a variable is t(…) where it is
     written. */
  function t(key, values) {
    var text = config.t[key] || key;
    for (var name in values) {
      if (values.hasOwnProperty(name)) text = text.split('%{' + name + '}').join(values[name]);
    }
    return text;
  }

  /* Storage can be off (a private window): the phone then types the PIN at each visit. */
  function load(key) {
    try { return localStorage.getItem(key) || ''; } catch (e) { return ''; }
  }
  function save(key, value) {
    try {
      if (value) localStorage.setItem(key, value);
      else localStorage.removeItem(key);
    } catch (e) { /* not kept */ }
  }

  function el(tag, cls, text) {
    var node = document.createElement(tag);
    if (cls) node.className = cls;
    if (text !== undefined) node.textContent = text;
    return node;
  }
  function show(node, on) {
    if (on) node.removeAttribute('hidden');
    else node.setAttribute('hidden', '');
  }
  function setText(node, text) {
    if (node.textContent !== text) node.textContent = text;
  }

  var pin = '';
  var tabs = [], panes = {}, current = null;
  var listeners = {}, state = {};

  /* ---- presses ------------------------------------------------------------------------------- */

  function buzz() {
    if (navigator.vibrate) try { navigator.vibrate(8); } catch (e) { /* none */ }
  }
  /* The pressed look at once; the stream confirms what happened. */
  function flash(node) {
    node.classList.add('down');
    setTimeout(function () { node.classList.remove('down'); }, 160);
  }
  function locked() {
    return !!(state.live && state.live.locked);
  }
  function act(node, fn) {
    if (node.disabled) return;
    flash(node);
    buzz();
    // No connection: the press would go nowhere (`body.offline` greys the buttons).
    if (connection === 'offline' && !$('app').hasAttribute('hidden')) return toast(REASONS.offline);
    if (node.hasAttribute('data-shows') && locked()) return toast(REASONS.locked);
    fn();
  }
  /* Acts on touch-down, for buttons that are not in a scrolling list (Next, Previous). Marked `data-shows` when it
     changes what the audience sees: greyed out, and refused here, while the output is locked. */
  function press(node, fn) {
    node.addEventListener('pointerdown', function (e) {
      if (e.button > 0) return;
      e.preventDefault();
      act(node, fn);
    });
    // A keyboard's Enter or Space.
    node.addEventListener('click', function (e) { if (e.detail === 0) act(node, fn); });
  }
  /* Acts on a tap: a list under the finger still scrolls. */
  function tap(node, fn) {
    node.addEventListener('click', function () { act(node, fn); });
  }

  /* ---- toasts -------------------------------------------------------------------------------- */

  var toastTimer = null;
  /* A short line over the big buttons; with `action`, a button (Undo) that runs `then`. */
  function toast(text, action, then, ms) {
    var box = $('toast'), button = $('toast-action');
    setText($('toast-text'), text);
    show(button, !!action);
    button.textContent = action || '';
    button.onclick = action ? function () { hideToast(); buzz(); then(); } : null;
    show(box, true);
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(hideToast, ms || 3000);
  }
  function hideToast() {
    show($('toast'), false);
  }

  /* ---- commands ------------------------------------------------------------------------------ */

  /* What a refused command says, by the reason the computer gives. */
  var REASONS = {
    locked: t('Locked by the operator'),
    stale: t('That changed on the computer. Try again.'),
    waiting: t('The operator is saving their changes on the computer.'),
    not_found: t("That's no longer there."),
    busy: t('The computer is busy. Try again.'),
    bad: t('Something went wrong. Try again.'),
    no_captions: t("Captions didn't start. The computer shows why."),
    offline: t("Can't reach the computer. Check that this phone is on the church Wi-Fi.")
  };

  /* POSTs `body` with the PIN; then(status, answer), status 0 when the computer can't be reached. The custom header
     and the JSON type make it a request no page on another site can send. */
  function post(body, then) {
    var request = new XMLHttpRequest();
    request.open('POST', '/remote/api');
    request.setRequestHeader('Content-Type', 'application/json');
    request.setRequestHeader('X-Pin', pin);
    request.timeout = 8000;
    request.onload = function () {
      var answer;
      try { answer = JSON.parse(request.responseText); } catch (e) { answer = { ok: false, error: 'bad' }; }
      then(request.status, answer);
    };
    request.onerror = request.ontimeout = function () { then(0, { ok: false, error: 'offline' }); };
    request.send(JSON.stringify(body));
  }

  /* Sends a command; a refusal is shown as a toast. then(answer) gets {ok, data} or {ok: false, error}. */
  function send(body, then) {
    post(body, function (status, answer) {
      if (status === 401) return signedOut();
      if (status === 429) return keypad('blocked', answer.wait);
      if (status === 0) offline();
      if (!answer.ok) toast(REASONS[answer.error] || REASONS.bad);
      if (then) then(answer);
    });
  }

  /* ---- the stream ---------------------------------------------------------------------------- */

  var source = null, lastHeard = 0, failing = null, checking = null, connection = 'connecting', hellos = 0;

  /* Asks `hello` with the PIN, which answers the stream key, then opens the stream with the key: never the PIN in
     the stream's address, which a page on another site can request too. On every (re)connection, so an app restart
     or a new PIN needs no typing, or lands on "The PIN has changed". */
  function connect() {
    if (source) source.close();
    source = null;
    var n = ++hellos;
    post({ cmd: 'hello' }, function (status, answer) {
      if (n !== hellos) return;
      if (status === 200 && answer.data && answer.data.key) {
        // Signed in: this phone never types the PIN again, not even after the app restarts.
        save(PIN_KEY, pin);
        return open(answer.data.key);
      }
      if (status === 401) return signedOut();
      if (status === 429) return keypad('blocked', answer.wait);
      banner();
      if (!failing) failing = setTimeout(offline, 10000);
      check(3000);
    });
  }

  function open(key) {
    var me = source = new EventSource('/events?key=' + encodeURIComponent(key));
    me.addEventListener('open', heard);
    // The clock comes first: the stage sent after it may be minutes old.
    me.addEventListener('now', heardNow);
    me.addEventListener('ping', function (event) {
      heard();
      heardNow(event);
    });
    for (var name in listeners) {
      if (listeners.hasOwnProperty(name)) listen(name);
    }
    me.addEventListener('error', function () {
      if (me !== source) return;
      banner();
      if (!failing) failing = setTimeout(offline, 10000);
      // Given up (a refused key, the app was closed or restarted): ask again, then reconnect. Else the browser
      // retries by itself.
      if (me.readyState === 2) check(2000);
    });
  }

  function listen(name) {
    source.addEventListener(name, function (event) {
      heard();
      var data;
      try { data = JSON.parse(event.data); } catch (e) { return; }
      state[name] = data;
      var fns = listeners[name];
      for (var i = 0; i < fns.length; i++) fns[i](data);
    });
  }

  /* Connects again after `after` ms: `connect` asks whether the PIN still works first. */
  function check(after) {
    if (checking) return;
    checking = setTimeout(function () {
      checking = null;
      if (!$('app').hasAttribute('hidden') && !asleep) connect();
    }, after);
  }

  /* The computer's clock (ms), which the times it sends are on, as this phone's plus an offset. */
  var offset = 0;
  function heardNow(event) { offset = Number(event.data) - Date.now(); }

  function heard() {
    lastHeard = Date.now();
    if (failing) clearTimeout(failing);
    failing = null;
    connection = 'ok';
    banner();
  }

  function offline() {
    connection = 'offline';
    banner();
  }

  /* Nothing for 25 s (pings come every 10): the connection is dead without the browser knowing. */
  setInterval(function () {
    if (source && !asleep && Date.now() - lastHeard > 25000) {
      lastHeard = Date.now();
      connection = connection === 'ok' ? 'connecting' : connection;
      banner();
      connect();
    }
  }, 5000);
  /* Hidden for a while (a forgotten tab, a locked screen): the stream is closed, so it holds none of the
     computer's connections; shown again, it reconnects, as it does when the stream died while the phone slept. */
  var asleep = false, sleeping = null;
  document.addEventListener('visibilitychange', function () {
    if (sleeping) clearTimeout(sleeping);
    sleeping = null;
    if (document.hidden) {
      sleeping = setTimeout(function () {
        if (!source) return;
        asleep = true;
        source.close();
        source = null;
        hellos++;
      }, 30000);
    } else if (asleep || (source && Date.now() - lastHeard > 12000)) {
      asleep = false;
      lastHeard = Date.now();
      connect();
    }
  });

  /* The line under the tabs: the connection first, then practice and the lock. `body.offline` while the computer can't be
     reached (presses are refused with a toast). */
  function banner() {
    var box = $('banner'), text = '', cls = '';
    if (!source || source.readyState !== 1) {
      text = connection === 'offline' ? REASONS.offline : t('Reconnecting…');
      cls = connection === 'offline' ? 'offline' : 'reconnecting';
    } else if (locked()) {
      text = REASONS.locked;
      cls = 'locked';
    }
    if (state.stage && state.stage.practice && cls !== 'offline' && cls !== 'reconnecting') {
      text = t('PRACTICE · The audience sees nothing') + (text && ' · ' + text);
      cls = 'practice';
    }
    setText(box, text);
    box.className = cls;
    show(box, !!text);
    document.body.classList.toggle('locked', locked());
    document.body.classList.toggle('offline', connection === 'offline');
  }

  /* ---- sign-in ------------------------------------------------------------------------------- */

  var typed = '', waitTimer = null;

  /* Says `text` to a screen reader (the six boxes are only a picture): cleared first, so the same words twice are
     said twice. */
  function say(text) {
    var node = $('signin-say');
    node.textContent = '';
    setTimeout(function () { node.textContent = text; }, 50);
  }

  /* The keypad. `why`: '' (first visit), 'wrong', 'changed', 'blocked' (for `wait` s) or 'offline'. Blocked with a
     stored PIN (someone else at this address guessed), it signs in again by itself when the wait is over. */
  function keypad(why, wait) {
    if (source) source.close();
    source = null;
    hellos++;
    if (failing) clearTimeout(failing);
    failing = null;
    connection = 'connecting';
    document.body.classList.remove('offline');
    show($('app'), false);
    show($('signin'), true);
    typed = '';
    boxes();
    setText($('signin-title'), t('Type the PIN'));
    var hint = $('signin-hint');
    hint.className = why;
    if (waitTimer) clearInterval(waitTimer);
    waitTimer = null;
    if (why === 'blocked') {
      var until = Date.now() + (wait || 60) * 1000, stored = pin;
      var words = function (left) {
        return stored
          ? t('This phone has to wait %{seconds} s. Then it reconnects by itself.', { seconds: left })
          : t('Too many wrong PINs. Try again in %{seconds} s.', { seconds: left });
      };
      var tick = function () {
        var left = Math.ceil((until - Date.now()) / 1000);
        if (left <= 0) {
          clearInterval(waitTimer);
          waitTimer = null;
          return stored ? signIn(stored, true) : keypad('');
        }
        setText(hint, words(left));
      };
      tick();
      // Said once: a screen reader isn't read the countdown every second.
      say(hint.textContent);
      waitTimer = setInterval(tick, 1000);
    } else {
      setText(hint, {
        wrong: t('Wrong PIN. Find the right one in Settings → Remote on the computer.'),
        changed: t('The PIN has changed. Type the new one from Settings → Remote on the computer.'),
        offline: REASONS.offline
      }[why] || t('Find it in Settings → Remote on the computer.'));
      if (why) say(hint.textContent);
    }
    document.body.classList.toggle('waiting', !!waitTimer);
    if (why === 'wrong') {
      var row = $('boxes');
      row.classList.remove('shake');
      void row.offsetWidth; // restarts the shake
      row.classList.add('shake');
      if (navigator.vibrate) try { navigator.vibrate([30, 40, 30]); } catch (e) { /* none */ }
    }
  }

  /* A PIN that worked is refused: it was replaced (the computer may have restarted since, and forgotten the old
     one, so a plain "wrong" from it means the same). */
  function signedOut() {
    save(PIN_KEY, '');
    pin = '';
    keypad('changed');
  }

  function boxes() {
    var cells = $('boxes').children;
    for (var i = 0; i < cells.length; i++) {
      cells[i].textContent = typed.charAt(i);
      cells[i].className = i === typed.length ? 'at' : '';
    }
  }

  /* A digit typed or deleted: the boxes, and how many there are now for a screen reader. */
  function typedChanged() {
    boxes();
    if (typed.length < 6) say(t('%{count} of 6 digits', { count: typed.length }));
  }

  function digit(d) {
    if (waitTimer || typed.length >= 6) return;
    $('boxes').classList.remove('shake');
    typed += d;
    typedChanged();
    if (typed.length === 6) signIn(typed);
  }

  /* `stored`: the PIN this phone kept, tried again after a wait. Refused, it has changed; the computer out of
     reach, the tabs open and keep trying as after any outage. */
  function signIn(candidate, stored) {
    setText($('signin-hint'), t('Signing in…'));
    say(t('Signing in…'));
    pin = candidate;
    post({ cmd: 'hello' }, function (status, answer) {
      if (status === 200) {
        save(PIN_KEY, pin);
        return openApp();
      }
      if (stored) {
        if (status === 401) return signedOut();
        return status === 429 ? keypad('blocked', answer.wait) : openApp();
      }
      pin = '';
      if (status === 429) return keypad('blocked', answer.wait);
      keypad(status === 401 ? 'wrong' : 'offline');
    });
  }

  function buildKeypad() {
    var pad = $('keypad');
    '123456789 0<'.split('').forEach(function (key) {
      var button = el('button', key === ' ' ? 'key blank' : 'key');
      button.type = 'button';
      if (key === '<') {
        button.textContent = '⌫';
        button.setAttribute('aria-label', t('Delete'));
        press(button, function () {
          typed = typed.slice(0, -1);
          typedChanged();
        });
      } else if (key === ' ') {
        button.disabled = true;
        button.setAttribute('aria-hidden', 'true');
      } else {
        button.textContent = key;
        press(button, function () { digit(key); });
      }
      pad.appendChild(button);
    });
    document.addEventListener('keydown', function (e) {
      if ($('signin').hasAttribute('hidden')) return;
      if (/^[0-9]$/.test(e.key)) digit(e.key);
      else if (e.key === 'Backspace') {
        typed = typed.slice(0, -1);
        typedChanged();
      }
    });
  }

  /* ---- tabs ---------------------------------------------------------------------------------- */

  var built = false;
  function openApp() {
    show($('signin'), false);
    show($('app'), true);
    document.body.classList.remove('waiting');
    if (!built) {
      built = true;
      tabs.forEach(function (tab) {
        var button = el('button', 'tab', tab.label);
        button.type = 'button';
        button.setAttribute('role', 'tab');
        button.id = 'tab-' + tab.id;
        tap(button, function () { select(tab.id); });
        $('tabs').appendChild(button);
        var pane = el('section', 'pane');
        pane.id = 'pane-' + tab.id;
        pane.setAttribute('role', 'tabpanel');
        show(pane, false);
        $('panes').appendChild(pane);
        panes[tab.id] = pane;
        tab.build(pane);
      });
      select(load(TAB_KEY) || (tabs[0] && tabs[0].id));
    }
    connection = 'connecting';
    connect();
    banner();
  }

  function select(id) {
    var tab = tabs.filter(function (tab) { return tab.id === id; })[0] || tabs[0];
    if (!tab) return;
    current = tab.id;
    save(TAB_KEY, current);
    tabs.forEach(function (other) {
      var on = other.id === current;
      $('tab-' + other.id).setAttribute('aria-selected', on ? 'true' : 'false');
      show(panes[other.id], on);
    });
    if (tab.show) tab.show();
  }

  /* ---- the page itself ----------------------------------------------------------------------- */

  var reloading = false;
  /* The app was updated or its language changed: load the page it serves now (at most every 5 s). */
  function follow(stage) {
    if ((stage.v !== config.v || stage.lang !== config.lang) && !reloading) {
      reloading = true;
      setTimeout(function () { location.reload(); }, Math.max(0, 5000 - (Date.now() - loadedAt)));
    }
  }

  window.Remote = {
    t: t,
    now: function () { return Date.now() + offset; },
    el: el,
    show: show,
    setText: setText,
    /* Registers a tab: {id, label (its word, already translated), build(pane) once, show() when it is opened}. Tabs show in the order
       their scripts are joined to this one (`http::FILES`). */
    tab: function (tab) { tabs.push(tab); },
    /* Calls fn(data) for each `name` event, and at once with the newest one already here. */
    on: function (name, fn) {
      if (!listeners[name]) {
        listeners[name] = [];
        if (source) listen(name);
      }
      listeners[name].push(fn);
      if (state[name]) fn(state[name]);
    },
    /* The newest data of each event, by name. */
    state: state,
    send: send,
    toast: toast,
    press: press,
    tap: tap,
    locked: locked
  };

  Remote.on('stage', follow);
  Remote.on('live', banner);
  Remote.on('stage', banner);

  document.addEventListener('DOMContentLoaded', function () {
    buildKeypad();
    var go = function (id, command) {
      var button = $(id);
      button.textContent = id === 'next' ? t('Next') : t('Previous');
      button.setAttribute('data-shows', '');
      press(button, function () { send({ cmd: command }); });
    };
    go('previous', 'previous');
    go('next', 'next');
    // The QR code's address carries the PIN: kept, then taken out of the address bar. The browser's history may
    // still keep the address it was opened at; New PIN on the computer makes such a link useless.
    var scanned = /^\/remote\/(\d{6})\/?$/i.exec(location.pathname);
    if (history.replaceState && scanned) history.replaceState(null, '', '/remote');
    pin = scanned ? scanned[1] : load(PIN_KEY);
    if (pin) openApp();
    else keypad('');
  });
})();

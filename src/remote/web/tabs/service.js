/* The Service tab: the open service's numbered list with the loaded item marked; tap an item to load it (cued,
   never shown), Previous item and Next item, and under Change order the up and down arrows and Remove, with Undo.
   Draws the `service` event. Every change carries the list's `version`: one made on a list that has changed since
   is refused, and the phone shows the new list. */
(function () {
  'use strict';
  var R = window.Remote, t = R.t, el = R.el;
  var nodes = {}, service = null, editing = false;

  R.tab({ id: 'service', label: t('Service'), build: build, show: scrollToLoaded });

  function build(pane) {
    var head = el('div', 'service-head');
    head.appendChild(nodes.name = el('h2', 'service-name'));
    nodes.edit = el('button', 'small', t('Change order'));
    nodes.edit.type = 'button';
    R.tap(nodes.edit, function () {
      editing = !editing;
      nodes.edit.textContent = editing ? t('Done') : t('Change order');
      nodes.edit.classList.toggle('on', editing);
      if (service) draw(service);
    });
    head.appendChild(nodes.edit);
    pane.appendChild(head);

    var steps = el('div', 'item-steps');
    [['previous_item', t('Previous item')], ['next_item', t('Next item')]].forEach(function (step) {
      var node = el('button', 'control', step[1]);
      node.type = 'button';
      R.press(node, function () { R.send({ cmd: step[0] }); });
      steps.appendChild(node);
    });
    pane.appendChild(steps);

    nodes.list = el('div', 'items scroll');
    nodes.list.setAttribute('role', 'list');
    pane.appendChild(nodes.list);
    R.on('service', draw);
  }

  function small(word, symbol, fn, disabled) {
    var node = el('button', 'icon', symbol);
    node.type = 'button';
    node.setAttribute('aria-label', word);
    node.disabled = disabled;
    R.tap(node, fn);
    return node;
  }

  function draw(next) {
    var first = !service;
    service = next;
    R.setText(nodes.name, next.name);
    R.show(nodes.edit, next.rows.length > 1);
    var list = nodes.list;
    while (list.lastChild) list.removeChild(list.lastChild);
    if (!next.rows.length) {
      list.appendChild(el('p', 'empty', next.name ? t('This service has no items yet.') : t('No service is open on the computer.')));
    }
    next.rows.forEach(function (row, ix) {
      var header = row.number === null;
      var node = el(header || editing ? 'div' : 'button', header ? 'divider' : 'item');
      if (!header) {
        node.appendChild(el('span', 'number', String(row.number)));
        var names = el('span', 'names');
        names.appendChild(el('span', 'title', row.title));
        names.appendChild(el('span', 'detail', row.detail));
        node.appendChild(names);
        if (row.id === next.loaded) {
          node.classList.add('loaded');
          node.setAttribute('aria-current', 'true');
          // Under Change order the frame alone marks it: the arrows need the room.
          if (!editing) node.appendChild(el('span', 'tag', t('LOADED')));
        }
        if (!row.available) node.classList.add('unavailable');
      } else {
        node.appendChild(el('span', 'title', row.title));
      }
      if (editing) {
        var tools = el('span', 'tools');
        tools.appendChild(small(t('Move up'), '↑', function () { change('move', row, -1); }, ix === 0));
        tools.appendChild(small(t('Move down'), '↓', function () { change('move', row, 1); }, ix === next.rows.length - 1));
        tools.appendChild(small(t('Remove'), '×', function () { change('remove', row); }, false));
        node.appendChild(tools);
      } else if (!header) {
        node.type = 'button';
        R.tap(node, function () { R.send({ cmd: 'load', id: row.id, version: service.version }); });
      }
      // A list item holding the row, so a screen reader hears both the list and the button.
      var item = el('div');
      item.setAttribute('role', 'listitem');
      item.appendChild(node);
      list.appendChild(item);
    });
    if (first) scrollToLoaded();
  }

  function change(cmd, row, by) {
    var body = { cmd: cmd, id: row.id, version: service.version };
    if (cmd === 'move') body.by = by;
    R.send(body, function (answer) {
      if (cmd !== 'remove' || !answer.ok) return;
      var removal = answer.data.removal;
      R.toast(t('Removed "%{name}"', { name: row.title }), t('Undo'), function () {
        R.send({ cmd: 'undo', removal: removal });
      }, 6000);
    });
  }

  function scrollToLoaded() {
    var row = nodes.list && nodes.list.querySelector('.loaded');
    if (row && row.scrollIntoView) row.scrollIntoView({ block: 'center' });
  }
})();

/* The chooser: the Stage screen choice has the focus first; a TV remote's arrows move it, OK opens it. ES5 only. */
(function () {
  'use strict';
  var choices = document.querySelectorAll('.choice');
  function at() {
    for (var i = 0; i < choices.length; i++) if (choices[i] === document.activeElement) return i;
    return -1;
  }
  document.addEventListener('keydown', function (e) {
    var key = e.key || e.keyCode, by = 0;
    if (key === 'ArrowDown' || key === 'ArrowRight' || key === 'Down' || key === 'Right' || key === 40 || key === 39) by = 1;
    if (key === 'ArrowUp' || key === 'ArrowLeft' || key === 'Up' || key === 'Left' || key === 38 || key === 37) by = -1;
    if (!by) return;
    e.preventDefault();
    var next = Math.min(choices.length - 1, Math.max(0, at() + by));
    choices[next].focus();
  });
  if (at() < 0) choices[0].focus();
})();

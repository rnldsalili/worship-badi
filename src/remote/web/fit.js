/* Joined in front of the stage and words scripts. Needs the classes nowrap, wrap and breaking. `long` is a theme's
   `LongLines`, with the sizes of `fit_font` in output.rs. */
window.fitText = function (text, w, h, max, long) {
  'use strict';
  text.className = 'text nowrap';
  text.style.width = '';
  text.style.fontSize = '100px';
  var unwrapped = Math.min(max, w * 100 / Math.max(1, text.offsetWidth), h * 100 / Math.max(1, text.offsetHeight));
  var least = long === 'Big' ? max : h / (long === 'OneRow' ? 21 : 14);
  if (unwrapped >= Math.min(max, least)) {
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
};

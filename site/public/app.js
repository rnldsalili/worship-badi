// Slide demo: the live verse on the hymn sheet and, under the tracing paper, the one that goes up next.
const VERSES = [
  'Amazing grace, how sweet the sound,\nThat saved a wretch like me!\nI once was lost, but now am found,\nWas blind, but now I see.',
  "'Twas grace that taught my heart to fear,\nAnd grace my fears relieved;\nHow precious did that grace appear\nThe hour I first believed!",
  "Through many dangers, toils and snares,\nI have already come;\n'Tis grace hath brought me safe thus far,\nAnd grace will lead me home.",
  'The Lord has promised good to me,\nHis word my hope secures;\nHe will my shield and portion be\nAs long as life endures.',
  "When we've been there ten thousand years,\nBright shining as the sun,\nWe've no less days to sing God's praise\nThan when we first begun.",
];
const demo = document.getElementById('demo');
const live = document.getElementById('live');
const next = document.getElementById('next');
const cover = next.parentElement;
const count = document.getElementById('count');
const prev = document.getElementById('prev');
const step = document.getElementById('step');
let at = 0;

function show(to) {
  if (to < 0 || to >= VERSES.length || to === at) return;
  at = to;
  live.textContent = VERSES[at];
  next.textContent = VERSES[at + 1] ?? 'Nothing next';
  cover.classList.toggle('empty', at + 1 === VERSES.length);
  count.textContent = `${at + 1} / ${VERSES.length}`;
  // A disabled button drops focus to the page, and the arrow keys would stop working: hand it to the sheet.
  const held = document.activeElement;
  prev.disabled = at === 0;
  step.disabled = at === VERSES.length - 1;
  if (held?.disabled) demo.focus();
  for (const piece of [live, next, cover]) {
    piece.classList.remove('put');
    void piece.offsetWidth; // restart the animation
    piece.classList.add('put');
  }
}

prev.addEventListener('click', () => show(at - 1));
step.addEventListener('click', () => show(at + 1));
// The arrow keys work on the sheet and on its two buttons.
demo.closest('section').addEventListener('keydown', (e) => {
  const move = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!move) return;
  e.preventDefault();
  show(at + move);
});

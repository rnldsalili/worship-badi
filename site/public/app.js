// Cut-felt headings: each letter becomes its own piece, set a hair off true.
// The heading keeps its full text for screen readers; without this script it is plain text.
const TILT = [-1.2, 0.8, 0, 1.4, -0.6, 0.5, -1, 0, 1, -0.4, 0.7, -0.9];
let piece = 0;

function cutWords(node, into) {
  for (const child of [...node.childNodes]) {
    if (child.nodeType === Node.TEXT_NODE) {
      for (const part of child.textContent.split(/(\s+)/)) {
        if (!part) continue;
        if (/^\s+$/.test(part)) { into.append(' '); continue; }
        const word = document.createElement('span');
        word.className = 'w';
        for (const ch of part) {
          const i = document.createElement('i');
          i.textContent = ch;
          i.style.setProperty('--r', `${TILT[piece % TILT.length]}deg`);
          i.style.setProperty('--n', piece++);
          word.append(i);
        }
        into.append(word);
      }
    } else {
      const copy = child.cloneNode(false);
      cutWords(child, copy);
      into.append(copy);
    }
  }
}

for (const heading of document.querySelectorAll('[data-cut]')) {
  const spoken = document.createElement('span');
  spoken.className = 'sr-only';
  spoken.textContent = heading.textContent.replace(/\s+/g, ' ').trim();
  const shown = document.createElement('span');
  shown.setAttribute('aria-hidden', 'true');
  piece = 0;
  cutWords(heading, shown);
  heading.replaceChildren(spoken, shown);
}
document.querySelector('h1')?.classList.add('lay');

// Slide demo: the live slide and the one that goes up next, stepped like the app.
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
const count = document.getElementById('count');
const prev = document.getElementById('prev');
const step = document.getElementById('step');
let at = 0;

function show(to) {
  if (to < 0 || to >= VERSES.length || to === at) return;
  at = to;
  live.textContent = VERSES[at];
  next.textContent = VERSES[at + 1] ?? 'Nothing next';
  next.parentElement.classList.toggle('empty', at + 1 === VERSES.length);
  count.textContent = `${at + 1} / ${VERSES.length}`;
  prev.disabled = at === 0;
  step.disabled = at === VERSES.length - 1;
  for (const p of [live, next]) {
    p.classList.remove('put');
    void p.offsetWidth; // restart the animation
    p.classList.add('put');
  }
}

prev.addEventListener('click', () => show(at - 1));
step.addEventListener('click', () => show(at + 1));
demo.addEventListener('keydown', (e) => {
  const move = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
  if (!move) return;
  e.preventDefault();
  show(at + move);
});

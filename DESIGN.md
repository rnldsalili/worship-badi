---
name: Worship Badi website
description: The app's own look on a page. Dusk at the top, night at the end, straight screenshots between. For site/, not for the desktop app.
colors:
  # light / dark
  ground: "#faf7fb / #1b1924"
  panel: "#ffffff / #282633"
  ink: "#1c1430 / #eeedf3"
  quiet: "#574f69 / #bab6c8"
  line: "#e2dbe8 / #373444"
  muted: "#c5bcd2 / #5d586e"
  primary: "#1c1430 / #dedbea"
  primary-ink: "#ffffff / #25222f"
  live: "#c01f1f / #ff6b62"
  live-tag: "#d92a2a / #c9403b"
  # the same in both
  sky: "#14162f"
  hills: "#110d23"
typography:
  h1: { fontFamily: Manrope, fontWeight: 700, fontSize: "clamp(2.25rem, 1.1rem + 5vw, 5.25rem)", lineHeight: 1.06, letterSpacing: "-.035em" }
  h2: { fontFamily: Manrope, fontWeight: 700, fontSize: "clamp(2rem, 1.45rem + 2.3vw, 3.5rem)", lineHeight: 1.1, letterSpacing: "-.03em" }
  h3: { fontFamily: Manrope, fontWeight: 700, fontSize: "clamp(1.375rem, 1.25rem + .5vw, 1.625rem)", lineHeight: 1.25, letterSpacing: "-.015em" }
  lede: { fontFamily: Atkinson Hyperlegible Next, fontSize: "clamp(1.1875rem, 1.1rem + .4vw, 1.4375rem)", lineHeight: 1.45 }
  body: { fontFamily: Atkinson Hyperlegible Next, fontSize: "clamp(1.125rem, 1.08rem + .2vw, 1.25rem)", lineHeight: 1.5 }
  label: { fontFamily: Manrope, fontWeight: 600, fontSize: "1rem to 1.125rem" }
---

# Design

The website looks like the app, because the app is what we show. A visitor should feel what an operator feels: one calm window, nothing jumping, the next thing already in place.

The page is an evening. It opens at dusk, with the app's own Dusk picture behind the window. The middle is plain ground, light or dark as the visitor's system asks. The room goes dark for the live demo. It ends at night, with the app's Night picture under the footer.

## Colour

Tokens are on `:root` in `site/public/index.html` and come from the app's palette (`src/look/palette.rs`). Use the tokens, not values.

- **Red is only what the room sees**, as in the app: a LIVE mark, the outline of a live slide. Never a heading, a link or a button.
- The main button is the app's *Next* button: dark on light, pale lavender on dark. There is no accent colour beside it.
- Violet and pink belong to the logo, and to the phone remote where the app really has them.
- `.dusk` makes a block dark for everyone by setting the tokens again. It is for the header, the opening, the demo and the end.
- `--muted` is for the bars of other apps in a chart, never for text.

## Type

- **Manrope**, the app's interface font, for headings, buttons, links in the header, keys and numbers. Two weights: 600 and 700.
- **Atkinson Hyperlegible Next** for everything one reads.
- The drawn screens in the demo use the system's font, as the app's outputs and web pages do.
- Text stays under 36em wide. Nothing is smaller than 15px, except inside a screenshot or a drawn screen.

## Parts

- **Page width** (`.wrap`): 88rem with `--pad` at the sides. Every heading starts on the same left edge.
- **Buttons** (`.btn`): pills, 56px high, 44px for `.small`.
- **Screenshots** (`.shot`): straight, whole, large, with one soft shadow. `.window` and `.dialog` give them the corners the real ones have, `.slide` small ones.
- **Clips** (`.clip`): silent, real time, with a lazily loaded picture under the video and a Pause button below it, so nothing covers the app. They play only in view, and don't start by themselves with reduced motion.
- **Live demo** (`.booth`): four screens and the app's own three controls. On a phone the controls stay at the bottom while the screens scroll.
- **Bars** (`.sizes`): true proportions from zero, a number at the end of each, source and date below.
- **Opening** (`.open`) of the other pages: the page's name, one sentence and a button over the home page's hills. Shorter on the features page, where people come to search.
- **Steps** (`.steps`): numbered, each starting with what to do in bold.
- **Drawings of a system's own windows** (`.drawn`, on the download page): only the words and the button to click, in our colours, with an ink outline where to click. They say they are drawings.
- **Tables**: hairlines, no stripes. On a phone the rows become blocks, and nothing scrolls sideways.
- **Header and footer** are the same on every page. `site/features.py` copies them, and the rules it names in `SHARED`.

## Layout

- One idea to a section, one heading that says it. The headings and pictures alone must tell the story.
- Lots of room between sections (`--gap`), little inside one.
- Vary the arrangement: a wide picture, text beside a clip, a tall panel. Two sections in a row don't share one. Columns end together: match the heights of pictures side by side.
- On a phone, show the part of the window the text is about (`<name>-phone`), not the whole window made tiny.

## Motion

Things move only to say something about the product, once, and calmly. Headings and text never start hidden, faded or out of place, and nothing moves with reduced motion.

- **Arrival:** the sky brightens and the window rises.
- **On the way down:** pictures settle into place with the scroll (CSS scroll timelines; browsers without them show the picture in place).
- **Installer sizes:** every bar grows at the same speed, so the smallest is there first, with its figure at its end.
- **The demo:** slides fade into each other as in the app, a ring marks all four screens at the same moment, and Next presses itself once when the demo is first seen.
- **Between pages:** the header stays and the page fades. The video opens and closes with a short fade.

## Do

- Show the real app, with public domain songs and Bible text.
- Vary the songs, themes and backgrounds.
- Check 360 to 1920px, light and dark, and with the keyboard.

## Don't

- Marker or handwritten fonts, tape, tilted boxes, or anything else from the old overhead projector.
- Gradient text, glows, glass, icons in a grid of equal cards, small capitals above headings.
- A picture of the same slide twice.
- A drawing where a screenshot would do. The demo is drawn, and says so.

---
name: Worship Badi website
description: A felt banner sewn for the sanctuary wall. The look of the landing page in site/, not of the desktop app.
colors:
  wall: "#c7d0d4"
  felt: "#2d2168"
  felt-dim: "#3a2f7a"
  night: "#0d0a1f"
  ink: "#1d1548"
  white: "#ffffff"
  white-felt: "#f1eff7"
  pink: "#ff6fae"
  pink-ink: "#2d0a22"
  gold: "#f2b233"
  violet: "#7b5cff"
  soft: "#e4e0f7"
  dim: "#c3bce8"
typography:
  display:
    fontFamily: "M PLUS Rounded 1c, Arial Rounded MT Bold, ui-rounded, sans-serif"
    fontSize: "clamp(2.75rem, 12cqi, 7.75rem)"
    fontWeight: 900
    lineHeight: 1
    letterSpacing: "-0.01em"
  headline:
    fontFamily: "M PLUS Rounded 1c, Arial Rounded MT Bold, ui-rounded, sans-serif"
    fontSize: "clamp(2rem, 5.6cqi, 3.75rem)"
    fontWeight: 900
    lineHeight: 1.04
    letterSpacing: "0.01em"
  title:
    fontFamily: "M PLUS Rounded 1c, Arial Rounded MT Bold, ui-rounded, sans-serif"
    fontSize: "1.6rem"
    fontWeight: 900
    lineHeight: 1.1
  body:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "1.125rem"
    fontWeight: 400
    lineHeight: 1.6
  lede:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "clamp(1.125rem, 1.9cqi, 1.3rem)"
    fontWeight: 400
    lineHeight: 1.6
  label:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "1.0625rem"
    fontWeight: 700
    lineHeight: 1.2
  fine:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "0.95rem"
    fontWeight: 400
    lineHeight: 1.6
  tag:
    fontFamily: "M PLUS Rounded 1c, Arial Rounded MT Bold, ui-rounded, sans-serif"
    fontSize: "max(0.75rem, 2.6cqi)"
    fontWeight: 900
    lineHeight: 1.3
    letterSpacing: "0.06em"
  code:
    fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "0.9em"
    fontWeight: 400
rounded:
  xs: "4px"
  sm: "6px"
  md: "8px"
  patch: "10px"
  patch-big: "12px"
spacing:
  pad: "clamp(1.25rem, 5vw, 4rem)"
  block: "2rem"
  gutter: "2.75rem"
  section: "clamp(4.5rem, 11cqi, 8.5rem)"
components:
  patch:
    backgroundColor: "{colors.white-felt}"
    textColor: "{colors.felt}"
    typography: "{typography.label}"
    rounded: "{rounded.patch}"
    padding: "0.75rem 1.5rem"
    height: "48px"
  patch-small:
    backgroundColor: "{colors.white-felt}"
    textColor: "{colors.felt}"
    rounded: "{rounded.md}"
    padding: "0.5rem 0.85rem"
    height: "44px"
  patch-big:
    backgroundColor: "{colors.white-felt}"
    textColor: "{colors.felt}"
    rounded: "{rounded.patch-big}"
    padding: "1.1rem 2rem"
    height: "64px"
  patch-disabled:
    backgroundColor: "#a79fd6"
    textColor: "#3d3285"
  screen-live:
    backgroundColor: "{colors.night}"
    textColor: "{colors.white}"
    rounded: "{rounded.xs}"
  screen-next:
    backgroundColor: "#1a1440"
    textColor: "#d5cff3"
    rounded: "{rounded.xs}"
  tag:
    backgroundColor: "{colors.felt-dim}"
    textColor: "{colors.soft}"
    typography: "{typography.tag}"
    rounded: "{rounded.xs}"
    padding: "0.2em 0.6em"
  tag-live:
    backgroundColor: "{colors.pink}"
    textColor: "{colors.pink-ink}"
  pinned:
    backgroundColor: "{colors.white-felt}"
    textColor: "{colors.ink}"
    typography: "{typography.fine}"
    rounded: "{rounded.md}"
    padding: "clamp(6px, 1cqi, 12px)"
  gold-field:
    backgroundColor: "{colors.gold}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sm}"
    padding: "clamp(2rem, 6cqi, 4rem) clamp(1.5rem, 5.5cqi, 3.75rem)"
  piece-said:
    backgroundColor: "{colors.white-felt}"
    textColor: "{colors.ink}"
    padding: "0.85rem 1.25rem"
  piece-ref:
    backgroundColor: "{colors.gold}"
    textColor: "{colors.felt}"
    rounded: "{rounded.sm}"
    padding: "0.85rem 1.25rem"
---

# Design System: Worship Badi website

> **Scope.** This file records the landing page in `site/public/` and nothing else. The desktop app (Rust and GPUI, under `src/`) has its own look and is not covered here. Do not apply the felt look to the app. Every value below was read from the shipped `style.css`, `index.html` and `app.js`.

## Overview

**Creative North Star: "The Felt Banner"**

The page is one length of indigo wool felt. It hangs from a wooden dowel on a pale painted wall and runs the whole height of the page. Everything on it is a piece of cut felt laid on by hand: white, pink and gold letters, white patches, a gold field, a gold fringe at the bottom. A volunteer sewed it for the room, and it shows.

Nothing on the cloth is glossy. Colours are flat. Each piece casts a short soft shadow straight down, as if lit from above. Lines are dashed because they are stitches. The only dark, flat surfaces are the two slide screens in the demo, because they stand for a projector and not for felt.

The world refuses the dark, stage-lit product page with a glowing screenshot. The real screenshots are pinned to the cloth on white backing, square and plain, with one caption line each.

**Key Characteristics:**
- One banner, one wall. The felt never ends in a card or a second panel.
- Cut letters: heavy rounded capitals, each one tilted a hair off true.
- White felt with a violet running stitch means you can press it.
- Flat colour, felt nap, and a soft drop straight down under every piece.
- Body copy is plain, large and readable (1.125rem on a 1.6 line).

## Colors

A deep indigo cloth on a cool grey wall, with three bright felts (white, pink, gold) and violet thread.

### Primary
- **Indigo Wool Felt** (`felt`, #2d2168): the banner itself. Also the text colour on white patches and on gold. It is the browser theme colour.
- **White Felt** (`white-felt`, #f1eff7): patches, the backing of pinned screenshots, the spoken-words piece. Pure `white` (#ffffff) is for cut letters, links and slide text.

### Secondary
- **Marigold Felt** (`gold`, #f2b233): the second voice. One headline word, third-level headings, list terms, step numerals, the stitched arrow, the hem (10px), the fringe, the privacy field and the focus ring. 7.32:1 on the indigo.
- **Carnation Felt** (`pink`, #ff6fae): the live colour. One headline word, the Live screen's stitch and tag, the first bar of the mark, and text selection. 5.32:1 on the indigo. Text on pink is `pink-ink` (#2d0a22).

### Tertiary
- **Violet Thread** (`violet`, #7b5cff): the running stitch on white patches, and the last bar of the mark. It is thread, not text.

### Neutral
- **Painted Wall** (`wall`, #c7d0d4): the page background outside the banner. Nothing is set on it.
- **Soft Lilac** (`soft`, #e4e0f7): body text on the indigo (10.66:1).
- **Dim Lilac** (`dim`, #c3bce8): fine print, the slide counter, footer (7.64:1).
- **Ink** (`ink`, #1d1548): body text on white felt and on gold (14.71:1 and 8.93:1).
- **Night** (`night`, #0d0a1f): the live slide screen.
- **Dim Felt** (`felt-dim`, #3a2f7a): the resting tag on a slide screen.

### Named Rules
**The Thread Rule.** Violet is thread. It stitches white patches and colours one bar of the mark. It is never text on the indigo, where it reaches only 3.15:1.

**The Live Pink Rule.** Pink marks what is live. Outside the demo it appears once in the headline and once in the mark. It is never a control colour and never body text.

**The Nap Rule.** Every felt surface carries the same noise texture (`img/felt.svg`, blended `soft-light` over the flat colour). Slide screens are not felt and carry none.

## Typography

**Display Font:** M PLUS Rounded 1c, weight 900 only, with Arial Rounded MT Bold and `ui-rounded` as fallbacks. It is the cut felt: thick, round, and set in capitals.
**Body Font:** Atkinson Hyperlegible Next (variable, 200 to 800), with `system-ui` as fallback. It is the written word: plain and easy to read for any age.
**Mono:** the system monospace stack at 0.9em, only inside `code` and `kbd` chips.

Both web fonts are self-hosted in `fonts/`. The page loads nothing from anyone else.

### Hierarchy
- **Display** (900, clamp(2.75rem, 12cqi, 7.75rem), line-height 1, tracking -0.01em, uppercase): the one `h1`. Lines are broken by hand with `.line` spans.
- **Headline** (900, clamp(2rem, 5.6cqi, 3.75rem), line-height 1.04, tracking 0.01em, uppercase, balanced wrap): each section's `h2`.
- **Title** (900, 1.6rem, line-height 1.1, uppercase, gold): `h3`. Not tilted.
- **Body** (400, 1.125rem, line-height 1.6, measure 62ch): all running text. The lede grows to 1.3rem with a 34em measure.
- **Label** (700, 1.0625rem, line-height 1.2, sentence case): patch labels, in the body face. The big patch alone uses the display face at clamp(1.25rem, 2.3cqi, 1.5rem), in mixed case.
- **Fine** (400, 0.95rem): fine print, captions, the counter. The footer is 1rem.
- **Tag** (900, max(0.75rem, 2.6cqi), tracking 0.06em, uppercase): the Live and Next tags on the slide screens.
- **Numeral** (900, 4rem, line-height 0.9, gold): the install step numbers.

### Named Rules
**The Cut and Written Rule.** There are two hands. Cut letters are M PLUS Rounded 1c at 900. Written words are Atkinson Hyperlegible Next in sentence case. Body copy is never uppercase, and the display face is never used below weight 900.

**The Off True Rule.** `h1` and `h2` letters are each rotated by a value from a fixed cycle of twelve, between -1.2 and 1.4 degrees. The script (`app.js`, `data-cut`) does the cutting and keeps the full heading text for screen readers. Without the script the heading is plain straight text. Nothing smaller than `h2` is tilted.

## Layout

The page is a single centred column: the banner. It is `calc(100% - 1.75rem)` wide up to 1160px. The dowel above it is 22px tall and up to 1260px wide, so it overhangs the cloth by 50px a side on wide screens. The body leaves 7.5rem under the banner for the fringe (54px tall, hung 64px below the hem).

The banner is a size container. Type and spacing scale with its width in `cqi`, not with the viewport. Its side padding is `pad` (clamp(1.25rem, 5vw, 4rem)). A dashed white stitch (3px, 28% white) runs inside the edge at clamp(8px, 1.2vw, 14px).

Sections are separated by `section` (clamp(4.5rem, 11cqi, 8.5rem)) of bare cloth. There are no divider lines and no section backgrounds, except the one gold field. Grids are two or three equal columns with a 2.75rem to 3.5rem column gap and about 2rem between rows. The three feature columns use subgrid so headings, text and screenshots line up.

Breakpoints are container widths of the banner:
- **860px and below:** every grid becomes one column. Centred pieces align left.
- **560px to 860px:** the dense list goes to two columns. Each feature sets its screenshot beside its text.
- **420px and below:** nav patches tighten and the mark shrinks to 20cqi.

Touch targets are at least 44px high (small patch) and 48px by default.

## Elevation & Depth

Depth is felt on felt. Every piece sits a few millimetres above the cloth and casts a short, soft, dark shadow straight down. There is no horizontal offset anywhere, no coloured shadow and no glow.

**Shadow Vocabulary**
- **Lift** (`--lift`: `0 2px 2px rgba(0,0,0,.26), 0 9px 16px rgba(0,0,0,.27)`): patches, slide screens, pinned screenshots, the gold field, the said and ref pieces.
- **Lift, raised** (`0 3px 3px rgba(0,0,0,.26), 0 14px 22px rgba(0,0,0,.31)`): a patch on hover, with a 2px rise.
- **Lift, pressed** (`0 1px 2px rgba(0,0,0,.34)`): a patch while pressed, 1px down.
- **Cut letter** (`text-shadow: 0 .025em .012em rgba(0,0,0,.3), 0 .06em .09em rgba(0,0,0,.31)`): all cut type. On gold the second layer is lighter (`.2`).
- **Mark** (`drop-shadow(0 3px 1px rgba(0,0,0,.22)) drop-shadow(0 8px 9px rgba(0,0,0,.27))`): the five sewn bars.
- **Hanging** (`0 16px 28px rgba(0,0,0,.22)` on the banner, `0 6px 10px rgba(0,0,0,.22)` on the dowel): the banner on the wall.

### Named Rules
**The Light From Above Rule.** Every shadow has an x offset of 0 and is black at 20% to 34%. A piece that is disabled lies flat: no shadow.

**The Laid Down Rule.** Motion is a piece being laid on the cloth. Headline letters settle from slightly large and slightly high (0.55s, 16ms apart). Slide text settles 5px (0.32s). Patches rise 2px on hover. All of it uses one ease, `cubic-bezier(.16, 1, .3, 1)`, and all of it sits behind `prefers-reduced-motion: no-preference`. Nothing travels across the cloth and nothing loops.

## Shapes

Corners are small and soft, like scissor-cut felt: 4px for chips, tags and screens, 6px for the gold field and the reference piece, 8px for pinned screenshots and small patches, 10px for patches, 12px for the big patch. The dowel is a full round (11px on a 22px bar). The bars of the mark are full rounds too.

Two shapes carry meaning. The spoken-words piece is a speech bubble (20px corners with one 5px corner at the bottom left). The fringe is fourteen strands of two lengths and two golds, repeated every 132px.

Lines are stitches, so they are dashed: 3px on the banner, the gold field and the slide screens, 2px on a patch (1.5px small, 3px big), always inset from the edge of the piece. The one solid line on the page is the 10px gold hem at the bottom of the banner.

## Components

### Patches (buttons and nav links)
White felt sewn on with violet thread. Every button and every nav link is a patch.
- **Shape:** 10px corners, 48px minimum height, padding 0.75rem 1.5rem. A violet dashed stitch (2px) sits 5px inside the edge with 6px corners.
- **Colour:** white felt with nap, indigo label in the body face at 700.
- **Small:** 44px, padding 0.5rem 0.85rem, 0.95rem label, 8px corners, 1.5px stitch at 4px. Used for the four nav links and Previous.
- **Big:** 64px, padding 1.1rem 2rem, 12px corners, 3px stitch at 7px, label in the display face. Used only for Download for Mac, once in the hero and once at the end.
- **Hover:** rises 2px with the raised shadow. **Active:** drops 1px with the pressed shadow. Transitions are 0.2s.
- **Disabled:** faded felt (#a79fd6) with #3d3285 text, no shadow, no movement, `not-allowed` cursor.
- **Focus:** the global ring, 3px solid gold at 4px offset.

### Cut heading
An `h1` or `h2` with class `cut` and the `data-cut` attribute. White by default. Single words may be `pink` or `gold`. On the gold field the letters are indigo.

### Slide screens (signature component)
The demo shows what the room sees now and what goes up next, as the app does. Each screen is a flat 16:9 rectangle with 4px corners and the lift shadow. A dashed stitch frames it 9px outside the edge: 50% white at rest, pink when live.
- **Live:** `night` background, white text at 700, 4.15cqi of the screen's own width, centred.
- **Next:** #1a1440 background, #d5cff3 text. When nothing is next it reads NOTHING NEXT in the display face, dim.
- **Tag:** a small felt label at the top left. Dim felt and soft text at rest, pink with pink-ink when live.
- **Controls:** a small Previous patch, a default Next patch, and a tabular counter in dim. Arrow keys step the slides when the demo group has focus. The live text is an `aria-live="polite"` region.

### Pinned screenshot
A real screenshot on a white felt backing: padding clamp(6px, 1cqi, 12px), 8px corners, lift shadow, image corners 5px. One caption line below in ink at 0.95rem. No stitch, because it cannot be pressed. No tilt, glow or device frame.

### Gold field
One field of gold felt for the privacy promise. 6px corners, lift shadow, an indigo dashed stitch (3px, 50%) 10px inside. Heading and item titles in indigo cut type, body in ink. It appears once.

### Said and reference pieces
Two felt pieces joined by a gold dashed arrow, showing speech turning into a Bible reference. The said piece is a white speech bubble in ink at 700. The reference piece is gold with indigo cut capitals. Both are 1.3rem with the lift shadow. The caption says it is a drawing, not a screenshot.

### Dense list
A three-column `dl`. Terms are gold at 700 in the body face (1.125rem). Descriptions are soft at 1.0625rem. No icons, no cards.

### Code and key chips
`code` and `kbd`: system monospace at 0.9em, white on 13% white, 4px corners, padding 0.1em 0.38em, never wrapped.

### Links, focus and selection
Inline links are white with a 2px underline at 0.2em offset. The focus ring is 3px solid gold at 4px offset everywhere (12px on the demo group). Selection is pink with pink-ink text. The skip link is a white chip that drops in from the top on focus.

## Do's and Don'ts

### Do:
- **Do** keep this system on the website only. The app under `src/` has its own look.
- **Do** make every button and nav link a patch: white felt (#f1eff7), violet dashed stitch, indigo label.
- **Do** drop every shadow straight down (x offset 0), using `--lift` for a piece at rest.
- **Do** put the felt nap (`img/felt.svg`, `soft-light`) on every felt surface.
- **Do** size type and gaps in `cqi` against the banner, and switch layouts with container queries at 860px, 560px and 420px.
- **Do** keep body text at 1.125rem or larger on a 1.6 line, in soft lilac on indigo or ink on white and gold.
- **Do** show real screenshots pinned flat on white backing with one caption line, and label any drawing as a drawing.
- **Do** gate all motion behind `prefers-reduced-motion: no-preference` and use the one ease, `cubic-bezier(.16, 1, .3, 1)`.
- **Do** keep the gold focus ring (3px, 4px offset) on every focusable thing.

### Don't:
- **Don't** apply the felt look to the desktop app.
- **Don't** use violet (#7b5cff) for text on the indigo. It is thread.
- **Don't** use pink for controls or body text. Pink means live.
- **Don't** add glows, coloured shadows or sideways shadows.
- **Don't** fill a felt piece with a gradient. Felt is one flat colour. The wooden dowel is the only gradient on the page.
- **Don't** draw solid outlines or divider rules. Lines are dashed stitches. The gold hem is the one solid line.
- **Don't** set body copy in capitals or in the display face, and don't tilt anything smaller than an `h2`.
- **Don't** put a white stitched patch on something that cannot be pressed.
- **Don't** make pieces slide across the cloth, loop or pulse. A piece settles a few pixels and stops.
- **Don't** load fonts, scripts or images from another host.

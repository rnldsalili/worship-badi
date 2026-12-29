---
name: Worship Badi website
description: Acetate sheets on a lit overhead projector. The look of the landing page in site/, not of the desktop app.
colors:
  glass: "#fbf9f2"
  ink: "#1b1b1f"
  blue: "#1d3fb8"
  blue-press: "#17338f"
  red: "#d7332a"
  green: "#197a41"
  pencil: "#36457c"
  white: "#ffffff"
  gel-cyan: "#39b8f2"
  gel-yellow: "#ffd23f"
  gel-pink: "#ff6fae"
  violet: "#7b5cff"
  tape: "#e9d9a6"
  trace: "#f3eddd"
  paper-edge: "#b9ae90"
  shade: "#3b2f12"
  ring: "#8a7b55"
  disabled: "#5f6a94"
  disabled-edge: "#9aa3c4"
  screen: "#0a0a0a"
  bubble: "#fdfdfb"
typography:
  display:
    fontFamily: "Permanent Marker, Marker Felt, cursive"
    fontSize: "clamp(1.25rem, 7.4cqi, 3.75rem)"
    fontWeight: 400
    lineHeight: 1.08
  headline:
    fontFamily: "Permanent Marker, Marker Felt, cursive"
    fontSize: "clamp(2.125rem, 1.4rem + 1.9vw, 3.25rem)"
    fontWeight: 400
    lineHeight: 1.12
  headline-free:
    fontFamily: "Permanent Marker, Marker Felt, cursive"
    fontSize: "clamp(2.5rem, 1.3rem + 4.4vw, 5rem)"
    fontWeight: 400
    lineHeight: 1.05
  title:
    fontFamily: "Permanent Marker, Marker Felt, cursive"
    fontSize: "clamp(1.7rem, 1.5rem + .5vw, 2rem)"
    fontWeight: 400
    lineHeight: 1.1
  body:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "clamp(1.125rem, 1rem + .35vw, 1.25rem)"
    fontWeight: 400
    lineHeight: 1.55
  lede:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "clamp(1.1875rem, 1.05rem + .4vw, 1.375rem)"
    fontWeight: 400
    lineHeight: 1.45
  label:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "1.1875rem"
    fontWeight: 700
    lineHeight: 1.2
  note:
    fontFamily: "Kalam, Bradley Hand, cursive"
    fontSize: "clamp(1.19rem, 1.1rem + .25vw, 1.3125rem)"
    fontWeight: 400
    lineHeight: 1.25
  verse:
    fontFamily: "Kalam, Bradley Hand, cursive"
    fontSize: "5.6cqi"
    fontWeight: 700
    lineHeight: 1.42
  small:
    fontFamily: "Atkinson Hyperlegible Next, system-ui, sans-serif"
    fontSize: "1.0625rem"
    fontWeight: 400
    lineHeight: 1.5
  code:
    fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "0.9em"
    fontWeight: 400
rounded:
  paper: "2px"
  chip: "3px"
  xs: "4px"
  sm: "6px"
  md: "8px"
  sheet: "10px"
  bubble: "1.5rem"
spacing:
  pad: "clamp(1.375rem, 7.6vw, 6.875rem)"
  section: "clamp(5rem, 10vw, 8.5rem)"
  gutter: "3.75rem"
  page: "90rem"
components:
  button-primary:
    backgroundColor: "{colors.blue}"
    textColor: "{colors.white}"
    typography: "{typography.label}"
    rounded: "{rounded.sheet}"
    padding: "0.75rem 1.75rem"
    height: "3.375rem"
  button-primary-hover:
    backgroundColor: "{colors.blue-press}"
    textColor: "{colors.white}"
  button-big:
    backgroundColor: "{colors.blue}"
    textColor: "{colors.white}"
    rounded: "{rounded.sheet}"
    padding: "1rem 2.5rem"
    height: "4.25rem"
  button-ghost:
    textColor: "{colors.blue}"
    rounded: "{rounded.sheet}"
  button-disabled:
    textColor: "{colors.disabled}"
    rounded: "{rounded.sheet}"
  sheet:
    backgroundColor: "{colors.white}"
    textColor: "{colors.ink}"
    rounded: "{rounded.sheet}"
  tracing-paper:
    backgroundColor: "{colors.trace}"
    textColor: "{colors.pencil}"
    rounded: "{rounded.paper}"
  taped:
    backgroundColor: "{colors.screen}"
    rounded: "{rounded.sm}"
  gel-field:
    backgroundColor: "{colors.gel-yellow}"
    textColor: "{colors.ink}"
    rounded: "{rounded.md}"
  chip:
    backgroundColor: "{colors.gel-yellow}"
    textColor: "{colors.ink}"
    typography: "{typography.code}"
    rounded: "{rounded.chip}"
    padding: "0.1em 0.35em"
---

# Design System: Worship Badi website

> **Scope.** This file records the landing page in `site/public/`, and under *Features page* what differs there, and nothing else. The desktop app (Rust and GPUI, under `src/`) has its own look and is not covered here. Do not apply the projector look to the app. Every value below was read from the shipped `index.html` (its inline style and script were `style.css` and `app.js`). The link preview is drawn in `site/banner.html` with the same look.

## Overview

**Creative North Star: "The Overhead Projector"**

The page is the lit glass of an overhead projector, the machine that put hymn words on church walls before there were laptops. The glass is a warm white. Clear acetate sheets lie on it, each a degree or two off true. Headings are written on them in marker: blue, red and green. Smaller notes are in a quick hand. Squares of coloured gel lie across the corners and darken whatever is under them.

The demo is the old trick itself. The verse the room can see is on the acetate. The next verse is under a sheet of tracing paper, so only the person at the projector can read it. Press Next and the paper moves down.

The world refuses the dark, stage-lit product page with a glowing screenshot. The real screenshots are taped to the glass with masking tape, with one handwritten line under each. The app sells itself, so its whole window comes first and large, right under the headline.

**Key Characteristics:**
- One sheet of glass. Sections are not boxes; only some content sits on acetate.
- Three hands: marker for headings, handwriting for notes, type for everything you read at length.
- Three marker colours and no others: blue, red, green.
- Blue marker filled in means you can press it.
- Gels multiply. They tint what is under them and are never a text colour.
- Sheets and screenshots are tilted between 0.35 and 2.2 degrees. Text you read at length sits straight or nearly so.

## Colors

A warm white glass, black ink, three marker colours and three gels.

### Primary
- **Marker Blue** (`blue`, #1d3fb8): the main heading, the live verse, links, every button, the nav. 8.12:1 on the glass and 8.49:1 on a sheet. White on it is 8.55:1. **Pressed Blue** (`blue-press`, #17338f) is the hover fill.

### Secondary
- **Marker Red** (`red`, #d7332a): one line of the main heading and its underline, the LIVE ring, the Songs heading, the first step numeral, the drawn arrows, the focus ring. 4.53:1 on the glass, so it is used at 1rem bold and larger.
- **Marker Green** (`green`, #197a41): the NEXT note, the Bible heading, the second step numeral, captions under the wide screenshots and the drawings. 5.11:1 on the glass and 4.65:1 on tracing paper.

### Tertiary
- **Cyan Gel** (`gel-cyan`, #39b8f2 at 34%), **Yellow Gel** (`gel-yellow`, #ffd23f at 60%), **Pink Gel** (`gel-pink`, #ff6fae at 36%): film laid over the glass with `mix-blend-mode: multiply`. Yellow is also the highlighter (50% on code chips, 75% behind the Bible reference and the row to look for) and the selection colour.
- **Mark Pink to Violet** (#ff6fae to `violet` #7b5cff, top to bottom): the five bars of the logo mark on its own sheet, multiplied at 85%. Used nowhere else.

### Neutral
- **Lit Glass** (`glass`, #fbf9f2): the page. It is the browser theme colour.
- **Ink** (`ink`, #1b1b1f): body text and second-level headings. 16.3:1 on the glass, 13.08:1 on the yellow gel field.
- **Acetate** (`white` at 88%): a sheet. Its edge is ink at 14%.
- **Pencil** (`pencil`, #36457c): the next verse, written on the tracing paper. 7.89:1.
- **Tracing Paper** (`trace`, #f3eddd at 93%) with a `paper-edge` (#b9ae90 at 60%) outline.
- **Masking Tape** (`tape`, #e9d9a6 at 85%).
- **Shade** (`shade`, #3b2f12): the one shadow colour, a warm brown at 10% to 30%.
- **Ring** (`ring`, #8a7b55 at 10%): the Fresnel rings on the glass.
- **Disabled** (`disabled`, #5f6a94 text, `disabled-edge` #9aa3c4 dashes): a control that cannot be pressed. 5.01:1.
- **Screen** (`screen`, #0a0a0a): the backing colour behind a screenshot while it loads.
- **Bubble** (`bubble`, #fdfdfb): the fill of the speech bubble's tail, matching the sheet under it.

### Named Rules
**The Three Markers Rule.** There are three marker colours. Blue leads, red marks what is live or first, green marks what is next or second. No fourth colour writes text.

**The Gel Rule.** A gel is film, not paint. It is always `mix-blend-mode: multiply`, always behind or across content, and never the colour of a letter. Text on the yellow gel is ink.

**The Blue Means Press Rule.** A filled blue block is a button. Nothing that cannot be pressed is a filled blue block.

## Typography

**Display Font:** Permanent Marker (400 only), with Marker Felt as fallback. It is the marker: every `h1`, `h2`, `h3`, the LIVE ring, the NEXT word, the step numerals, the four figures and the Bible reference in the drawing. Its lowercase letters are drawn as small capitals, so headings are written in sentence case in the HTML and nothing uses `text-transform` except the two one-word tags.
**Hand Font:** Kalam (400 and 700), with Bradley Hand as fallback. It is the quick hand: nav links, verses, captions, fine print under a button, list terms, swatch names, the languages in the Bible links, the counter, the footer line and links.
**Body Font:** Atkinson Hyperlegible Next (variable, 200 to 800), with `system-ui` as fallback. It is the typed word: all running text and every button label.
**Mono:** the system monospace stack at 0.9em, only inside `code` and `kbd` chips.

All three web fonts are self-hosted in `fonts/`. The page loads nothing from anyone else.

### Hierarchy
- **Display** (400, clamp(1.25rem, 7.4cqi, 3.75rem), line-height 1.08, blue): the one `h1`. It is sized in `cqi` against its sheet, and its `.line` spans never wrap, so the longest line always fits; on a narrow sheet the last word takes its own line and the type grows. The first line, *Free,*, is twice the size, red, with a drawn underline.
- **Headline** (400, clamp(2.125rem, 1.4rem + 1.9vw, 3.25rem), line-height 1.12, ink, balanced wrap): each section's `h2`. The Free section's is the biggest: clamp(2.5rem, 1.3rem + 4.4vw, 5rem), line-height 1.05.
- **Title** (400, clamp(1.7rem, 1.5rem + .5vw, 2rem), line-height 1.1): `h3`, in red, green and blue in turn. The group headings on the wide sheet are 1.6rem.
- **Body** (400, clamp(1.125rem, 1rem + .35vw, 1.25rem), line-height 1.55, measure 62ch): all running text. The lede is clamp(1.1875rem, 1.05rem + .4vw, 1.375rem) on a 35em measure.
- **Label** (700, 1.1875rem, line-height 1.2): button labels, in the body face. The big button is clamp(1.25rem, 1.1rem + .4vw, 1.4375rem).
- **Small** (400, 1.0625rem, line-height 1.5): list descriptions and the footer.
- **Note** (Kalam 400, clamp(1.19rem, 1.1rem + .25vw, 1.3125rem), line-height 1.25): fine print and captions. Never below 1.19rem.
- **Verse** (Kalam 700, 5.6cqi of the hymn sheet, line-height 1.42): the live verse. The next verse is 5.1cqi.
- **Numeral** (Permanent Marker, 5.25rem, line-height 1): the step numbers.
- **Figure** (Permanent Marker, clamp(3.25rem, 2.6rem + 1.3vw, 3.75rem), 4.25rem on a phone, line-height 1): the four measured figures, with "Under" above each in the hand.

### Named Rules
**The Three Hands Rule.** Marker for headings, handwriting for short notes, type for anything longer than two lines. Body copy is never set in the marker or the hand.

**The Readable Hand Rule.** Handwriting is never smaller than 1.19rem, and marker never smaller than 1rem.

## Layout

The page is one column, `page` (90rem) wide at most, with side padding `pad` (clamp(1.375rem, 7.6vw, 6.875rem)). Sections are separated by `section` (clamp(5rem, 10vw, 8.5rem)) of bare glass. There are no divider lines and no section backgrounds, except the one yellow gel field.

Behind the top of the page the glass shows faint Fresnel rings, 130px apart, centred 29rem down and faded out by 74rem.

The sections, in order:

- **Hero:** the headline sheet, the mark on a small sheet (14.5rem) at its right, three gels, and the whole app window taped over the headline sheet's lower edge at the full column width. At 1440 by 900 the headline, the button and a third of the window are in the first view.
- **Film:** the 44-second promo video, taped like a wide picture, with one large blue play button; nothing but its poster loads before a click.
- **Free:** the yellow gel field: heading, paragraph, two columns of points.
- **The look:** a row of swatches, the window they change, then the theme editor beside what the room sees.
- **Demo:** words and controls on the left (46fr), the hymn sheet on the right (71fr).
- **Fast and light:** four figures in a row (two by two at 1100px and below, one column on a phone), then one line on where they come from.
- **Features:** three equal columns on a subgrid so headings, text and screenshots line up, with a `gutter` (3.75rem) between them. Then the **phone remote**, a taped phone screenshot (18.75rem at most) on the left and text on the right; the **Listener**, text and a drawing; and **Also included**, one wide sheet with a named group of features in each of three columns, then a ghost button to the page with every feature.
- **Bibles:** three numbered steps, then the quick links beside a drawing of the row to look for.
- **Every computer:** three short items.
- **Privacy:** a wide sheet, two columns of points.
- **Install:** three numbered steps in equal columns, then the download button.
- **Help:** one line, the wide sheet with a three-column list, then a normal (not big) button to the problem form.

Breakpoints are viewport widths:
- **900px and below:** every grid but the hero's becomes one column. The hymn sheet runs wider than the text column and the mark's sheet shrinks. The list sheets lose their acetate and become plain text. Bottom tape is removed.
- **700px and below:** the hero is one column without the mark's sheet, the headline sheet runs wider than the text column, the app picture is a crop of the slide list, and the big download button fills the width.
- **560px to 900px:** the lists and points go to two columns, each feature sets its screenshot beside its text, download buttons return to their own width.
- **Below 560px:** the nav keeps Free, Features (*All features* on wider screens), Bibles and Install on one row. The footer has Privacy, Help and GitHub at every width.
- **479px and below:** nav links and the logo shrink.
- **380px and below:** nav links shrink again so they stay on one row.

`html` and `body` clip horizontal overflow, because gels and tilted sheets reach past the column. Touch targets are at least 44px high (nav links), 54px for buttons and 68px for the big button.

## Elevation & Depth

Depth is a sheet lying on lit glass. Each sheet casts one soft warm shadow straight down. There is no glow, no coloured shadow and no hard ledge.

**Shadow Vocabulary**
- **Lift** (`--lift`: `0 2px 3px rgba(59,47,18,.14), 0 22px 44px rgba(59,47,18,.16)`): acetate sheets and screenshots.
- **Lift, small** (`--lift-small`: `0 2px 3px rgba(59,47,18,.16), 0 10px 20px rgba(59,47,18,.18)`): a button at rest.
- **Lift, raised** (`0 3px 4px rgba(59,47,18,.18), 0 16px 26px rgba(59,47,18,.22)`): a button on hover, with a 2px rise.
- **Lift, pressed** (`0 1px 2px rgba(59,47,18,.3)`): a button while pressed, 1px down.
- **Paper** (`0 6px 14px rgba(59,47,18,.2)`): the tracing paper.

### Named Rules
**The Flat On Glass Rule.** Every shadow has an x offset of 0 and uses the one shade colour. Gels, tape, the ghost button and a disabled button cast none.

**The Laid Down Rule.** Motion is a sheet being put on the glass. On load the two hero sheets settle from 1.4rem high and three times their tilt (0.8s, the second 0.14s later) and the gels fade in (0.9s after 0.3s). The app window settles 1rem without fading, because it is the largest paint and must show at once. A chosen look fades in (0.3s). In the demo a verse settles 5px (0.34s) and the tracing paper slips down 0.6rem (0.5s). Buttons rise 2px on hover (0.2s). All of it uses one ease, `cubic-bezier(.16, 1, .3, 1)`, and all of it sits behind `prefers-reduced-motion: no-preference`. Nothing loops and nothing pulses.

## Shapes

Corners are small: 2px for tracing paper, 3px for code chips, 4px for the highlighter and the focus ring, 6px for gels and cropped screenshots, 2.1% for a whole window (its own corners), 8px for the gel field, 10px for sheets and buttons. Tape is square-cut. Two shapes are round: the LIVE ring (an ellipse, 50%) and the speech bubble (1.5rem corners with a drawn tail).

Tilt is part of the shape. Each sheet, screenshot and piece of tape carries its own angle in `--rot` (or `--tilt` for tape): the headline sheet -1.2deg, the mark 2.2deg, the hymn 0.9deg, the tracing paper -2.1deg, screenshots between -1.2deg and 0.9deg, the wide list -0.35deg. Angles are halved or less at 900px and below.

Lines are drawn by hand or not drawn at all. The red underline, the arrows and the bubble's tail are inline SVG strokes with round caps. A dashed outline means disabled.

## Components

### Buttons
A block of blue marker with a typed white label. Every button on the page is one.
- **Shape:** 10px corners, 3.375rem minimum height, padding 0.75rem 1.75rem, a 2.5px blue border, small lift.
- **Big:** 4.25rem, padding 1rem 2.5rem. Used only for Download free, once in the hero and once at the end.
- **Ghost:** no fill and no shadow, blue label and blue border. Used for Previous and Browse all features. Hover tints it with blue at 8%.
- **Hover:** rises 2px, fill goes to pressed blue, raised shadow. **Active:** drops 1px, pressed shadow.
- **Disabled:** no fill, `disabled` text, a 2.5px dashed `disabled-edge` border, no shadow, no movement, `not-allowed` cursor.
- **Focus:** the global ring, 3px solid red at 3px offset.

### Acetate sheet
`.sheet`: white at 88%, a 1.5px edge of ink at 14%, 10px corners, lift shadow, tilted by `--rot`. It holds the headline, the mark, the hymn, the drawings and the wide lists. A sheet never sits inside another sheet.

### Hymn sheet and tracing paper (signature component)
The demo. `.hymn` is a sheet and a size container, so all its type is in `cqi`.
- **On the acetate:** the song name in the hand, a red LIVE ring at the top right, and the live verse in blue at 5.6cqi. The live verse is an `aria-live="polite"` region.
- **Tracing paper** (`.cover`): wider than the sheet on both sides, `trace` fill, 2px corners, paper shadow, tilted -2.1deg. The next verse is written on it in pencil at 5.1cqi, with the green note "NEXT only you can see through the paper". After the last verse it reads "Nothing next" in green.
- **Controls:** a ghost Previous, a Next button and a counter in the hand with tabular figures. Arrow keys step the verses when focus is inside the demo section. If a button becomes disabled while focused, focus moves to the hymn sheet.

### Taped screenshot
`.taped`: a real screenshot with 6px corners (a whole window keeps its own, rounder ones) and the lift shadow, tilted, held by masking tape. The wide one has four corner strips (two at 900px and below). The small ones, the theme editor, the output and the phone have one strip across the top. One caption line below in the hand. No device frame and no glow.

### Look switch
Real radio buttons, each lying invisible over its own label: a small picture (8:5, 6px corners) and its name in the hand. The chosen one has a 3px blue outline on a white sheet, the focused one the red focus ring. Below them one taped window shows the chosen look through CSS `:checked`, without script. A window that isn't chosen has no box, so its lazy picture is fetched only when chosen, and the dark window lies under the others while they load.

### Bible links
A list of links two columns wide, each at least 3.75rem high: the language in the hand, the Bible's name underlined in blue under it. Each opens the Bible's page on eBible.org, never the file.

### Gels
`.gel`: an absolutely placed rectangle with 6px corners in cyan, yellow or pink, multiplied over the page. Three in the hero, one behind each drawing. Decorative, `aria-hidden`, no pointer events.

### Yellow gel field
`.gel-field`: the Free section lies on one sheet of yellow gel, 8px corners, tilted -0.5deg, running 1.25rem past the column on each side. Heading in marker, item titles in bold type, all in ink. It appears once.

### Said and heard drawing
On a sheet: a speech bubble in ink (4px outline, 1.5rem corners, Kalam 700), a red drawn arrow, and the Bible reference in blue marker on a yellow highlighter stroke. The caption, in green, says it is a drawing and not a screenshot.

### Row to look for
On a sheet: three rows of eBible.org's table of formats in the hand, in pencil. The USFX row is ink on a highlighter stroke, with a red drawn arrow and "This one". Its caption says it is a drawing too.

### Dense list
A `dl` on one wide sheet, used for *Also included* (three groups side by side, each with a marker heading in red, green or blue and its terms in ink) and for what to put in a problem report (three columns, terms in red, green and blue). Terms are in the hand at 700. Descriptions are body type at 1.0625rem. No icons.

### Step numerals
The Bible and install steps are numbered in marker at 5.25rem: red, green, blue.

### Code and key chips
`code` and `kbd`: system monospace at 0.9em, ink on yellow highlighter (50%), 3px corners, padding 0.1em 0.35em, never wrapped.

### Links, focus and selection
Inline links are blue with a 2px underline at 0.2em offset. Nav links are in the hand at 1.5rem with no underline until hover, when a 3px red underline appears. The focus ring is 3px solid red at 3px offset everywhere (10px on the hymn sheet). Selection is yellow with ink text. The skip link is a blue chip that drops in from the top on focus.

## Features page

`site/public/features/` takes the landing page's tokens, header, footer, buttons and links (`site/features.py` copies those rules). It is for reading and finding, so it is calmer:
- **Straight:** nothing is tilted and there are no gels or tape. The only acetate is the lyrics example.
- **Type:** the `h1` is clamp(2.25rem, 1.2rem + 4.4vw, 4.25rem). Group headings are marker in red, green and blue in turn, feature headings marker in ink at 1.5 to 1.75rem, sub-headings bold body type at 1.25rem. Text is 1.125rem on a 68ch measure. Names of buttons and menus are semibold, not italic.
- **Search:** a white field with a 2.5px blue border that stays at the top of the window. Words found are highlighted in yellow.
- **Side list:** 14.5rem, in view beside the text; the group being read lies on yellow gel. At 1000px and below it is a row of links above the list, and *All features* beside the search leads back.
- **Tables:** no lines; every other row has ink at 4.5% behind it. At 700px and below each row is a block.
- **Keys:** `kbd` is the system typeface at 600, so ⌘ ⌥ ⇧ look right. *Mac only* is green bold type.
- **Screenshots:** flat, at the size they have in the app, 44rem wide at most, with 6px corners and no shadow, because menus and dialogs keep their own round corners.

## Do's and Don'ts

### Do:
- **Do** keep this system on the website only. The app under `src/` has its own look.
- **Do** write headings in Permanent Marker, short notes in Kalam and running text in Atkinson Hyperlegible Next.
- **Do** keep text colours to ink, blue (#1d3fb8), red (#d7332a), green (#197a41) and pencil (#36457c).
- **Do** make every button a filled blue block with a white typed label, or its ghost or dashed disabled form.
- **Do** lay gels with `mix-blend-mode: multiply` and keep text on the yellow gel in ink.
- **Do** tilt sheets, screenshots and tape with `--rot` or `--tilt`, within 2.2 degrees.
- **Do** drop every shadow straight down in the one shade colour (rgba(59,47,18)).
- **Do** show real screenshots taped flat with one handwritten caption, and label any drawing as a drawing.
- **Do** gate all motion behind `prefers-reduced-motion: no-preference` and use the one ease, `cubic-bezier(.16, 1, .3, 1)`.
- **Do** keep the red focus ring (3px, 3px offset) on every focusable thing.

### Don't:
- **Don't** apply the projector look to the desktop app.
- **Don't** set body copy in the marker or the hand, or handwriting below 1.19rem.
- **Don't** add a fourth marker colour, or use a gel colour for text.
- **Don't** use red for small or light text. It reaches 4.53:1 on the glass.
- **Don't** put a sheet inside a sheet. The tracing paper over the hymn is the one layered piece.
- **Don't** add glows, coloured shadows, sideways shadows or hard ledge shadows.
- **Don't** fill anything with a gradient except the five bars of the mark.
- **Don't** draw divider rules or boxed sections. A dashed outline means disabled and nothing else.
- **Don't** make anything loop, pulse or slide across the glass. A sheet settles and stops.
- **Don't** load fonts, scripts or images from another host.

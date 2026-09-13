---
name: Worship Badi
description: Focused dark desktop controls for local library settings.
colors:
  surface: "#181b1a"
  field: "#202523"
  sidebar: "#1b201d"
  selection: "#303c31"
  text: "#e9ece8"
  muted: "#aeb9b0"
  line: "#3e4842"
  accent: "#b8d9aa"
  error: "#f1afa0"
typography:
  heading:
    fontFamily: '-apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
    fontSize: "32px"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.03em"
  section:
    fontSize: "18px"
    fontWeight: 600
  input:
    fontSize: "16px"
  helper:
    fontSize: "12px"
    lineHeight: 1.5
rounded:
  control: "6px"
spacing:
  control-gap: "10px"
  section: "28px"
  page: "40px"
components:
  button:
    backgroundColor: "{colors.accent}"
    textColor: "#18201a"
    rounded: "{rounded.control}"
    padding: "9px 16px"
  input:
    backgroundColor: "{colors.field}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    padding: "12px 14px"
---

# Worship Badi design system

## Overview

L01 and L02 implement focused dark desktop controls for settings and the song editor. This documents those operator surfaces, not the future audience presentation workspace. Native-style controls and clear save feedback serve occasional volunteers and experienced operators.

## Colors

A dark green-neutral surface supports pale text, muted secondary copy, a soft green saved/action accent, and warm error text. Save states include words; color alone carries no required meaning.

## Typography

Use the platform UI sans stack for these native-style controls. The settings heading is 32px; the song-list heading is 24px and editor heading 21px. Section titles are 18px, lyric inputs 16px, song titles 22px, and helper/status text 12px. These are operator controls, not audience typography; bundled scene fonts remain L03 work.

## Layout

A single column has a maximum outer width of 704px and 40px horizontal padding. A compact app header frames the page. Horizontal rules separate settings without nested cards. Below 560px viewport height, reduce main and section vertical spacing. The supported window minimum is 640 × 480. The song workspace uses a 280px list and a flexible editor, with independent scrolling beneath a fixed header. At widths up to 760px, the list narrows to 210px and section controls wrap. Song editing content has a maximum width of 800px.

## Elevation & Depth

Use flat surfaces with borders and a slightly lighter input field. No shadows or decorative gradients.

## Shapes

Inputs and buttons use 6px corners and thin borders. The status indicator is a small dot paired with text; the local-computer icon uses a consistent 1.5px SVG stroke.

## Components

Inputs have persistent labels, helper text, an error association, and a 2px focus outline offset by 4px. Buttons retain visible hover, active, disabled, and focus states. Saving/Saved/Not saved is an accessible status output; errors are alerts with Retry. Song list buttons show title and slide count with a tonal selected state. Each lyric slide has a persistent label and explicit Up/Down controls; section ordering uses Move up/Move down. Textareas retain the field palette, 6px corners and a 1.6 line-height.

## Do's and Don'ts

- Do preserve draft text when saving fails and give the user a concrete recovery action.
- Do keep library editing usable offline.
- Don't present future preview or audience controls as functioning features before L03.

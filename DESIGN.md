---
name: Worship Badi
description: Light-first desktop song editing with a persistent dark theme.
colors:
  surface: "#f7f8f5"
  dark-surface: "#181b1a"
  field: "#ffffff"
  dark-field: "#202523"
  sidebar: "#eef1ea"
  dark-sidebar: "#1b201d"
  selection: "#dce8d8"
  dark-selection: "#303c31"
  text: "#202820"
  dark-text: "#e9ece8"
  muted: "#536052"
  dark-muted: "#aeb9b0"
  line: "#ccd3ca"
  dark-line: "#3e4842"
  accent: "#2f6439"
  dark-accent: "#b8d9aa"
  control-border: "#7b8b7c"
  dark-control-border: "#718174"
  error: "#a73226"
  dark-error: "#f1afa0"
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
    backgroundColor: "#386e42"
    textColor: "#ffffff"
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

L01/L02 with E01 provide light-first desktop controls for a full-song text editor. A persistent dark theme supports lower-light use. This documents those operator surfaces, not the future audience presentation workspace. Native-style controls and clear save feedback serve occasional volunteers and experienced operators.

## Colors

Light mode uses an off-white surface, white fields, dark green-neutral text and green actions. Dark mode preserves the earlier charcoal/soft-green palette. Semantic CSS variables cover both themes, including selection, native field color scheme, focus, error and disabled states. Save states include words; color alone carries no required meaning.

## Typography

The wordmark reads “Worship Badi” without a decorative dot or trailing punctuation.

Use the platform UI sans stack for these native-style controls. The settings heading is 32px; the song-list heading is 24px and editor heading 21px. Section titles are 18px, lyric inputs 16px, song titles 22px, and helper/status text 12px. These are operator controls, not audience typography; bundled scene fonts remain L03 work.

## Layout

A single column has a maximum outer width of 704px and 40px horizontal padding. A compact app header frames the page. Horizontal rules separate settings without nested cards. Below 560px viewport height, reduce main and section vertical spacing. The supported window minimum is 640 × 480. The song workspace uses a 280px list and a flexible editor, with independent scrolling beneath a fixed header. At widths up to 760px, the list narrows to 210px and lyric splitting controls wrap. Song editing content has a maximum width of 800px.

## Elevation & Depth

Use flat surfaces with borders and a slightly lighter input field. No shadows or decorative gradients.

## Shapes

Inputs and buttons use 6px corners and thin borders. The status indicator is a small dot paired with text; the local-computer icon uses a consistent 1.5px SVG stroke.

## Components

Inputs have persistent labels, helper text, an error association, and a 2px focus outline offset by 4px. Buttons retain visible hover, active, disabled, and focus states. Saving/Saved/Not saved is an accessible status output; errors are alerts with Retry. Song list buttons show title and slide count with a tonal selected state. One labelled lyrics textbox replaces individual slide controls. Section headings and -- markers are entered as text. Automatic splitting has an explicit checkbox and a labelled 1–20 line input; a read-only section/slide breakdown explains the result. The main source textarea uses the field palette, 6px corners and a 1.7 line-height. The header theme toggle is a 36px icon-only button: a moon switches to dark mode and a sun switches to light mode. It retains an accessible action label and hover tooltip in the app header.

## Do's and Don'ts

- Do preserve draft text when saving fails and give the user a concrete recovery action.
- Do keep library editing usable offline.
- Don't present future preview or audience controls as functioning features before L03.

The single-library app does not expose a library-name field or Library settings navigation.

Song editing uses autosave with visible Saving/Saved/Not saved status. Do not show a redundant manual save button; show Retry only after a failed save.

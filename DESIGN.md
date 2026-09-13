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
    fontSize: "15px"
    fontWeight: 600
    lineHeight: 1.2
    letterSpacing: "-0.03em"
  section:
    fontSize: "13px"
    fontWeight: 600
  input:
    fontSize: "14px"
  helper:
    fontSize: "11px"
    lineHeight: 1.5
rounded:
  control: "4px"
spacing:
  tight: "4px"
  control-gap: "8px"
  panel: "12px"
  section: "16px"
components:
  button:
    backgroundColor: "#386e42"
    textColor: "#ffffff"
    rounded: "{rounded.control}"
    padding: "4px 8px"
  input:
    backgroundColor: "{colors.field}"
    textColor: "{colors.text}"
    rounded: "{rounded.control}"
    padding: "4px 8px"
---

# Worship Badi design system

## Overview

L01/L02 with E01 provide light-first desktop controls for a full-song text editor. A persistent dark theme supports lower-light use. This documents those operator surfaces, not the future audience presentation workspace. Native-style controls and clear save feedback serve occasional volunteers and experienced operators.

## Colors

Light mode uses an off-white surface, white fields, dark green-neutral text and green actions. Dark mode preserves the earlier charcoal/soft-green palette. Semantic CSS variables cover both themes, including selection, native field color scheme, focus, error and disabled states. Save states include words; color alone carries no required meaning.

## Typography

The wordmark reads “Worship Badi” without a decorative dot or trailing punctuation.

Use the platform UI sans stack. Controls use 13px text, titles 15px, lyrics 14px at 1.5 line height, and status/helpers 11px. These are operator controls, not audience typography.

## Layout

Compact density is the default. The 44px header contains the wordmark and theme icon with 12px horizontal padding. The sidebar is 224px, or 196px below 760px. Song rows are 36px with a truncated title and inline slide count; a tooltip retains the full title.

The editor uses 12px padding and a 4/8/12/16px spacing scale. Title and save status share a row; splitting controls and collapsed formatting help sit above the source textbox. The textbox fills remaining height with a 220px minimum and internal scrolling.

At 1100px and above, a 240px slide breakdown sits beside lyrics and scrolls independently. Below that width it is a collapsed disclosure below the textbox with counts in its summary. Expanding help/breakdown or showing errors can scroll the editor pane; the sidebar and header remain available. Keep the 640 × 480 minimum window size.

## Elevation & Depth

Use flat surfaces with borders and a slightly lighter input field. No shadows or decorative gradients.

## Shapes

Inputs and buttons use 4px corners and thin borders. The status indicator is a small dot paired with text; theme icons use a consistent 1.5px SVG stroke.

## Components

Inputs have persistent labels, helper text, an error association, and a 2px focus outline offset by 2px. Buttons retain visible hover, active, disabled, and focus states. Saving/Saved/Not saved is an accessible status output; errors are alerts with Retry. Song list buttons show a single-line title and slide count with a tonal selected state. One labelled lyrics textbox replaces individual slide controls. Section headings and -- markers are entered as text. Automatic splitting has an explicit checkbox and a labelled 1–20 line input; a responsive read-only section/slide breakdown explains the result. The main source textarea uses the field palette, 4px corners and a 1.5 line-height. The header theme toggle is a 28px icon-only button: a moon switches to dark mode and a sun switches to light mode. It retains an accessible action label and hover tooltip in the app header.

## Do's and Don'ts

- Do preserve draft text when saving fails and give the user a concrete recovery action.
- Do keep library editing usable offline.
- Don't present future preview or audience controls as functioning features before L03.

The single-library app does not expose a library-name field or Library settings navigation.

Song editing uses autosave with visible Saving/Saved/Not saved status. Do not show a redundant manual save button; show Retry only after a failed save.

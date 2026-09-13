# Worship Badi

<!-- impeccable:product-schema 1 -->

## Platform

web

The planned interface uses React inside an Electron desktop application. This platform value describes its rendering technology, not browser delivery. Prioritize macOS and Apple Silicon, retain portable boundaries, and check Windows builds early; Windows hardware and distribution qualification come later.

## Stack

The existing architecture specifies Electron, React, strict TypeScript, Bun workspaces and Turborepo, with Ultracite using Oxlint/Oxfmt. Local persistence uses Drizzle and better-sqlite3 in an Electron utility process. TanStack Router, Form and Query support the operator interface. Cloudflare Workers is an optional later backend. The L01 application scaffold, local settings and L02 song editor/search and E01 textbox/theme refinement are implemented; Zod 4 and Effect RC support validation and scoped workflows; current contracts and compatibility evidence are in docs/architecture/editor-workflows.md. See [architecture](docs/architecture/overview.md).

## Users

Church volunteers preparing and presenting worship services. Occasional volunteers who need minimal training and experienced presentation operators are equally important audiences, as confirmed during initialization. Support understandable controls alongside efficient repeated operation.

## Product Purpose

Prepare, save, preview and present worship lyrics and Bible passages without requiring login or an internet connection. Success means operators can prepare content durably and control audience output predictably while continuing to edit and search.

## Operating Context

Operators work on a desktop computer with one selected audience display. Windowed output supports single-screen verification. The operator interface is English. Local files supply media and user-imported Bible translations. Service preparation and live presentation must remain available offline.

## Capabilities and Constraints

Local library storage, song creation/editing with ordered sections/slides, title/lyric search, autosave and restart persistence are implemented through L02/E01. Songs use a full-song textbox with section headings, -- slide breaks, and optional line-count splitting. Preview and audience presentation remain planned. Detailed requirements remain in [product requirements](docs/product/requirements.md), [Bible design](docs/product/bibles.md), and the sequential [task index](docs/tasks/README.md).

- The first local slice covers song creation, named lyric sections and explicit slides, search, durable editing, preview, frozen Go Live, slide navigation, blackout, managed looping local video and recovery.
- Preview and Live are separate. Go Live captures the whole song or selected Bible passage, including resolved content, layout and media identity. Edits, imports, searches and future synchronization cannot mutate that captured sequence. Next/Previous stops at its boundaries.
- Requested cues and acknowledged audience output must be distinguishable. Startup, display reconnection and audience recovery begin black and require explicit Resume. Navigation under blackout changes the hidden position; Go Live does not cancel blackout. Video continues beneath blackout.
- Save locally first with visible Saving/Saved/Error states. Saved means the database acknowledged the transaction. Save failure preserves the draft and blocks publication of its uncommitted revision. Abrupt termination can lose changes still marked Saving.
- Bible support follows the local song slice and precedes playlists/cloud sync. Accept user-imported Zefania XML only; no bundled translations or download catalogue. Support multiple translations, browsing, reference/range lookup, text search and passage presentation. Preserve basic emphasis and reference/translation labels; omit notes and cross-references. Each verse begins a slide, with continuations for long verses. Bible imports remain device-local in this milestone.
- Later milestones add service playlists, reusable templates, expanded media management and recovery. Accounts, synchronization, stage display and advanced integrations remain later scope; they are not prerequisites for local work.
- Use shared fixed 16:9 scene coordinates, letterboxing, bundled fonts, initially muted looping video and hard-cut lyric changes. Preserve the light-first operator controls with a persistent dark toggle and Bible layout defaults when future visual work begins.
- Keep expensive database/media work away from main and audience rendering. Maintain sandboxed renderers, context isolation, disabled renderer Node integration and validated role-specific IPC.

## Brand Commitments

The product name is Worship Badi. No additional brand voice, logo or visual identity has been confirmed in this initialization.

## Evidence on Hand

The repository contains product requirements, architecture and task plans, plus a [manual verification guide](docs/testing/manual-verification.md). The Bible design includes a synthetic fixture seed and required fixture variants. The [current editor verification record](docs/testing/editor-refinement-verification.md) distinguishes implemented settings and tested macOS behavior from the remaining planning evidence. No customer testimonials, adoption metrics or production-readiness claims have been established.

## Product Principles

1. Local preparation and presentation work without accounts or network access.
2. Operator intent controls what becomes live; background changes never publish themselves.
3. Recovery returns to a predictable black output and requires explicit resumption.
4. Support both occasional volunteers and experienced operators without sacrificing clarity or efficient operation.
5. Deliver small, runnable increments and distinguish planned behavior from verified behavior.

## Accessibility & Inclusion

Preserve readable controls, visible save/output states, presentation buttons alongside shortcuts, and isolation of presentation shortcuts from text-entry focus. Bible layout must report unsupported glyphs in preview and split long verses without shrinking text to fit. No additional accessibility standard or user-specific accommodation has been agreed; this remains open for future requirements work.

The single local library is an internal container for songs and future Bible translations. Its rename screen was removed at the user’s request because the app currently supports only one library. Existing records remain intact.

The operator UI uses compact desktop density by default: a 44px header, dense song list, full-height lyrics textbox, and responsive breakdown (side pane in wide windows, collapsed disclosure below in smaller windows). Promotional captions and duplicate navigation are omitted.

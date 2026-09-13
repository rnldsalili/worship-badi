# E01 — Text-based song entry, themes and workflow foundations

**Depends on:** L02. **Status:** Ready for verification. [Evidence](../testing/editor-refinement-verification.md).

This user-approved increment precedes L03 and supersedes the original per-slide editor interaction.

- [x] One full-song textbox with named section headings, explicit `--` slide boundaries, optional line-limit splitting, and read-only derived slides.
- [x] Four-line default for new songs; migrated songs retain manual boundaries with automatic splitting Off.
- [x] Transactional schema 3 migration preserving existing songs and revisions.
- [x] Shared Zod domain/IPC schemas and pinned Effect RC workflows for persistence, cancellation, autosave and resource cleanup.
- [x] Light-first appearance, persistent dark toggle, themed native window and startup readiness.
- [x] Update tests, product/architecture documents, setup instructions, design tokens and packaged verification.

Acceptance is defined by the [current behavior contract](../architecture/editor-workflows.md) and [manual checks](../testing/editor-refinement-verification.md). L03 preview and live output remain Not started.

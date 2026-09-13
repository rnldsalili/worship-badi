# Task index

**L01, L02 and E01: Ready for verification.** Settings and the song editor/search are implemented; see [L01 evidence](../testing/l01-verification.md) and [L02 evidence](../testing/l02-verification.md). The [E01 editor refinement](04-editor-refinement.md) adds textbox lyrics, themes and workflow foundations. L03 onward remains **Not started** and is not authorized by this implementation.

The first two plans are sequenced application increments with manual acceptance procedures. Later tasks are product backlog items with observable acceptance, and require a focused implementation plan before coding. This prevents the full roadmap from becoming a speculative single implementation pass.

| Order | ID | Observable deliverable | Depends on | Plan |
| --- | --- | --- | --- | --- |
| 1 | L01 | Packaged app with persistent local library settings | None | [Local](01-local-presentation.md#l01--launch-a-packaged-desktop-app-with-persistent-local-settings) |
| 2 | L02 | Durable multi-slide song editor/search | L01 | [Local](01-local-presentation.md#l02--create-edit-and-find-multi-slide-songs) |
| 2a | E01 | Textbox song entry, light/dark themes, Zod/Effect workflows | L02 | [Editor refinement](04-editor-refinement.md) |
| 3 | L03 | Preview and frozen Go Live on selected display | E01 | [Local](01-local-presentation.md#l03--preview-and-publish-a-frozen-song-to-an-audience-window) |
| 4 | L04 | Ordered navigation and blackout | L03 | [Local](01-local-presentation.md#l04--navigate-live-slides-and-control-blackout-predictably) |
| 5 | L05 | Managed looping local video | L04 | [Local](01-local-presentation.md#l05--present-lyrics-over-managed-looping-video) |
| 6 | L06 | Display/process recovery and local qualification | L05 | [Local](01-local-presentation.md#l06--recover-output-safely-and-qualify-the-local-milestone) |
| 7 | B01 | Import and inspect Zefania XML | L06 | [Bibles](02-bibles.md#b01--import-a-translation-and-inspect-its-contents) |
| 8 | B02 | Browse and resolve references/ranges | B01 | [Bibles](02-bibles.md#b02--browse-and-select-exact-references) |
| 9 | B03 | Offline verse text search | B02 | [Bibles](02-bibles.md#b03--search-verse-text-offline) |
| 10 | B04 | Formatted passage presentation/continuations | B03 | [Bibles](02-bibles.md#b04--present-passages-with-readable-continuation-slides) |
| 11 | B05 | Translation management and qualification | B04 | [Bibles](02-bibles.md#b05--manage-translations-and-qualify-bible-behavior) |
| 12 | P01 | Persistent mixed song/passage service playlists | B05 | [Later](03-later-roadmap.md#p01--build-a-mixed-service-playlist) |
| 13 | P02 | Reusable presentation templates | P01 | [Later](03-later-roadmap.md#p02--save-and-apply-templates) |
| 14 | M01 | Image/video library and safe asset cleanup | P02 | [Later](03-later-roadmap.md#m01--manage-images-and-video-assets) |
| 15 | M02 | Service offline-readiness inspection and repair | M01 | [Later](03-later-roadmap.md#m02--verify-and-repair-offline-readiness) |
| 16 | R01 | Draft recovery and backup/restore | M02 | [Later](03-later-roadmap.md#r01--recover-drafts-and-restore-backups) |
| 17 | R02 | Extended display and long-session qualification | R01 | [Later](03-later-roadmap.md#r02--qualify-live-service-reliability) |
| 18 | C01 | Optional browser login and isolated libraries | R02 | [Later](03-later-roadmap.md#c01--sign-in-without-disrupting-local-work) |
| 19 | C02 | Restart-safe structured-data push/pull | C01 | [Later](03-later-roadmap.md#c02--synchronize-structured-library-data) |
| 20 | C03 | Conflict/deletion/cursor recovery | C02 | [Later](03-later-roadmap.md#c03--resolve-conflicts-and-recover-old-clients) |
| 21 | C04 | Verified private media transfers | C03 | [Later](03-later-roadmap.md#c04--synchronize-private-media) |
| 22 | S01 | Independent stage display | R02 | [Later](03-later-roadmap.md#s01--add-an-independent-stage-display) |
| 23 | W01 | Windows hardware and distribution qualification | R02 | [Later](03-later-roadmap.md#w01--qualify-windows-and-distribution) |

L01 includes early Windows CI; W01 is full Windows qualification, not the first Windows check. S01/W01 do not require cloud accounts or synchronization. Their order can move earlier after local reliability is accepted.

## Task completion record

For each task, record implementation status separately from verification. Link its commit/build and [manual evidence](../testing/manual-verification.md). User manual testing is available at every task boundary; the user does not have to perform every check for development to continue unless they explicitly request that checkpoint.

Do not mark a future task complete because an interface, mock or placeholder screen exists. Each listed deliverable needs the real end-to-end behavior described in its plan.

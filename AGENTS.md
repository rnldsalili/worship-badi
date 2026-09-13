# Worship Badi agent instructions

## Start here

- Read [docs/README.md](docs/README.md), the relevant product/architecture documents, and the current task before changing files.
- Preserve existing work and follow the user's current scope. Planning documents alone do not authorize implementation; an explicit implementation request does.
- Ask about consequential product decisions that are not already settled. Choose sensible defaults for routine implementation details.
- Work in small, runnable increments using the dependencies in [docs/tasks/README.md](docs/tasks/README.md). Do not implement the entire roadmap in one pass.
- Use the `impeccable` skill for all UI-related tasks, including design, implementation, review, and refinement. Read and follow [.agents/skills/impeccable/SKILL.md](.agents/skills/impeccable/SKILL.md) before starting UI work.

## Keep documentation current

- **Always review whether documentation needs updating, and make necessary updates as part of the same task before declaring the work complete.**
- Update affected product requirements, architecture, task plans/status, setup instructions, API/IPC contracts, migration instructions and manual test procedures when behavior, decisions or implementation changes.
- Record newly agreed product decisions in the relevant product document. Reconcile conflicting or superseded instructions rather than leaving contradictory guidance.
- Keep task dependencies and manual acceptance steps aligned with the actual implementation. Update documentation indexes and links when adding, moving or renaming documents.
- Distinguish planned behavior from implemented behavior, and verified results from assumptions. Never mark an unrun check as passed.
- When no documentation changes are needed, briefly state that in the completion report. Avoid unrelated documentation rewrites.

## Product invariants

- Preparation, editing and presentation work offline without login. Save locally first; live output never waits for the network.
- Keep preview and live state separate. Go Live captures an immutable sequence; subsequent edits, imports, query invalidations and sync changes cannot mutate it.
- Next/Previous navigates the captured sequence. Audience display reconnection restores black output and requires explicit Resume.
- Prioritize macOS and Apple Silicon; retain portable boundaries and early Windows build checks.
- Bible support accepts user-imported Zefania XML only. Follow [docs/product/bibles.md](docs/product/bibles.md) for import, emphasis, reference/search and continuation-slide behavior.

## Tooling and architecture

- Use Bun workspaces and Turborepo. Use `bun install`, `bun run` and `bunx`; commit `bun.lock`. Do not introduce npm, pnpm or yarn workflows.
- Verify current stable dependency versions and compatible configurations against official documentation and package metadata before introducing or upgrading integrations.
- Use strict TypeScript and Ultracite configured for Oxlint/Oxfmt. Preserve consistent root development, build, typecheck, lint, format and test commands.
- Bun is development tooling. Electron uses its bundled Node.js runtime; the optional backend runs on Cloudflare Workers. Never use `bun:sqlite` inside Electron.
- Use `@worship-badi/*` package names. Create shared packages only when their responsibilities are concrete.
- Keep domain/contracts portable, Electron/native dependencies outside Workers, and server/database/platform dependencies outside renderers.
- Keep blocking database and expensive media work away from main and live rendering. Verify native SQLite loading in the packaged Electron app.
- Maintain sandboxing, context isolation, disabled renderer Node integration, validated role-specific IPC and controlled local-media access. Credentials remain outside renderers.
- Follow [docs/architecture/overview.md](docs/architecture/overview.md); explain material deviations and update the design when they are agreed.

## Verification and handoff

- Every implementation task must end with an observable deliverable and reproducible manual checks: prerequisites/fixtures, actions, expected results and relevant failure cases.
- Run appropriate automated behavior, formatting, lint, type and build checks. Use Electron's runtime for native database integration checks.
- For changes affecting presentation, verify frozen live content, cue ordering, blackout and playback during editing/searching. For storage changes, verify persistence and restart/recovery.
- Follow [docs/testing/manual-verification.md](docs/testing/manual-verification.md). Report physical-display, Windows, signing and long-session checks as Not run when the required environment is unavailable.
- Report what changed, what was verified, documentation updates and remaining limitations. Do not claim production readiness without evidence.

## Collaboration

- Preserve the user's personal model-routing preferences and explicit model choices. These instructions do not independently authorize delegation.
- Do not spawn subagents unless the user or another applicable instruction explicitly authorizes them. When authorized, use the configured role appropriate to the assignment and keep each delegated task bounded.

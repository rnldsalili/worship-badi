# Maintaining agent context

Read when changing behavior, schema, settings, keys or commands, or when correcting a context conflict. Entry point: [README.md](README.md). Work rules: [AGENTS.md](../../AGENTS.md).

## Ownership

`docs/agents` is the retrieval layer: topics for task classes, `docs/features` for one feature each. Source and tests define implemented behavior; these docs connect them without replacing code. The root `README.md` is user documentation and must also stay true.

Whoever changes a fact an agent relies on updates the affected docs in the **same change**. An internal refactor that leaves the docs accurate needs no doc edit; say so in the handoff.

## Change → update location

| Change | Agent doc | Also check |
|---|---|---|
| Startup, globals, window lifecycle, `Prefs` flow, logging | [architecture.md](architecture.md) | Root `README.md` *Privacy and diagnostics*; for the logs, the [problem form](../../.github/ISSUE_TEMPLATE/problem.yml) |
| Table, column, migration, settings key, media handling | [data.md](data.md) | The feature doc that owns the data |
| `Live`, fades, font fitting, renderer, projector window, video player | [rendering.md](rendering.md) | [themes](../features/themes.md) when a theme field is involved |
| Operator or Settings layout, key bindings, cue/live, notifications, appearance, a11y | [ui.md](ui.md) | Root `README.md` *User guide* and *Keys* table |
| User-visible text, locale files, languages, glossary | [i18n.md](i18n.md) | Every language in the same change |
| Build, test, lint, toolchain, dependencies, project skills | [development.md](development.md) | `AGENTS.md` for mandatory rules |
| Song parsing, arrangement, editor, footer, song usage | [songs.md](../features/songs.md) | Root `README.md` *Songs* |
| Bible import, references, search, verse slides | [bible.md](../features/bible.md) | Root `README.md` *Bible* |
| Theme fields, presets, defaults, editor, backgrounds | [themes.md](../features/themes.md) | [rendering.md](rendering.md) |
| Minimum macOS, install or signing steps, languages, import formats, privacy promise | The owning doc above | `site/public/index.html` ([landing page](development.md#landing-page)) |
| New topic, feature doc or renamed source path | [README.md](README.md) task, feature and source tables | Incoming links |

## Update procedure

Follow the [maintain-docs skill](../../.agents/skills/maintain-docs/SKILL.md): placement questions, edit procedure, budgets, the `check_docs.py` checker and the completion review. Its budgets and checker are the single source for size limits.

**Topic vs feature doc.** Topics are loaded for whole task classes, so every line costs every task in that class: keep them to ownership, boundaries, invariants and traps. Detail that matters only for one feature (editor layout, copy, parsing rules, thresholds) goes in `docs/features/<feature>.md`, with a one-line pointer from the topic.

## Format for a topic

```markdown
# Topic

Read when: <task/keywords>. Related: <small set of topic links>.

## Ownership / entry points
| Concern | Source | Responsibility |

## Current contracts
- <implemented rule, boundary, default, or ordering constraint>

## Change safely
- <extension point, dependent callers, test target, known trap>
```

## Evidence rules

- Link repository sources for implementation claims, and confirm the paths exist.
- Link the owning source for exact fields, keys, enums and algorithms instead of copying them.
- A passing test is not proof the output looks right; say when something was not checked in the running app.
- Never record signing identities, personal paths beyond the documented defaults, or real user data.
- Initial source audit: 2026-12-12. Update a doc's claims only after checking them against current source.

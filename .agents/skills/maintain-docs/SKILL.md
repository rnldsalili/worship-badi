---
name: maintain-docs
description: >
  Keep Worship Badi's agent documentation small, routed, and accurate. Use whenever
  you create, edit, move, split, or review AGENTS.md, docs/agents/*,
  docs/features/*, docs runbooks, or project skills; before writing the doc
  update that a code change requires (AGENTS.md: behavior, schema, settings,
  entry points, keys or commands changed); and when the user asks to
  document, update, clean up, or audit the docs.
---

# Maintain docs

The docs exist so an agent can find what it needs **with the fewest tokens**: read `AGENTS.md`, then the index, then one or two topic files, then source. Every line you add to a file that is loaded often is paid for on every task that loads it. Placement matters more than wording.

Rules for *what* to document and *where* live in [documentation.md](../../../docs/agents/documentation.md) (change → location table, topic vs feature doc, evidence rules). This skill is the procedure and the checks. Read only the documentation.md sections you need.

## Layers and who pays for them

| Layer | Loaded | Holds | Never holds |
|---|---|---|---|
| `AGENTS.md` | Every session | Mandatory rules, stack constraints, gates | Procedures, command blocks, tables already in docs |
| `docs/agents/README.md` | Almost every task | Routing: task keywords → one topic or feature doc; source file → doc | Facts beyond the short project summary |
| `docs/agents/<topic>.md` | Every task in its class | Ownership, entry points, invariants, boundaries, traps | One feature's UI detail, incident history |
| `docs/features/<feature>.md` | Only for that feature | One feature's parsing, data, UI, settings and tests in one place | Rules that unrelated work can break (those go in the topic too, briefly) |
| `docs/*.md` runbooks | When the procedure is needed | Step-by-step operations (release, signing), design rationale | — |
| `README.md` (repo root) | By users, rarely by agents | What the app does and how to use it | Agent rules |

## Where does this go?

In any layer, never copy an exact list of fields, settings keys, enums, values or algorithms; link the owning source file instead. Then ask in order and stop at the first yes:

1. Is it a mandatory rule for every task (safety, gate, privacy, dependency rule)? → `AGENTS.md`, one sentence. Move its how-to into a doc or skill and link it.
2. Is it a procedure tied to one action? → that action's skill or runbook.
3. Would unrelated work in a topic's class break it if it didn't know (an invariant, boundary, trap)? → the owning topic (documentation.md's change → location table names it), at most 2–3 lines, with a link to detail.
4. Does it matter only when working on one feature? → `docs/features/<feature>.md`. Create the file if the feature spans several modules and has none yet. Never spread one feature's detail across several topics.
5. Otherwise it is a procedure or rationale → the matching runbook under `docs/`.

## Procedure

1. **Find the owner.** `rg -n '<term>' docs/agents docs/features AGENTS.md`, then read only the owning section. Trace the claim through its owning definition, callers, persistence and relevant tests before writing it.
2. **Edit in place.** Replace stale text instead of appending a correction. Summarize a rule once and link to it from other files.
3. **Write for retrieval.** Use bullets, short paragraphs (a few wrapped lines) and tables. Put the rule first and the reason after it when the reason protects the rule from a later cleanup (for example, why a key binding uses a different context). When a contract changes, include its boundary, extension path and the relevant pitfall. Link stable files or functions, not line numbers.
4. **Label certainty.** Keep implemented, intended (approved but not built), planned and unverified facts distinguishable. Never record secrets, signing identities, or real user data.
5. **Update dependents.** If a runbook's live procedure or contract changed, update it too. **Update routing:** for a new or renamed topic or feature doc, add or fix its row in the `docs/agents/README.md` tables (task table, feature table and source map). For a removed behavior, delete its summaries and links.
6. **When moving or splitting**, nothing may be lost. Diff the old text against the new homes fact by fact, and keep cross-cutting traps in the topic.
7. **Run the check:**

   ```bash
   python3 -I .agents/skills/maintain-docs/check_docs.py
   ```

   Errors (broken links or anchors, a topic or feature doc the index doesn't route to) must be fixed. Warnings (size budget, long paragraphs) mean move detail to a feature doc, split by retrieval need, or turn prose into bullets. Leave a warning only with a stated reason in the handoff.
8. **Run repository verification** as `AGENTS.md` requires, then report in the handoff which docs changed (or why none were needed), what you checked against source, and what is still unverified.

## Budgets

The checker's constants are the source of truth; keep this table in sync when you change them.

| File | Budget |
|---|---|
| `AGENTS.md` | ≤ 15 KB |
| `docs/agents/README.md`, `documentation.md` | ≤ 12 KB each |
| Topic file | ≤ 200 lines and ≤ 20 KB; aim for 100–180 lines |
| Feature doc | ≤ 20 KB |
| One paragraph or bullet in a topic | ≤ 800 visible characters |

When a topic nears its budget, look for feature detail to move out before splitting. Split a topic only along task boundaries and update every link.

## Known failure modes

- Appending a feature's UI detail to topics as long paragraphs. Use a feature doc.
- Writing an incident as a story. Record the resulting rule and trap.
- Copying a procedure, then updating only one copy. Link a single source.
- Shipping a capability without an index row, so agents cannot route to it.

## Completion review

- [ ] A fresh agent finds the owning code from the index plus one topic, plus one feature doc for feature work.
- [ ] Feature-only detail is in its feature doc; topics keep a pointer and the cross-cutting trap.
- [ ] Nothing copied that a source file or another doc already owns; no contradictions between files.
- [ ] Implemented, intended, planned and unverified facts are distinguishable; no secrets.
- [ ] Task-relevant defaults, invariants, boundaries and traps are accurate; no dependent topic or runbook went stale.
- [ ] Commands and links match current `Cargo.toml` and paths.
- [ ] `check_docs.py` shows 0 errors; any remaining warnings are justified in the handoff.
- [ ] Handoff states the docs changed (or why none were needed), what was verified, and what is still unknown.

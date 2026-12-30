# Fridae

Rust desktop and headless app in `app-rs`, Preact client in `ui` and Python tools in `python`. The release bundles the CLI via `packaging/rbxkit.spec`.

## Verification

Use the six jobs in `.github/workflows/checks.yml`. Test desktop and headless Rust, run Python discovery, and type-check, test and rebuild the UI using TypeScript 5.8.3 and esbuild 0.28.1.

## Memory transition

1. Export and independently verify private snapshots on each host, preserving originals.
2. Move project context, preferences, job checkpoints and handoffs to scoped Markdown reads and writes.
3. Retire background learning, ranked memory, vector infrastructure, automatic suggestions and the knowledge map. Preserve explicit tools, chat history, compaction and the independent Bot integration.

## Decisions

- 2026-12-29 — Use short, directly read Markdown files. Keep personal data and backups outside Git. Export before switching readers because the old database and Markdown can hold different information.
- 2026-12-29 — Resolve notes from the active chat and carry a job checkpoint on handoff. Bind offline preferences to the paired server. Create USER.md only after verified export and only for unambiguous explicit global rules, so a conflict or old profile cannot silently become a preference.
- 2026-12-29 — Remove vector search and per-turn suggestions. Leave downloaded caches and original notes alone so a rollback never depends on recreating them.
- 2026-12-29 — Remove the personal Knowledge graph and its note picker. Opening Overview and typing @ must never scan personal notes. Keep the project graph, file mentions and explicit chat links.
- 2026-12-30 — Retire the SQLite memory store, startup importer, ranked search and peer replication. Keep archived files private and unopened. Share only server discovery and transport with Markdown preferences, chat relay and updates.

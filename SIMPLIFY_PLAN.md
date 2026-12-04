# SIMPLIFY_PLAN.md

## What Fridae Is

Fridae is **one living, persistent assistant** that knows you, your projects, and your connected machines — remembers automatically across sessions and devices without manual syncing, works continuously through **Director** (one long-running conversation that delegates background bots, queued tasks, and schedules), and keeps both casual conversations and Roblox/coding workflows fast, quiet, and lean on tokens.

---

## Baseline Measurements (v2.9.2, commit `42c8cc6`)

| Metric | Baseline Value |
| :--- | :--- |
| Bundle: `ui/app.js` | `801,130 B` (`782.4 KB`) |
| Bundle: `ui/app.css` | `169,718 B` (`165.7 KB`) |
| Bundle: `ui/graph3d.js` | `609,142 B` (`594.9 KB`) |
| Bundle: `ui/index.html` | `143,410 B` (`140.0 KB`) |
| Codebase LOC | `181,508` total (`app-rs/src`: `122,242`, `ui/src`: `31,432`, `python`: `27,834`) |
| UI mounted roots | `14` |
| Settings surface | `13` pages / `36` `<Group>` / `53` `<SettingsRow>` / `103` buttons |
| Director tabs / controls | `5` tabs + `"edit"` / `116` buttons / `44` inputs |
| Overview views | `2` 3D sub-maps (`#b-ov` separate top-level screen) |
| Bottom dock (`Foot.tsx`) | `6` nav + `2` utility buttons |
| Plain Project Chat prompt (Claude Desktop) | `45,641 B` / `~11,410 tok` (`+7,609 B` / `+1,902 tok` from `director_*` on headless = `~13,313 tok`) |
| Roblox Project Chat prompt (Claude Desktop) | `73,755 B` / `~18,439 tok` (double-injects `python/routing.txt` `4,928 B`) |
| Director Chat prompt (Claude Headless) | `57,712 B` / `~14,428 tok` typical / `96,755 B` / `~24,189 tok` worst-case cap |
| Turn 2+ recurring prompt injection | `<fridae_now>` `1,381 B` (`~345 tok`, `2,125 B` cap) + `&switches` on Gemini/Cursor/Codex (`+221`..`+2,384 tok/turn`) |
| `always_load: true` MCP schemas (`app_mcp`) | `8,168 B` (`fridae_capabilities` `559 B`, `director_overview` `483 B`, `director_agents` `3,110 B`, `director_jobs` `1,999 B`, `director_plans` `2,017 B`) |
| `rbxkit_mcp.py` (`RBXKIT_ROBLOX=0`) | `10` tools = `23,558 B` (`~5,890 tok`) + `922 B` `GENERAL_INSTRUCTIONS` |
| Separate memory / vault stores | `10` stores + separate Fridae Vault (`18` `/api/vault/*` routes, `5` Python vault scripts) |

---

## Unified Memory Architecture (`MERGE-01`)

All editable user facts, house rules (global & per-project/game), notes, and persistent bot/routine reflections live in **one atomic `0600` Rust store** under `<private>/memory/` with:
- Single retrieval path (`memory::search` using BM25 + category/project/tag weights).
- Deterministic loss-free migration from About You, global & per-project House Rules, user-created or SHA-256-modified `.md` vault notes, and agent/routine notepads + reflections on first startup (`memory::migrate`).
- Bundled read-only `<kit>/vault` guides stay searchable in `memory::search` for Roblox projects without copying into user storage.
- Secret/PII scrubbing (`learning::scan::scan`) before persistence and before peer sync.
- Silent CRDT last-write-wins (HLC timestamp + delete tombstones) background peer sync (`memory::sync::watch`) over the paired TLS transport — zero manual `"Sync"` buttons.

---

## Cut / Merge / Keep Plan

### CUT (`CUT-01` .. `CUT-14`)
- `CUT-01` **Legacy Rust Vault modules (`vault_sync.rs`, `vault_inbox.rs`, `vault_mode.rs`, `vault_git.rs`, `share.rs`)**: Replaced completely by unified `memory` store and silent CRDT peer sync.
- `CUT-02` **Legacy Vault HTTP routes (`18` `/api/vault/*` routes & settings handlers)**: Replaced by minimal `GET/POST /api/memory` and peer `POST /api/memory/sync`.
- `CUT-03` **Legacy Python Vault scripts (`rbxvaultsync.py`, `rbxvaultnew.py`, `rbxshare.py`, `rbxmerge.py`, `rbxsort.py`)**: Obsolete once unified `memory` handles storage, migration, and peer sync.
- `CUT-04` **Vault, Share & Clash UI (`VaultChoice.tsx`, `Submissions.tsx`, `VaultStep.tsx`, vault settings/onboarding blocks)**: Users no longer configure vault modes, resolve manual sync clashes, or manage vault shares.
- `CUT-05` **Manual Sync UI & RPC (`#rt-sync-btn`, `syncMachineKnowledge`, sync knowledge settings)**: Memory syncs silently in the background across paired machines.
- `CUT-06` **Dead Market Research (`research.rs`, `text/research.txt`, `GET/POST /api/research`, Composer/events hooks)**: Unmaintained standalone research flow superseded by chat & web search.
- `CUT-07` **Legacy Studio UI leftovers (`guide-data.ts`, single-option `#mode-menu` radio, `/api/agents` alias)**: Unused legacy affordances left over from earlier versions.
- `CUT-08` **Separate Overview screen & nav button (`#b-ov` in `Foot.tsx`, `OvNav.tsx`)**: Merged directly into the flagship Director workspace so users never switch screens to inspect state.
- `CUT-09` **Dead Rust/UI/Python code & CSS (`format_dependency_context` duplicate, unreachable `!directorView`, dead selectors)**: Reduces maintenance surface and dead branches.
- `CUT-10` **Double `routing.txt` injection (`rbxkit_mcp.py::INSTRUCTIONS` vs `ROBLOX_PROMPT`)**: Eliminates `4,928 B` duplicate routing prompt per Roblox chat turn.
- `CUT-11` **Non-contextual `rbxkit_mcp.py` tools & bloated descriptions (`rbx_guide`, `rbx_stage`, `rbx_doctor`, projectless `rbx_codemap`/`rbx_board`, verbose schemas)**: Cuts up to `~5,890 tok` of unused MCP schemas on non-Roblox / projectless chats.
- `CUT-12` **Unconditional `team_prompt` & volatile peer names**: Gate `team_prompt` on `roblox_for` without injecting unstable peer names that bust prompt caches.
- `CUT-13` **Unbounded Turn 2+ `<fridae_now>` & `&switches` re-injection**: Gate recurring Turn 2+ blocks via content hashes so unchanged context costs 0 extra tokens.
- `CUT-14` **Unbounded `standing_chat_prompt` dumps (`[status]` + 16 KB notepad)**: Replace volatile full dumps with stable key index + static bot summary + capped reflections to preserve prompt caching.

### MERGE (`MERGE-01` .. `MERGE-06`)
- `MERGE-01` **Collapse 10 memory/knowledge stores into `app-rs/src/memory/`**: One atomic store, one migration pass, one BM25 search path, and silent peer CRDT sync.
- `MERGE-02` **Unify Director into one persistent `standing_chat_id`**: Queue task executions and scheduled routine runs append/reuse Director's single conversation instead of spawning new chat threads.
- `MERGE-03` **Merge Overview into flagship Director screen**: Left pane = persistent Director conversation; right calm side panel = Live Bots, Jobs/Worktree results, Active Plans, and Unified Memory (with lazy drawers for Connections, Marketplace, and 3D Map).
- `MERGE-04` **Consolidate Settings from 13 pages to 7**: `General`, `Appearance`, `AIs`, `Memory`, `Skills`, `Computers & Tools`, `About`, with collapsible `Advanced` sections and smart defaults.
- `MERGE-05` **Code-split UI bundles & theme styles**: Enable esbuild `--splitting`, serve `/chunks/<safe>`, lazy-load secondary screens (`Settings`, `Usage`, `Promos`, `Integrations`, `Marketplace`, `3D Map`), and move non-active `THEMES` out of `ui/index.html`.
- `MERGE-06` **Make `always_load` MCP tools on-demand & scope `director_*` + `agy_fast`**: Flip `fridae_capabilities`, `director_agents`, `director_jobs`, `director_plans` to `always_load: false`, expose `director_*` only to Director chats, and skip `agy_fast` when `project.is_none()`.

### KEEP (`KEEP-01` .. `KEEP-07`)
- `KEEP-01` **Project-scoped Coding & Roblox Chats**: Fast multi-AI workspaces (`Claude`, `Gemini`, `Codex`, `Cursor`) with worktrees and `agy_fast`.
- `KEEP-02` **Paired Multi-Machine Remote Architecture**: Encrypted paired-device discovery, TLS transport, and remote chat/job routing.
- `KEEP-03` **`web_ui::ENABLED_ON_THIS_BUILD` Guardrails**: Always-on Director/daemon/webhook/task-queue surface remains strictly headless-Linux-gated with SSRF/CSRF/HMAC protections.
- `KEEP-04` **Bundled Read-Only `<kit>/vault` Roblox Guides**: Kept read-only and indexed via `memory::search` whenever working in a Roblox project.
- `KEEP-05` **Subagent Isolation & Confirmation Cards**: `director_*` runtime ownership, subagent sandboxing, and explicit confirmation cards remain intact.
- `KEEP-06` **Hermes Skills Marketplace & Integrations**: Kept clean inside Director drawers and Settings (`Skills` / `Computers & Tools`), free of manual vault sync clutter.
- `KEEP-07` **Secret & PII Scanner (`learning::scan::scan`)**: Continues guarding all stored memories, trajectories, and cross-machine sync payloads.

# Fridae

Rust desktop and headless app in `app-rs`, Preact client in `ui` and Python tools in `python`. The release bundles the CLI via `packaging/rbxkit.spec`.

## Verification

Use the six jobs in `.github/workflows/checks.yml`. Test desktop and headless Rust, run Python discovery, and type-check, test and rebuild the UI using TypeScript 5.8.3 and esbuild 0.28.1.

## Memory transition

1. Export and independently verify private snapshots on each host, preserving originals.
   Test legacy Studio lessons alongside newer notes and check that project registration leaves GAME.md intact.
2. Move project context, preferences, job checkpoints and handoffs to scoped Markdown reads and writes.
3. Retire background learning, ranked memory, vector infrastructure, automatic suggestions and the knowledge map. Preserve explicit tools, chat history, compaction and the independent Bot integration.

## Decisions

- 2026-12-29 — PR #52 keeps issue links alongside attempt history in both job responses so retries retain tracker context. Verify with manager tests and a pinned UI rebuild.
- 2026-12-29 — Use short, directly read Markdown files. Keep personal data and backups outside Git. Export before switching readers because the old database and Markdown can hold different information.
- 2026-12-29 — Resolve notes from the active chat and carry a job checkpoint on handoff. Bind offline preferences to the paired server. Create USER.md only after verified export and only for unambiguous explicit global rules, so a conflict or old profile cannot silently become a preference.
- 2026-12-30 — Verify a private snapshot on the first installed start before restoring chats or cleaning worktrees. A source checkout must explicitly target the installation because both share one private directory.
- 2026-12-30 — Preserve GAME.md on project visits and back up legacy Studio lessons separately. Record unrelated repository links without following them so they cannot block migration. Links used by projects or chats still block it.
- 2026-12-29 — Remove vector search and per-turn suggestions. Leave downloaded caches and original notes alone so a rollback never depends on recreating them.
- 2026-12-29 — Retire automatic learning and skill upkeep. Keep explicit skill creation, undo, archive restore and job verification independent so a normal turn cannot trigger a memory review.
- 2026-12-30 — Remove the Librarian subprocess and its batch lookup command with the last reviewer gone. Keep chat search, compaction and explicit skill tools separate.
- 2026-12-30 — Remove the Python note-ranking engine, shelf dispatcher and disk indexes from the code. Manual skill matching scores only catalog metadata. Keep named guide reads and archive tools independent of old indexes.
- 2026-12-30 — Test crash recovery with children that signal readiness and compare their live identities. Verify with the headless process tests so differences in command spelling cannot mask ledger failures.
- 2026-12-30 — Pass the current process ID into the orphan filter so tests can cover a matching ID without depending on which ID the runner assigned.
- 2026-12-29 — Tell chats where to read scoped Markdown at task start and handoff. Keep profiles, personal rules and legacy job notes out of prompts. Pass only selected upstream results so independent jobs cannot inherit earlier private notes.
- 2026-12-30 — Retire the legacy vault MCP entry point after the Markdown command switch. Reject stale calls from resumed clients and keep named guide and skill reads available.
- 2026-12-30 — Remove the Vault plugin and its download jobs. Verify upgrades retain other plugins and that manual skill and guide access works locally without any plugin installation.
- 2026-12-29 — Keep attempt metadata and supervision decisions together in manager and lent-job reports so callers can inspect both.
- 2026-12-29 — Keep attempt history and cumulative costs together in local and paired job reports so retries retain both records. Verify dispatch limits and stale reports with the manager tests.
- 2026-12-29 — Remove the personal Knowledge graph and its note picker. Opening Overview and typing @ must never scan personal notes. Keep the project graph, file mentions and explicit chat links.
- 2026-12-29 — Build code maps only on request. Overview reads the last saved map and file mentions use their own bounded listing, so opening a project does no indexing.
- 2026-12-30 — Retire the 3D Overview and its display snapshots. Verify restored navigation, file mentions, manual code queries and UI sync independently so none requires the renderer.
- 2026-12-30 — Omit wall-clock time from the tracked UI manifest to avoid rebuild-only merge conflicts. Check it in CI and verify that LAN sync still uses runtime file times to reject older updates.
- 2026-12-30 — Retire the SQLite memory store, startup importer, ranked search and peer replication. Keep archived files private and unopened. Share only server discovery and transport with Markdown preferences, chat relay and updates.
- 2026-12-30 — Keep pending learning suggestions as read-only history. Retire the decision routes so older clients cannot apply them after migration. Keep undo for saved entries.
- 2026-12-30 — Save a server CLI Bot’s scheduled run ID with the schedule advance. Recover an unstarted reservation once under the same owner and settings. Persist the start before pre-checks, leave uncertain deliveries for inspection, and suspend after three consecutive failures. Test restarts, failed writes, stale claims, cancellation and provider scope.
- 2026-12-30 — Save the latest user or lead request in private Markdown job notes on headless Linux CLI workers. A transfer can happen before the first reply. Keep manual edits, decisions and verified results, and reject unrelated senders. Check all four providers and paired restarts.
- 2026-12-30 — Keep CLI Bot chat, project work, manual runs and replay available on Lite. Preserve stored schedules while withholding automatic clock and webhook execution outside headless Linux. Re-evaluate ownership on dispatch so changing to a hosted Bot does not inherit the local restriction.
- 2026-12-30 — Hold the first chat A effect until chat B drains, then verify FIFO and cleanup. A scheduling delay alone could break the old 35 ms assertion. Check both main runs and repeat the orchestrator tests 50 times.
- 2026-12-30 — For native CLI Bots on headless Linux, treat any attempted prompt write as possibly delivered. Allow one fallback before submission and report missing results to the lead because a worker may have acted before disconnecting. Check with simulated providers and the existing chat replay suite.
- 2026-12-30 — For installed CLI Bots on headless Linux, reuse live and saved sessions only with matching account, model, role, instructions, tools and folder. Otherwise start fresh with the existing chat handover. Save the new session only after writing its instructions so cancellation cannot leave it uninitialized.
- 2026-12-30 — Match HTTP 403 in Git push diagnostics only with HTTP status context. Git prints the source commit on rejected pushes and IDs beginning with 403 must still use the existing branch-collision handling.
- 2026-12-30 — Give each server CLI Bot one lasting computer, shared by its own chat and its jobs, in place of a desktop that ended with each turn. A Bot asked to sign in somewhere could not: its chat was refused the desktop, which had no browser, no network and no memory. See docs/bot-computer.md. Verify with the live Docker test and a real Bot on a throwaway site.
- 2026-12-30 — Let a project's lead use its own computer although it does no project work. A website is not project work, and the user speaks to the lead.
- 2026-12-30 — Build the computer's image from files inside the program, named by their hash. The separate image had been removed from the server by a cleanup, and nothing made it again.
- 2026-12-30 — Reach the browser through `docker exec`, never a port, and keep Chromium's own sandbox with a published seccomp profile. Keep undated cookies and open pages in a file beside the profile, because Chromium forgets them in a crash.
- 2026-12-30 — Keep the existing silence limit for installed server CLI Bots. Count fresh session output and measured child CPU or writes during an open tool. Pause for outstanding questions and cards. Verify quiet work, replayed noise, cancellation and answer handling with a simulated CLI.
- 2026-12-30 — For native headless Linux CLI Bots, count distinct provider events and measured child work during quiet tools. Pause timeout checks for pending answers. Only attribute OpenCode process activity to an exclusive session because multiple chats can share a server. Test stale events, silent tool completion, answer waits and cancellation.
- 2026-12-31 — One master Bot leads the others, from the Bots page only. Count an order as done only when nothing the Bot handed on still runs. See docs/bots.md. Verify with master tests and one real request that spans two projects.
- 2026-12-31 — Read 1Password and Bitwarden with their official programs, pinned by hash, and mailed codes over IMAP. The server types them, so no Bot sees a password or a mail. A code goes only to the site whose domain sent it. Verify with the real Bitwarden program against a throwaway server.
- 2026-12-31 — A project on a Linux server gets a Bot with a computer of its own, any other a lead without one, each made by itself where the project is. No routing between computers: sending all work to the server and copying projects there was built first and was too complicated. Ask `manager::kind()` which it is, a fact of the build, because at start the program did not know yet that it is a server and renamed Bots. See docs/bots.md. Verify with master and botPlace tests and a server with a paired desktop.
- 2026-12-31 — List a tool by what the chat is, and check whether a turn may use it at each call. AIs are opened ahead of the first message and ask for their tools once: a computer that was listed only during a turn was missing for every Bot the user typed to. Verify by typing in a browser, not by sending through the API, which skips the opening ahead.

- One-time login plan: keep five hashed grants in WebState so restart revokes them. Exchange browser fragments via CSRF-checked POST, then connect trusted desktop, CLI and Bot delivery and verify all six jobs.
- Generate secrets on the requesting device and register only SHA-256 digests via private CLI IPC or paired desktop transport. Use a new owner-only file for CLI output and keep credentials out of the startup banner. The legacy explicit --web-url command remains compatible.
- Paired desktop Settings copies a fresh link. Authorized Bots can offer a five-minute sign-in button. The click creates the secret locally so neither Bot output nor conversation history receives it. Set FRIDAE_WEB_LOGIN_ORIGIN on the server for paired use.
- 2026-12-30 — Give the headless server's web address a management page at /console and keep the app at /chat, because phones chat through it. Reuse Settings' window and components with another list of pages, Marketplace and plugins included, so there is one copy of each.
- 2026-12-30 — Restart a server by running its program again in the same process, so it returns under any service manager. Keep only hashed browser sessions across restarts. Verify with a real server: working chats named first, waiting for idle, staying signed in and signing out everywhere.
- 2026-12-30 — A server only reports a newer version. The updater carries the desktop build and would leave a server stopped, so installing from the page waits for an updater of its own.
- 2026-12-30 — Let a signed-in browser make a one-time sign-in link on the server's own page, for that server only and under the same limits. It could already do everything else there. Forwarding to a second server stays refused.
- Paired sign-in needs an explicit reachable server origin. Validate it before reserving a grant, keep CLI loopback for SSH tunnels, and distinguish setup, capacity and clipboard failures.

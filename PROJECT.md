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
- 2026-12-30 — Give each private Linux desktop its own disposable container and virtual display. Use the local prebuilt image without host mounts or external networking. Require a new view after input or pause because a lost response cannot prove an action failed. Verify two desktops, editor contents, cleanup and a lost driver before wiring the Bot tool.
- 2026-12-30 — For installed CLI Bots on headless Linux, reuse live and saved sessions only with matching account, model, role, instructions, tools and folder. Otherwise start fresh with the existing chat handover. Save the new session only after writing its instructions so cancellation cannot leave it uninitialized.
- 2026-12-30 — Match HTTP 403 in Git push diagnostics only with HTTP status context. Git prints the source commit on rejected pushes and IDs beginning with 403 must still use the existing branch-collision handling.
- 2026-12-30 — Bind a private desktop to one active Linux CLI Bot worker turn and its toolbox key. Check the current owner again for every operation, return screenshots only as MCP images, and release the display on stop or completion. Verify all four providers, role restrictions, stale views and cancellation before exposing it through the existing toolbox.
- 2026-12-30 — Keep the existing silence limit for installed server CLI Bots. Count fresh session output and measured child CPU or writes during an open tool. Pause for outstanding questions and cards. Verify quiet work, replayed noise, cancellation and answer handling with a simulated CLI.
- 2026-12-30 — For native headless Linux CLI Bots, count distinct provider events and measured child work during quiet tools. Pause timeout checks for pending answers. Only attribute OpenCode process activity to an exclusive session because multiple chats can share a server. Test stale events, silent tool completion, answer waits and cancellation.

- One-time login plan: keep five hashed grants in WebState so restart revokes them. Exchange browser fragments via CSRF-checked POST, then connect trusted desktop, CLI and Bot delivery and verify all six jobs.
- Generate secrets on the requesting device and register only SHA-256 digests via private CLI IPC or paired desktop transport. Use a new owner-only file for CLI output and keep credentials out of the startup banner. The legacy explicit --web-url command remains compatible.
- Paired desktop Settings copies a fresh link. Authorized Bots can offer a five-minute sign-in button. The click creates the secret locally so neither Bot output nor conversation history receives it. Set FRIDAE_WEB_LOGIN_ORIGIN on the server for paired use.
- 2026-12-30 — Give the headless server's web address a management page at /console and keep the app at /chat, because phones chat through it. Reuse Settings' window and components with another list of pages, Marketplace and plugins included, so there is one copy of each.
- 2026-12-30 — Restart a server by running its program again in the same process, so it returns under any service manager. Keep only hashed browser sessions across restarts. Verify with a real server: working chats named first, waiting for idle, staying signed in and signing out everywhere.
- 2026-12-30 — A server only reports a newer version. The updater carries the desktop build and would leave a server stopped, so installing from the page waits for an updater of its own.
- 2026-12-30 — Let a signed-in browser make a one-time sign-in link on the server's own page, for that server only and under the same limits. It could already do everything else there. Forwarding to a second server stays refused.
- 2026-12-31 — OpenMausBot is the engine behind Bots, and fridae is all the user sees: each project on the server makes its bot, the user talks to it in the project, and the Bots page lists them under OpenMausBot's Chief of Staff. Its own page is never shown. Only on the Linux server, which fetches it by itself at the first start: 800 MB would weigh on every update of the package. A desktop app has Bots only through a linked server. Fridae drives it over its local owner interface, which changes often, so one tested version is pinned. Our own engine (#95 to #100) was reverted: too much to keep up with. Verify with a real bot answering about a file of its project, and the chief passing work to it. See docs/bots.md.
- 2026-12-31 — A Bot's computer is the engine's own per-Bot desktop, in a container. Fridae shows the screen and lends the mouse through `docker exec`, uses the engine's hold so that the Bot waits, and runs a root helper inside so that `sudo` installs work. Start it when its chat is opened, since a start in mid-message took half a minute. Never prepare its image anew while it is there: that makes every desktop an old one. Verify with a real Bot: install a program, and a sign-in by hand on its screen, with a server restart between its question and the answer.
- 2026-12-31 — Bots use fridae's tools at the bots' door with a key that is new at each start, so they run ordinary chats as jobs and are told when one stops.
- 2026-12-31 — A Bot that has routines of its own uses those: OpenMausBot's, Grok Bot's and those of every bot at the bots' door. Fridae's `cronjob` is for ordinary chats and for Bots that are one of the user's AIs or a program on this computer, which have none. One system on top of another confused the user. What an engine routine finds comes as a message with `automation`, by nobody's turn.
- 2026-12-31 — A question's card carries what the engine waits for (`ask`: id, kind, Bot, conversation) and whether the Bot has the answer (`told`). Only the message that answered the card is the answer. A job's report or a queued message never is, and questions survive a restart. Deleting a Bot is on a list until the engine has done it.
- Paired sign-in needs an explicit reachable server origin. Validate it before reserving a grant, keep CLI loopback for SSH tunnels, and distinguish setup, capacity and clipboard failures.

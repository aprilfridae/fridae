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

[Older decisions](docs/decisions.md)

- 2026-12-31 — OpenMausBot is the engine behind Bots, and fridae is all the user sees: each project on the server makes its bot, the user talks to it in the project, and the Bots page lists them under OpenMausBot's Chief of Staff. Its own page is never shown. Only on the Linux server, which fetches it by itself at the first start: 800 MB would weigh on every update of the package. A desktop app has Bots only through a linked server. Fridae drives it over its local owner interface, which changes often, so one tested version is pinned. Our own engine (#95 to #100) was reverted: too much to keep up with. Verify with a real bot answering about a file of its project, and the chief passing work to it. See docs/bots.md.
- 2026-12-31 — A Bot's computer is the engine's own per-Bot desktop, in a container. Fridae shows the screen and lends the mouse through `docker exec`, uses the engine's hold so that the Bot waits, and runs a root helper inside so that `sudo` installs work. Bots are set to the engine's place "browser", which starts nothing: a Bot turns its computer on itself with select_computer, and its conversation is let go of the computer when that goes off. With "vm" it started for every word. Never prepare its image anew while it is there: that makes every desktop an old one. Verify with a real Bot: install a program, and a sign-in by hand on its screen, with a server restart between its question and the answer.
- 2026-12-31 — Bots use fridae's tools at the bots' door with a key that is new at each start, so they run ordinary chats as jobs and are told when one stops. The Chief of Staff runs projects without a Bot in ordinary chats (`follow.rs`): a chat that a Bot started or wrote to is followed, and its end is reported. Never make a Bot that the user did not ask for.
- 2026-12-31 — Bots are project managers: work on the project goes to chats, also small work, unless the user says in so many words that the Bot is to do it. Browser errands are theirs, on their own computer. The user wants them free to talk to at any time. Chats send their project's Bot into the web with `ask_bot`; it does that in a conversation of its own (`talk::errand`), not in its chat. Check changes to these texts with real Bots on Claude, ChatGPT and OpenCode models, and with everyday messages.
- 2026-12-31 — A Bot that has routines of its own uses those: OpenMausBot's, Grok Bot's and those of every bot at the bots' door. Fridae's `cronjob` is for ordinary chats and for Bots that are one of the user's AIs or a program on this computer, which have none. One system on top of another confused the user. What an engine routine finds comes as a message with `automation`, by nobody's turn.
- 2026-12-31 — A question's card carries what the engine waits for (`ask`: id, kind, Bot, conversation) and whether the Bot has the answer (`told`). Only the message that answered the card is the answer. A job's report or a queued message never is, and questions survive a restart. Deleting a Bot is on a list until the engine has done it.
- 2026-12-31 — A Bot's panel takes its place beside the chat in one step behind a short fade: a width that grows rewraps the chat in every frame. Its edge is dragged (320 to 760px, 440px left for the chat; `ui/src/computer/width.ts`) and each browser keeps its own. The header line over the panel is the chat bar's own, drawn on (`lineEnd` in `PullBar.tsx`): an SVG stroke and a CSS box next to each other round differently at 110%. Check it at fractional scales and in WebKit.
- Paired sign-in needs an explicit reachable server origin. Validate it before reserving a grant, keep CLI loopback for SSH tunnels, and distinguish setup, capacity and clipboard failures.
- 2027-01-01 — Group completed notes reads during the turn and keep the individual calls available. One long Markdown file can span many tool calls.
- 2027-01-01 — Keep each turn’s provider, model and effective effort together. Save later picker changes separately for follow-ups. Accept explicit GPT model IDs while the catalog loads so a fresh manager launch keeps its selection.

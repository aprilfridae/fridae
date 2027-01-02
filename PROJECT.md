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

- 2027-01-01 — A Bot runs on the account picked for it in the composer, on every AI (`openmausbot/accounts.rs`), and on no other: the pick stays with the chat, and one that is signed out or removed stops the turn and is flagged in the picker. An account is a provider of its own in the engine that starts the AI's program on that account's folder, so nothing is copied. Two places in the pinned engine are changed for it (`ACCOUNTS` in `guard.rs`): it can be told of such a provider, and never chooses one by itself. Cursor, which the engine doesn't know, is given as an ACP program. Cursor on Linux keeps its sign-in under `XDG_CONFIG_HOME` whatever `CURSOR_CONFIG_DIR` says, so added accounts were all the user's own before. With a new engine version, check both changes with two accounts per AI on a copy of the real engine and compiled or scripted stand-ins: a stand-in engine missed what it chooses unasked.
- 2027-01-01 — Group completed notes reads during the turn and keep the individual calls available. One long Markdown file can span many tool calls.
- 2027-01-01 — Keep each turn’s provider, model and effective effort together. Save later picker changes separately for follow-ups. Accept explicit GPT model IDs while the catalog loads so a fresh manager launch keeps its selection.
- 2027-01-01 — What the user says while an OpenMausBot Bot works goes into its running turn (`try_steer_bot`, `talk::listen_to`), files too, and never stops it. Each message has a `sendId`, so a lost receipt can't make it count twice, and what the engine did not take goes back to the queue. A Bot's file pictures take their turn in the chat's lane: waiting for them held back the next message. Check with a stand-in engine (`talk_tests.rs`) and with real Claude and ChatGPT Bots, since each was wrong in its own way.
- 2027-01-01 — A Bot's screen is filmed by `openmausbot/inside/eyes.py`: a picture only when the X server says that something changed, at most 30 a second, JPEG by libjpeg from shared memory, ended by its stdin. The ffmpeg before it cost three times as much for each picture, a fifth of a core on a still screen, ended by itself under load when two pictures had the same time (a freeze of 1.5 s), and was left behind when the server was killed. It stays as the way out where the helper does not run. Pages take pictures as bytes (`raw=1`) with two calls in turns (`film` in `ui/src/computer/state.ts`), one on a slow line; servers and pages from before still understand each other. Measure what is shown with a clock drawn in the page on the Bot's screen, read after the run: reading pixels while it runs halves the rate.
- 2027-01-01 — What was used (money, tokens, unpriced counts) is shown in Stats only, on the user's wish. The Jobs panel and the context ring show none. The server still counts each request for the limits in Settings. `ui/tests/jobUsage.test.ts` draws both and reads every text and tooltip.
- 2027-01-01 — Connected apps (`openmausbot/apps.rs`, `ui/src/apps`) replaces the App integrations page. Apps are connected by the engine through Composio and only for Bots, since that is the one way it has on a server that needs no developer app per service. The user signs in to Composio once (its "Sign in with Composio"), and the server hands the key straight back to the engine, so it is in no answer, event or log. Never register with OpenMausBot's own managed service: that is for its desktop app and cloud. Verify with the real engine against a stand-in Composio (`OMB_COMPOSIO_API`), on a copy of the engine, and with a real Bot.
- 2027-01-01 — A Bot has the apps the user picked it for and no others, and asks before it sends or deletes (`openmausbot/guard.rs`). To the engine no list means every app, and to delete needs no yes, so a few words of its pinned program are changed at each start. `apps::hold` puts back whatever else changes a Bot's list. Bots' programs start in a mount namespace in which the engine's settings and the files at the top of fridae's private folder are not there. If any of it can't be done, nothing is connected. With a new engine version check every entry of `CHANGES`, that the words still do what they did, and that `outbound` is still asked under Full access.
- 2027-01-01 — What the old integrations page managed keeps a small place, "Earlier connections" under Tools (`settings/Earlier.tsx`), only where there is any and without making new ones, so that nothing set up before can no longer be switched off or removed.
- 2027-01-01 — Request Claude’s public updates with thinking summaries off. Only explicitly labelled updates and ordinary assistant text belong in chat. Block order can hide a standalone answer or publish a private summary. Save a complete reply before the next tool because the tool may run for minutes.

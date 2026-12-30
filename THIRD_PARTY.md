# Third-party material in rbxkit

## Design guides from open-design

These folders under `vault/UI and UX/Skills/` are copied unchanged (Fridae's skill fields added to
each `SKILL.md`'s front matter, its description led by a short label) from https://github.com/nexu-io/open-design (`skills/`), which is licensed
Apache-2.0 (`licenses/open-design-LICENSE.txt`). Folders that carry their own
`LICENSE` file are under that licence instead (MIT); each folder's
`SOURCES.md` or front matter names its upstream author.

- `brutalist-skill`
- `emil-design-eng`
- `minimalist-skill`
- `motion-design`
- `redesign-skill`
- `reference-design-contract`
- `soft-skill`

## Roblox subject guides from roblox-skills

The 22 `roblox-*` subject guides in `vault/Roblox/Skills/` are copied unchanged (Fridae's skill fields added to each
`SKILL.md`'s front matter, with `source` and `licence` naming this origin; `Skills/LICENSE-roblox-skills.txt`) from
https://github.com/EL4CTEO/roblox-skills (version 1.1.2), MIT licensed
(`licenses/roblox-skills-LICENSE.txt`). 22 guides (its `roblox-studio-mcp`
guide is left out because rbxkit's own workflow guide covers the same ground): Luau, architecture,
security, networking, data stores, UI, world building, physics, audio, input,
NPC AI, monetization, testing, performance and more.

## Check-UI

The simulator UI look described in `vault/Roblox/Skills/sim-ui` follows Check-UI
Clean Roblox by diggofun / TemporaryLooker22 (MIT). See
`vault/Roblox/Skills/sim-ui/LICENSE.md`.

## LihFolk Vault V2

The Roblox guides (a trimmed copy: 1,308 notes plus the symptom table, the rigs in `18 Rigs and Skeletons`, the Blender
build scripts in `45 Procedural Blender Assets/scripts`) are no longer in the app: they arrive with the Fridae vault, in
its `Roblox/` folder, where they are credited to LihFolk (its `LICENSE.md` and `Roblox/LICENSE.md`), and Fridae puts them
in `<home>/Knowledge/Roblox` (their licence there as `CREDITS.md`). In the app, `vault/Fridae/Data/roblox_api.json` and `api_overrides.json` (LihFolk's dated
API snapshot, which the code reads) and 12 guides in `vault/Roblox/Skills/` (`lihfolk-*`, `quality-score`,
`roblox-asset-import`, `roblox-blender-modeling`, `roblox-debugging`, `roblox-system-builder`, `roblox-trend-game`,
each `source: LihFolk Vault V2`, `Skills/LICENSE-LihFolk.txt`; with their Luau modules, examples,
scripts and rubrics) are from LihFolk Vault V2 by LihFolk, https://github.com/lihfolk-cy/v2-vault, licensed CC BY 4.0
(`licenses/lihfolk-vault-LICENSE.md`).
Changes: each guide's `SKILL.md` is now `<folder>.md` inside Fridae's one vault; guide text that pointed at the Claude Code plugin's folders now references local Markdown files, and
mentions of LihFolk guides left out (because rbxkit already had one on the subject) point at rbxkit's.
`rbxvault.py` is LihFolk's `_tools/vault.py` search, reading from rbxkit's folders, with rbxkit's section search
added around it. Trimmed from the copy (2026-11): the generated index and router pages `INDEX.md`, `INDEX_SLIM.md`,
`ROUTER.md`, the visual home page `000 Home.md` and the Obsidian `_templates/` (the search replaces them); the LihFolk
plugin's own `Skill - …` notes and `AI Skills Start Here` (they describe that plugin's skills), `Open Questions - Whole
Vault`, and the Concept Sheets note (its images were already left out). Links to removed notes became plain text. The
original is at the link above, and everything removed is in this repository's git history.
Left out: the Obsidian theme, renders and images, the LihFolk UI kit, Figma, asset-pack, council, hook and
benchmark parts, and guides whose subject rbxkit already covered (secure remotes, anti-exploit review,
DataStore safety, performance audit, monetization compliance, UI builder). The LihFolk Asset Pack is not included.

## unslop

`vault/UI and UX/Skills/unslop/` (its guide, `SKILL.md`, and references) is from unslop by Damir Sokolovsky (@heydamir),
https://github.com/heydamir/unslop, licensed CC BY 4.0 (`licenses/unslop-LICENSE.txt`). Changes: an
"In Roblox" section was added near the top; its Node snapshot and story-video scripts and its HTML examples are
not included.

## rea-games

`vault/Coding workflow/Skills/rea-games/` (its `SKILL.md` and the command-line tool in `tool/`: `bin/`, `lib/`,
`package.json`) is from rea-games by Erkam Yaman and contributors, https://github.com/erkamyaman/rea-games
(version 1.1.0), MIT licensed (`LICENSE` in that folder). Changes: a "Setting up (Fridae)" section (copy the tool
into the project, run it with Node) and Fridae's front matter fields; its worked example games, their originals,
docs, tests and plugin files are not included. It needs Node.js 22 or newer, and Playwright with Chromium for
browser games, which it does not install.

## Promo renderer (`promo/`)

- **Subtle** by Refs (refs.video), https://github.com/0xpratzyy/subtle, MIT (`licenses/subtle-LICENSE.txt`,
  "Copyright (c) 2026 Refs (refs.video)"). The eight caption looks in `promo/src/captions/` (punch, highlighter,
  karaoke, bottom, impact, glass, ticket, cinema) and the caption rules in `paginate.ts` (numbers as one token,
  one highlight per page, no page across a cut) are adapted from its styles and scripts; each adapted file
  carries Subtle's copyright line. Changes: rewritten as one component over pages laid out in Node from font
  metrics, tuned for 9:16 promos and platform safe areas.
- **Fonts** in `promo/public/fonts/` (Inter, Montserrat, Poppins, Libre Baskerville, Anton), SIL Open Font
  License 1.1, licence texts beside them (`OFL-*.txt`). Taken from Subtle's `fonts/` (Inter and Montserrat are
  static weights Subtle cut from the upstream variable fonts); the others are unchanged Google Fonts files.
- **Remotion** (`remotion`, `@remotion/*`) is installed by the promo engine, not bundled. Its licence is free for
  individuals, non-profits and for-profit teams of up to 3 people; larger companies need a Remotion company
  licence to use the promo maker (https://www.remotion.dev/docs/license).
- **Mediabunny** (MPL-2.0), installed with the engine, reads clip sizes and lengths in `promo/scripts/render.mjs`.

## Promo engine (downloaded at install, not bundled)

`rbx promo install` (Setup, Connections, Promo engine) downloads these into the engine folder
(the per-user app data folder in the app, e.g. `~/Library/Application Support/Fridae Studios/engine`). Each keeps its own licence.

- **Node.js** (MIT, https://github.com/nodejs/node/blob/main/LICENSE): the portable runtime from nodejs.org,
  checked against its `SHASUMS256.txt`.
- **Remotion**: see above (https://www.remotion.dev/docs/license).
- **Chrome Headless Shell**, downloaded by Remotion (`remotion browser ensure`) to render frames. Chromium is
  under a BSD-style licence plus the licences of its components (https://www.chromium.org/chromium-projects/;
  the full list ships with the browser as `chrome://credits`).
- **Whisper** speech recognition, run with **@huggingface/transformers** (Apache-2.0,
  https://github.com/huggingface/transformers.js) and the **onnx-community/whisper-base.en_timestamped** model
  (MIT, converted from OpenAI's Whisper weights, https://github.com/openai/whisper): word timings for voices
  and song lyrics.
- **kokoro-js** (Apache-2.0, https://github.com/hexgrad/kokoro) with the **Kokoro-82M** voice model
  (Apache-2.0, https://huggingface.co/hexgrad/Kokoro-82M; the ONNX build `onnx-community/Kokoro-82M-v1.0-ONNX`):
  lightweight local voice-over fallback.

## Caramel-2 voice model (`python/rbxcaramel.py`, `python/rbxtts.py`, `app-rs/src/tts.rs`)

- **Caramel-2** by Cloudy Softwares Inc. (https://cloudy.so, https://github.com/naklecha/caramel-2, weights at
  https://huggingface.co/naklecha/caramel-2), licensed Apache-2.0 (`licenses/caramel-2-NOTICE.txt`). Distilled
  from **VoxCPM2** by OpenBMB (Apache-2.0). `python/rbxcaramel.py` adapts Caramel-2's MLX inference code and
  adds a PyTorch backend (CUDA/MPS/CPU) reading the same safetensors weights downloaded on demand into
  `<app_data>/tts/caramel-2/` (not bundled in installers).

## Muse Gadget SDK (`muse/kit/musegadget/`)

Part of Meta's Muse Gadget SDK, `linux/src/musegadget` at commit `decedeb` (29 December 2026), Copyright (c) Meta Platforms,
Inc. and affiliates, Apache License 2.0 (`licenses/muse-gadget-sdk-LICENSE.txt`, and beside the files). It keeps the connection
to the user's Muse and speaks to the Muse app while pairing. Changed: `executor.py` is Fridae's own and does nothing, so the
kit's commands (a shell, files) are not there; the rest is unchanged, and files that are not needed are left out
(`muse/README.md`). When it is used, `uv` fetches `cryptography`, `websockets` and, for pairing, `bless` (MIT) from PyPI. Using
Muse this way is under Meta's Gadget SDK Terms (gadgets.muse.ai/sdk-terms): personal use, with the user's own token and account.

## Knowledge index (`rbxrag/`)

Bundled in the app's tools (each keeps its own licence; the licence files ship inside the bundle with each
package's metadata):

- **FastEmbed** by Qdrant (Apache-2.0, https://github.com/qdrant/fastembed): dense, sparse (bm25) and reranking
  models run locally.
- **qdrant-client** (Apache-2.0, https://github.com/qdrant/qdrant-client): talks to the Qdrant service in Heavy.
  It brings **grpcio** (Apache-2.0), **protobuf** (BSD-3-Clause), **pydantic** (MIT), **httpx** (BSD-3-Clause),
  **h2** (MIT) and **portalocker** (BSD-3-Clause).
- **ONNX Runtime** by Microsoft (MIT, https://github.com/microsoft/onnxruntime): runs the models on the CPU. Its
  third-party notices ship beside it (`onnxruntime/ThirdPartyNotices.txt`).
- **Tokenizers** by Hugging Face (Apache-2.0, https://github.com/huggingface/tokenizers) and **huggingface_hub**
  (Apache-2.0) with **hf-xet** (Apache-2.0): counting tokens, and fetching the models at setup.
- **py-rust-stemmers** by Qdrant (MIT, https://github.com/qdrant/py-rust-stemmers), **mmh3** (MIT),
  **loguru** (MIT) and **tqdm** (MPL-2.0 and MIT): used by FastEmbed's bm25 and its logging.

Downloaded at setup, only when the user presses that step's button, not bundled:

- **Models** from Hugging Face into the app's own `rag/models` folder: `BAAI/bge-small-en-v1.5` (MIT; FastEmbed
  fetches Qdrant's quantized ONNX copy, `Qdrant/bge-small-en-v1.5-onnx-Q`) for Light; `Qdrant/bm25` (Apache-2.0) and
  `BAAI/bge-reranker-base` (MIT) for Heavy.
- **Qdrant** (Apache-2.0, https://github.com/qdrant/qdrant): the release binary, pinned with its SHA-256, into the
  app's own `rag/bin` folder (Heavy).
- **Ollama** (MIT, https://github.com/ollama/ollama): the user's own app in `~/Applications`, installed only when
  none is there (Heavy). Fridae never stops, updates or removes it. Its `mxbai-embed-large` model (Apache-2.0,
  by Mixedbread) is pulled through Ollama.

## Code map (`rbxcodemap.py`)

Every project's code map is built by **Graphify** (https://github.com/Graphify-Labs/graphify, the `graphifyy` package,
version 0.9.123), copyright 2026 Safi Shamsi and the Graphify contributors, Apache-2.0 (`licenses/graphify-LICENSE.txt`,
its NOTICE `licenses/graphify-NOTICE.txt`; parts contributed before its relicensing stay available under MIT,
`licenses/graphify-LICENSE-MIT.txt`). It is bundled in the app's tools and run unchanged, from the code alone (no AI):
Fridae's own parts are the Luau pass before it (Luau made readable by its Lua reader) and the Roblox links after it
(requires, remotes). The app calls the feature "Code map": it is not an official Graphify product, and Graphify's name
and logo are not used in the app. Graphify brings:

- **tree-sitter** (MIT, https://github.com/tree-sitter/py-tree-sitter) and one reader per language, each MIT
  (`tree-sitter-lua`, `-python`, `-javascript`, `-typescript`, `-go`, `-rust`, `-java`, `-c`, `-cpp`, `-c-sharp`,
  `-ruby`, `-php`, `-swift`, `-kotlin`, `-scala`, `-groovy`, `-objc`, `-julia`, `-verilog`, `-fortran`, `-bash`,
  `-json`, `-powershell`, `-zig`) except `tree-sitter-elixir` (Apache-2.0).
- **NetworkX** (BSD-3-Clause, https://github.com/networkx/networkx), **RapidFuzz** (MIT,
  https://github.com/rapidfuzz/RapidFuzz) and **PyYAML** (MIT).

Each package's licence ships inside the bundle with its metadata.

## Ideas

The promo maker borrows ideas, not code, from **OpenMotion** by nexu-io (Apache-2.0,
https://github.com/nexu-io/openmotion): a recipe file for each video (its Motion.md) that the agent writes and
the engine renders; and from **Short Video Maker** by gyoridavid (MIT,
https://github.com/gyoridavid/short-video-maker): scenes as the unit of a video, captions timed with Whisper,
and a free local Kokoro voice.

The OpenCode chats (`app-rs/src/opencode.rs`) follow the design of **t3code**'s OpenCode 2.x provider by T3 Tools Inc.
(MIT, https://github.com/pingdotgg/t3code): one `opencode serve` per app run on 127.0.0.1 behind a random password,
and the order of its calls (session, tool servers, prompt, event stream, interrupt). No code is copied; the Rust
client was written against OpenCode's own API description.

## T3 Code

Parts of the app's window (`ui/index.html`) are adapted from T3 Code, https://github.com/pingdotgg/t3code,
MIT licensed (`licenses/t3code-LICENSE.txt`):

    Copyright (c) 2026 T3 Tools Inc.

Rewritten from its React and Tailwind source as plain HTML, CSS and JavaScript:

- **Inline HTML** (`ui/src/chat/htmlPreview.ts`, `htmlDocument.ts`) adapts the sandboxed frame, sizing and
  message handling from T3 Code's `HtmlRenderFrame.tsx` and `BrowserDocumentFrame.tsx`.
- **Settings**: the window's layout (a list of pages, a header that says where you are, pages of titled groups whose
  rows hold a setting and its control), and the switch, button and field shapes. From `apps/web/src/components/settings/` (`SettingsSidebarNav.tsx`,
  `settingsLayout.tsx`, `SettingsGroup.tsx`, `ThemeSettings.tsx`, `ThemeWireframe.tsx`),
  `apps/web/src/components/AppRouteModal.tsx` and `apps/web/src/components/ui/`.
- **Themes**: the Graphite, Moss, Tide, Clay and Lilac palettes (light and dark), each with every colour role T3 Code
  gives it (the sidebar and its rows, the user's messages, code, control fills, error and warning tints), and the way
  a palette's colours become the page's variables. From `packages/shared/src/themePalettes.ts`,
  `apps/web/src/themePalette.ts` and `apps/web/src/index.css`. The palettes are renamed here; Fridae's own theme is
  not from T3 Code, and T3 Code's branded "T3 Chat" theme is not taken.
- **Theme swatches**: the round light and dark swatch of each theme in Settings, Appearance (the theme's background
  with blurred glows of its accent and send colours), the ring and the sun or moon on the one in use. From
  `apps/web/src/components/settings/ThemePreviewCircles.tsx`, `ThemeSettings.tsx` and
  `packages/shared/src/themePreview.ts`.
- **Stopped turns**: a stopped or cut-short turn as a hairline across the chat with the word in its middle. From
  `apps/web/src/components/chat/TimelineSystemDivider.tsx`.
- **Glass**: the blurred, see-through surfaces of menus, pop-ups, the message box and the project panel. From the
  `surface-glass`, `dropdown-glass`, `dialog-glass` and `dialog-backdrop` utilities in `apps/web/src/index.css`.
- **Usage**: the Usage window and the limit bars (how much is left, the even-pace line and the pace mark, when a limit
  starts again). From `apps/web/src/components/usage/` (`UsagePage.tsx`, `UsageLimits.tsx`) and
  `packages/shared/src/usageLimits.ts` and `usageLimitsCopy.ts`.
- **Sidebar**: the project rows (a folder icon, the name, a dot and count for what waits, a pen for a new chat on
  hover, the arrow at the end that turns as the project folds) and the chat rows under them (lined up with the
  project's name, newest first). From `apps/web/src/components/Sidebar.tsx` and `Sidebar.logic.ts`
  (`ui/src/sidebar/`). Folding each project on its own, several open at once, a folded one still listing the chat in
  front, follows its `projectExpandedById` (`ui/src/sidebar/fold.ts`, `model.ts`); dragging a project to another place
  (a few pixels before it starts, the others sliding out of its way, the list scrolling at its edges, Escape putting it
  back, the click that ends it opening nothing) follows `Sidebar.pointer.ts` (`ui/src/sidebar/drag.ts`). The three
  boxes (Games, Programs, Websites) are Fridae's own.
- **Message box controls**: the 28px ghost controls under the words, the round send button, the menus' rows (tick
  at the end, a faint fill on the chosen one) and the model picker (the AIs as logos in a narrow rail with a bar by
  the chosen one, a search over the models, a row per model, effort in a column of its own). From
  `apps/web/src/components/chat/` (`ComposerControl.tsx`, `ComposerPrimaryActions.tsx`, `ProviderModelPicker.tsx`,
  `ModelPickerContent.tsx`, `ModelPickerSidebar.tsx`, `ModelListRow.tsx`, `ComposerModelEffort.tsx`) and
  `apps/web/src/components/ui/` (`menu.tsx`, `popover.tsx`, `combobox.tsx`). In `ui/index.html` and
  `ui/src/chat/Composer.tsx`.
- **App toolbox** (`app-rs/src/app_mcp/`, the toolbox rows and approval card in `ui/src/chat/`): a port of T3 Code's
  app-control MCP server at commit 9ceb8bfb: its streamable-HTTP admission (`McpHttpServer.ts`), per-chat credentials
  (`McpSessionRegistry.ts`), access rules (`McpToolAccess.ts`, `threadAccess.ts`, `delegatedTaskModes.ts`), deferred
  tools (`McpToolExposure.ts`), stdio bridge (`AcpMcpStdioBridge.ts`), tool names and descriptions (the toolkits),
  agent instructions (`orchestrationInstructions.ts`) and tool-row labels (`t3McpToolPresentation.ts`), with "thread"
  read as "chat". The Allow/Don't card is Fridae's own, its waiting modelled on T3 Code's `request_secret`.
- **Palette, shortcuts, search, find and changes** (`ui/src/palette/`, `ui/src/chat/Find.tsx`, `ui/src/changes/`):
  the keyboard shortcuts follow T3 Code's defaults (`packages/shared/src/keybindings.ts`, how "mod" is read and keys
  are written in `keybindingMatching.ts` and `apps/web/src/keybindings.ts`); the Command+K palette's groups, their
  order and how many of each show (`CommandPalette.logic.ts`), and its match scoring's tiers
  (`packages/shared/src/paletteSearch.ts`); find in a chat (`ThreadFindBar.tsx`, `threadFind.ts`,
  `threadFindHighlights.ts`); and the changes view's turn snapshots and per-file folds (`CheckpointService.ts`,
  `GitVcsDriver.ts`, `CheckpointDiffQuery.ts`, `DiffPanel.tsx`), which in Fridae come down from the top of the chat
  instead of in from the side.

Not taken: T3 Code's name, wordmark, logos, icons, artwork and its own branded theme, which its `TRADEMARK.md` keeps
out of the MIT licence. Fridae is not affiliated with or endorsed by T3 Tools Inc. The icons in these windows
are drawn for Fridae.

## The front end's screens (`ui/src`, `ui/app.js`, `ui/graph3d.js`)

- **Preact** 11.2.0 by Jason Miller and contributors, https://github.com/preactjs/preact, MIT
  (`licenses/preact-LICENSE.txt`, also `ui/vendor/preact/LICENSE`). `ui/vendor/preact/` is a trimmed copy of the npm
  package `preact`: the built `preact`, `preact/hooks` and `preact/jsx-runtime` modules, their type files,
  `package.json` and the licence; its other add-ons, sources and source maps are left out. It is bundled into
  `ui/app.js`, which ships with the app.
- **esbuild** 0.28.2 by Evan Wallace, https://github.com/evanw/esbuild, MIT (`licenses/esbuild-LICENSE.txt`).
  `tools/esbuild.exe` is the unchanged Windows program from the npm package `@esbuild/win32-x64`. It bundles
  `ui/src` into `ui/app.js` and `ui/app.css` when the app is built (`ui/build.py`); it is not part of the built app.

Both were checked against the npm registry's sha512 when they were added (2026-11-26).

- **Three.js** 0.187.0 by the three.js authors, https://github.com/mrdoob/three.js, MIT
  (`licenses/three-LICENSE.txt`, also `ui/vendor/three/LICENSE`). `ui/vendor/three/` holds its built modules
  `three.module.js` and `three.core.js` and the add-on `addons/OrbitControls.js`, unchanged. They are bundled with
  Overview's 3D views (`ui/src/graph3d`) into `ui/graph3d.js`, which ships with the app and is loaded the first time
  a 3D view opens.

- **pele** 1.13.0 by kepano (Obsidian), https://github.com/obsidianmd/pele, MIT
  (`licenses/pele-LICENSE.txt`, also `ui/vendor/pele/LICENSE`). `ui/vendor/pele/pele.js` is the npm package's built
  module `dist/pele.js`, unchanged (sha512 checked against the npm registry when it was added, 2026-12-11). It draws
  the Mermaid diagrams in chat replies (`ui/src/chat/diagram.ts`) and is bundled as its own chunk under `ui/chunks/`,
  which ships with the app and is loaded the first time a reply holds a diagram.

## Icons from the Noun Project

Seven icons in the sidebar's foot (`ui/src/sidebar/Foot.tsx`) and chat top bar (`ui/src/ui/icons.tsx`) are from the Noun Project (https://thenounproject.com),
used under Creative Commons Attribution (CC BY 3.0), their makers' credit lines taken off the drawings and kept here:

- Chat: "chat" by NAPISAH, from the Noun Project (icon 7131528)
- Shorts: "Video" by Pandu Bramantyo, from the Noun Project (icon 8366835), cropped to the symbol and colored to match the theme
- Changes: "change" by Adrien Coquet, from the Noun Project (icon 1766505)
- 3D Overview / Knowledge: "Info" by Paul Jessop, from the Noun Project (icon 1929135)
- Usage: "graph chart" by Saeful Muslim, from the Noun Project (icon 1258526)
- Settings: "Settings" by Win Ningsih, from the Noun Project (icon 8502052)
- Agents: "agent" by Singlar, from the Noun Project (icon 6892250)

## Ideas from cloudroom

How Fridae moves a chat to another of the user's computers (checked first, held for the whole move under one id,
replay-safe, files verified and what they replace kept aside, the AI told what moved) follows the design of
cloudroom's Teleport (https://github.com/davidondrej/cloudroom, Apache-2.0). No code or text was copied: Fridae's is
its own, written for its own move (`app-rs/src/agents.rs`, `app-rs/src/project_copy.rs`, `ui/src/remote/move.ts`).
Carrying each AI's own conversation along (`app-rs/src/carry.rs`) follows the same design; one rule there is ported
closely from cloudroom's `core/src/sync/files.py`: a Codex rollout's `runtime_workspace_roots` are mapped to the new
working folder and another system's roots dropped, never left empty (`moved_roots`), rewritten in Fridae's own code.

## agy-fast

`agy-fast/` (its built `dist/mcp-server.mjs`, `dist/session-start.mjs`, `rules/AGENTS.md`, `plugin.json`, `mcp_config.json`, `hooks.json`, and `LICENSE`) is from `agy-fast` 0.3.4 by INK-Q, https://github.com/INK-Q/agy-fast, licensed MIT (`agy-fast/LICENSE`). `agy-fast/fridae-guard.mjs` is Fridae's own stdio proxy around `dist/mcp-server.mjs` enforcing `paths::app_secrets()`, `paths::app_protected()`, and workspace boundaries.

## Optional Supertonic 3 narration

The Shorts engine uses [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) 2.0.4
(Apache-2.0) and its native ONNX Runtime binding. The optional English voice
path downloads the [Supertonic 3](https://huggingface.co/Supertone/supertonic-3)
int8 pack from the sherpa-onnx tts-models release. Supertone distributes the
model under the [OpenRAIL model licence](https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE).
The MIT notice inside the archive covers software. See the model licence for
use restrictions. Weights are not included in this repository.

## Offline API pricing and cost modes from ccusage

Fridae's built-in offline model pricing table, model-ID normalization rules, and cost-mode logic
(`app-rs/src/pricing.rs`) adapt the design and pricing catalog from **ccusage** by ryoppippi and
contributors, https://github.com/ccusage/ccusage (https://ccusage.com/guide/cost-modes), licensed
MIT (`licenses/ccusage-LICENSE.txt`, Copyright (c) 2025 ryoppippi). None of ccusage's Rust crates
are vendored; Fridae maintains its own compact offline table updated with each release.

## GitHub webhook examples (tests only)

`app-rs/tests/github/*.json` are example payloads from https://github.com/octokit/webhooks, licensed MIT
(Copyright (c) 2018 Gregor Martynus, `app-rs/tests/github/LICENSE.md`). They are not part of the app.

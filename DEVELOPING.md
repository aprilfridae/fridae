# rbxkit

A toolkit that lets an AI agent build Roblox games properly: model in Blender
and check the result, draw VFX textures, build and capture visual effects
frame by frame, render item icons, animate rigs, and run real playtests.

It works with **any agent that supports MCP servers** (Claude, Cursor, Codex,
Gemini CLI, Windsurf and others). Nothing here needs an account or a
subscription, and all of it is readable source.

## Set up (about two minutes)

You need:

1. **Python 3.9+** from python.org (tick "Add python.exe to PATH").
2. **Blender** from blender.org (any recent version).
3. **Roblox Studio**, with its MCP server turned on and connected to your
   agent (Studio > Assistant settings). That is what lets the agent see and
   edit your place; rbxkit adds everything around it.

Then unzip this folder somewhere permanent and double-click **`install/install.bat`**
(or run `python python/install.py`). It installs the required Python libraries
(`numpy`, `pillow`, `opencv-python`, `fastembed`, `graphifyy`), finds
Blender, and connects rbxkit to the agents it finds on your computer. Restart
your agent afterwards.

For an agent it did not find, add this MCP server by hand (the installer
prints the exact lines for your computer; `python python/install.py --print` shows
them again):

```json
{ "mcpServers": { "rbxkit": { "command": "python", "args": ["<this folder>/python/rbxkit_mcp.py"] } } }
```

Check everything at any time with `rbx doctor`.

## The desktop app

The chat window is a Rust program in `app-rs` (a native WebView2 window showing
`ui/index.html`). It runs Claude Code with the rbxkit and Roblox Studio tools
attached and shows the images they return. The tools stay in Python: the window
starts them as `fridae-cli.exe --mcp` and `fridae-cli.exe --rbx`. `packaging\build_exe.bat`
(or `python packaging/build_app.py`) builds both and puts them in one folder; it needs
Rust and PyInstaller. On a Mac, `python3 packaging/build_mac.py` builds
`build-out/Fridae-macOS.dmg` the same way. The packaged app needs no Python or Rust installed; it keeps
its output in `Documents/Fridae Studios/work`.

**Roblox is an add-on.** A project's kind is "plain" or "game" (a Roblox game: the stored word stays "game"),
set by the user in the project's settings or, when unset, found in its folder (`projects::looks_roblox`: .rbxl or
.rbxlx files, a Rojo project, wally/rokit/aftman.toml, .luau under src, or src/.manifest.json). A new project is
plain. Only a Roblox project's chats get the Roblox part of the instructions (`text/roblox.txt` with routing.txt,
`text/project.txt`), Roblox Studio's tool server, the Roblox rbxkit tools (`RBXKIT_ROBLOX=1`; `rbxkit_mcp.ROBLOX_TOOLS`
are left out otherwise), Studio's selection note, Studio's side of checkpoints and Studio mode's place rules
(`text/studio_roblox.txt`); every other chat, and a chat with no project, gets the general instructions
(`text/system.txt`, `text/plain_project.txt`, `text/studio_plain.txt`). A swarm member, which works in a copy, goes by
its swarm's project (`agents::roblox_for`). A project's notes file is PROJECT.md; a lone GAME.md is renamed to it when
the project is opened (`projects::adopt_bible`) and read until then (`rbxpaths.bible_path`).

**The name.** The app is called Fridae (`paths::APP`: the window title, the copy, the program `Fridae.exe`,
`dist/Fridae`, `Fridae.app`). Its data folders keep the old name, Fridae Studios (`paths::DATA_DIR`,
`rbxpaths.HOME_DIR`): `Documents/Fridae Studios`, `%APPDATA%\Fridae Studios`, `~/.local/share/Fridae Studios`, the
Mac's `Application Support/Fridae Studios`, so nothing a user has moves. The updater accepts a release holding either
`Fridae.exe` or the old `Fridae Studios.exe` (`update::program_in`), and `publish.py` puts a copy of the program under
the old name in the zip so copies from before the rename can update themselves. Kept on purpose: the Studio plugin's
file name (`FridaeStudios.rbxmx`, so the installed plugin is replaced, not doubled), the Codex config marker
(`# fridae-studios:begin`), the git author email and the Mac bundle id.

## Front end

The window's page is moving from one vanilla file to Preact components in TypeScript, one screen at a time
(`docs/superpowers/specs/2026-11-26-preact-move-design.md`). Until the last screen has moved, both live side by side.

Where things live:

- `ui/index.html` - the old page: the chat (its bar, the conversation, the message box, the team board), Promos, New
  project and the project panel; the page's shell; and the shared CSS (variables, themes, buttons, fields, switches,
  the windows' frame).
- `ui/src/main.tsx` - the new screens' way in. It sets `window.fridae`: `mount(name, el, props)`, `store`, `zoom`,
  `setHost`, and what the old page still needs of a moved screen (`windows.openSetup/closeSetup/openUsage/closeUsage`,
  `settings.show`, `usage.load/soon`, `ai.*`, `skills.open/count`, `overview.stats`).
- `ui/src/store.ts` - what the page knows, in one place: `store.get()`, `store.set(patch)`, `store.subscribe(f)`,
  and the `useStore(selector)` hook a component reads it with. The old page writes into it where it already receives
  data: `reviewToStore()` after `loadReview`, `statusToStore()` in `refresh()` (the app's status, with its limits
  and settings; a new object only when it changed), `ghToStore()`, `savedToStore()`, the promo engine's row, text
  size and the theme; and for the sidebar and Overview `sideToStore()` (`nav`: the page, project and chat in front;
  `chats`: every open chat as plain values, an unchanged one being the same object as before; `projects`),
  `teamsToStore()` (each Lead's team), `stepsToStore()` (the steps each chat has taken, only while Overview is in
  front) and what is not connected. `cell(value)` is the same thing for one screen's own data.
- `ui/src/host.ts` - what the new screens ask of the old page (`refresh`, `say`, `setTheme`, and where a press in the
  sidebar or the graph goes: `showProject`, `openChat`, `openChatById`, `openInReview`, `setView`, ...): the old page
  hands these over once with `fridae.setHost({...})`, and a screen reaches the old page no other way.
- `ui/src/screen.ts` - changing screens (Chat, Overview, Settings, Usage, Promos) is one motion for all, "rise into
  place" (picked from seven mocked ways, 2026-11-30): `goScreen(change)` makes the change, then sets `data-slide` on
  the page for 760 ms. The new page rises 10px as it fades in, and the new list arrives row by row, top to bottom,
  each row 28 ms after the one above (`number()` gives each row of `ROWS` its `--i`, again a frame later for a list
  drawn after the change; past 12 rows they come together). index.html's "changing screens" has the motion. Only
  transform and opacity move, so it stays smooth in the Mac's web view while the new screen is still being set up (a
  view transition, which pictures the whole window first, stuttered there). `windows.ts`, Foot.tsx's `toPage` and
  index.html's `setView` go through it. Nothing passes over anything else meanwhile: while `data-slide` is set, each
  sidebar (`#side`, a screen's `.st-nav`) clips to its own width and lies over the page.
- `ui/src/windows.ts` - Settings and Usage take the window: the sidebar turns into their list (an empty 48px row at
  its top, no way back there) and their page takes the chat's place: `openSetup`, `closeSetup`, `openUsage`,
  `closeUsage`. The sidebar's foot stays in sight and live under them (their list stops at `--foot-h`, which
  `Foot.tsx` measures; the window lets the pointer through there), and its switch (the control center) is how they
  are left. The rest of the page behind goes inert; the keyboard's way back is still the old page's `panelOpened`
  and `panelClosed`, which its project panel shares (that one inerts the whole page, foot too). The old page's own
  callers go through `fridae.windows`.
- `ui/src/layout.css` - where things sit when the window has room, after Apple's layout guidelines: the shared margin and
  the one 760px column, the sidebar with its navigation first, and what a window 480px high or less gives up. All of it
  is behind `html.desk`, which `sidebar/CompactNav.tsx` keeps: the window is wider than 640px and not a phone's
  (`index.html` asks the same before the first paint). Phones and narrow windows keep their own layout, and
  `ui/tests/layout.test.ts` fails on a rule outside that switch. The panel buttons are only their icons, as high as
  the search box under them: no box, no line, no highlight (`.slide-mark` is for phones). The open panel's icon is
  `--text`, the others `--icon`, so nothing but colour says where you are: keep the two well apart.
- `ui/src/api.ts` - `api(path, body)`, the same call to the app's server the old page makes. `ui/src/util.ts`: `ago`,
  `fmtTokens`, `post`. `ui/src/ai.ts`: the AIs and signing in to them (the words and the presses), used by Settings
  and, through `fridae.ai`, by the old page's model picker.
- `ui/src/ui/` - small pieces every screen may use: `SettingsRow`, `Group`, `Switch`, `Segmented`, `Field`, `More`,
  `Press` (a button greyed while its press runs), `Row` (`DotRow`, `ListRow`), `icons`, and `memo` (a component drawn
  again only when a prop changed).
- `ui/src/<screen>/` - one folder per screen: its components and its own `.css`.
  - `review/`: `Review.tsx` (the screen), `Tabs.tsx`, `ItemsBox.tsx`, `PictureItem.tsx`, `PlainItem.tsx`, `Card.tsx`
    (a thing's box and its buttons), `Lightbox.tsx` (a picture shown large, also used by the chat's pictures),
    `model.ts` (what to show, worked out from the store) and `review.css`.
  - `settings/`: `Settings.tsx` (the window: the list of pages, the header; no search of its own, Command+K finds a setting), `nav.tsx` and
    `state.ts` (the pages, which one shows, what a page does when it comes into view), one file per page (`General`,
    `Appearance`, `Connections`, `Experts`, `Permissions`, `Images`, `Skills`, `Knowledge` with `Rag` and
    `Submissions`, `Chats`, `Guide` with `guide-data.ts`, `About`), `skills-data.ts` (what Skills and Knowledge know
    and every press on them) and `Cards.tsx` (the decision and clash cards).
  - `usage/`: `UsageWindow.tsx` (the list of AIs in the sidebar's place, and the page: every AI together, or one AI),
    `Charts.tsx` (a limit as a ring, the last 14 days as columns, in the theme's accent), `Bars.tsx` (an account's
    limits as bars), `limits.ts` (the limits worked out from `status.limits`, in any of its three shapes) and
    `usage.ts` (today's tokens and the last 14 days', the AI shown, the AIs listed).
    Each has its own CSS (`settings/settings.css`, `usage/usage.css`).
  - `sidebar/`: `Sidebar.tsx` (the empty head the Mac's window buttons sit in, the list, the foot; `SideOver`: the menu and the dialog, drawn over the page),
    `List.tsx` (the list and its keys), `rows.tsx` (one small component per kind of row, each a `memo`), `model.ts`
    (the rows as plain values, worked out from the store), `fold.ts` (whose experts are shown, which projects are
    open and which boxes folded, kept on this computer), `order.ts` (the order the user dragged each box's projects
    into, and the boxes themselves), `drag.ts` (dragging a project, or a box by its heading; Alt+↑/↓) and `ease.ts` (a list easing open and shut), `ProjectMenu.tsx` (the right-click menu of every row: project, chat, expert, No project), `Rename.tsx` (a project's or a chat's name, typed where it stands), `DeleteProject.tsx` (the one question before a project is deleted, from its menu and its panel), `DeleteChat.tsx` (a chat or expert, here or on another computer, to Deleted), `Foot.tsx` (the
    update button, the control center: one switch of the app's places, Chat, Overview, Settings, Usage and, while a
    game is in front, Promos at the end, which grows in and shrinks away; the one in front lit; there is no other
    switch of places, none in the top bar, which only says where you are; then the dot), `Grip.tsx` and `width.ts` (the width: the handle, and
    Settings' three widths), `team.ts` (a team's words) and `sidebar.css`.
  - `promos/`: a game's Promos, laid out as Settings is. `PromoNav.tsx` is the sidebar's list while Promos is in front
    (New promo, Making now, the finished promos by day; the pick is `promoPick` in `lib.ts`), and `Promos.tsx` the
    page of what is picked: a promo (video, caption, check, Download), one being made (its chat's state), or New promo
    (one box for the brief with its clips attached at its top). `lib.ts` keeps the library, the promo chats and the
    form; `engine.ts` the promo engine's state; `promos.css` the list and the page.
  - `overview/`: `Overview.tsx` (the top line, the "?" key, the graph's place), `graph.ts` (the chats' graph in 3D:
    what to show, its colours and names, what a press opens), `mode.tsx` (which map is in front, Chats or Knowledge,
    kept in localStorage), `OvNav.tsx` (the sidebar's list while Overview is in front: the two maps, then the
    Knowledge map's categories, each flying the map to it), `Knowledge.tsx` (the Knowledge map: the search box and the note beside it) and
    `kmap.ts` (its drawing), `load3d.ts` (fetches `ui/graph3d.js` the first time a 3D view is in front) and
    `overview.css`.
  - `graph3d/`: Overview's 3D views, bundled apart into `ui/graph3d.js` with Three.js (`ui/vendor/three`).
    `space.ts` (one view: the points and lines, each one geometry, the camera and its controls, the names over it,
    drawn only while something changes), `layout.ts` (the 3D force layout, an octree for the pushes, cooling to
    rest) and `look.ts` (the groups' colours and the glow). It keeps no state of the app's: `overview/` hands it
    what to draw. Kept fast for a vault of 1,400 notes and 24,000 links: only the lines with any light are drawn
    (packed on `looked()`), each nebula wisp's size is worked out at most three times a second and once at rest
    (a quick select, not a sort), the dark sky's twinkle is 25 frames a second on a timer (not every screen
    refresh, while anything that asks for a frame, the wheel too, is drawn at once), and a sharp screen draws
    without MSAA. The wheel zooms in `space.ts` (Three.js's own zoom is off): each turn moves where the camera is
    going and each frame glides most of the rest of the way. The Knowledge map keeps where its notes came to rest
    (`localStorage` `fridae.kmap.rest`, by path), so it opens already settled; only new notes find their place.
    A frame drawn only for the twinkle leaves the names where they are (they are laid out again at most every
    quarter second then).
  - The README's screenshots (`docs/screenshots/`) are of `tests/remote-page/mock.py` run with `MOCK_DEMO=1`
    (made-up projects, chats, plan limits and two weeks of usage from `tests/remote-page/demo.py`) and `MOCK_KNOWLEDGE=vault`, at 1440x900 and
    twice the pixels, so nothing of anyone's real work is shown. The moving ones (`.webp`) are recorded by
    `tests/remote-page/clips/`: a headless full Chrome (`--headless=new --use-angle=metal`, since the headless shell
    can't draw the 3D maps) driven over its debugging port, with a drawn cursor that glides to what it clicks
    (`cdp.mjs`). Each scene script (`chat.mjs`, `map.mjs`, `settings.mjs`, `palette.mjs`) records the page's frames
    with their times and marks when each click starts; `film.py DIR OUT.webp SCENE --start S --quality 72` puts the
    frames in a rounded window on a dark backdrop and moves a camera along the bezier keyframes `scenes.py` gives
    for that scene, starting and ending on the whole window so the loop has no seam. No text is added. `stills.mjs`
    takes the stills. Animated WebP, not GIF: with the camera moving every pixel changes, and a GIF was 2 to 3
    times the size in 256 colours. Each frame is kept whole (no see-through patch over the frame before: Safari
    and macOS drew those as black squares while the camera moved). With `MOCK_DEMO=1`, a message sent in a chat is answered by `demo.reply` (steps
    ticking by, then a reply), and the mock shows the app's real version.
  - Idle cost, kept low on purpose: `index.html`'s `refresh()` shares one `/api/status` ask among calls that come
    close together and paints nothing when the answer did not change; it, the Review poll, usage and the paired
    computers' poll all rest while the window is hidden. `loadReview` keeps a project's object when its answer is
    the same, so nothing redraws. In the app, Studio's `pgrep` is kept 60 s (`plugin.rs`), the request watchers
    (`team.rs`, `promo.rs`, `studio_undo.rs`, `studio_watch.rs`) look every 0.7 s only while a chat works and every
    2.5 s otherwise (`agents::watch_nap`), `studio_watch` reads only the projects' paths (`projects::paths`), a
    failing usage-limit probe backs off (30 s doubling to 5 min) and the search helper's model check reads a note
    (`rbxrag/models.py` `.present/`) instead of loading fastembed each time.
  - `remote/`: the user's other computers. `route.ts` (a chat there is `<machine>~<id>`, a project `<machine>~<path>`,
    its chats of no project `<machine>~`; `api()` sends a call naming one to `/m/<machine>/...` with the bare id and
    puts the prefix back on the answer and on that computer's events), `remote.ts` (the paired computers, one
    long-poll each with backoff while offline, their projects and saved chats added to this computer's, their status
    for the AI chip), `Machines.tsx` (the chip left of the AI chip), `Pair.tsx` (pairing, a group in Settings › Other computers since 2026-11-30: it was a dialog over the chat; the chip's "Pair a computer…" now opens that page) and `remote.css`.
    Checked by `tests/remote-page/run.sh`.
  The sidebar is drawn again often while agents work, so its rows are keyed and each is a `memo` of plain values: a
  step touches the one row it changes. The graph asks for a frame only while Overview is in front, the window can be
  seen and something moves or pulses (`fridae.overview.stats()` counts them); with less motion asked for, none.
  The old page keeps what must run before anything is drawn: the themes and `applyTheme` in the page's head, text
  size and the sidebar's width.
- `ui/app.js`, `ui/app.css` - the bundle `index.html` loads (`server.rs` serves both), and `ui/graph3d.js`, the 3D
  views and Three.js, which app.js imports the first time Overview's graph or Knowledge map is in front. Built
  files, but committed: the Mac build bundles nothing and ships them as they are.
- `ui/vendor/preact/` - Preact (its built modules are in `dist/` folders, which `.gitignore` lets through here
  only), and `tools/esbuild.exe` - the bundler. No Node, no npm, nothing downloaded.

On a Mac there is no `tools/esbuild.exe`, but the promo renderer's packages hold esbuild for macOS (the same 0.28.1,
which makes byte-for-byte the same bundle): put it first on PATH and `ui/build.py` uses it, nothing downloaded:
`PATH="$PWD/engine/renderer/node_modules/@esbuild/darwin-arm64/bin:$PATH" .venv/bin/python ui/build.py`.

To change a screen: edit its files under `ui/src`, run `python ui/build.py` (or `python ui/build.py --watch` while
working), reload the window, and commit `ui/app.js` and `ui/app.css` (and `ui/graph3d.js`, for a change to `ui/src/graph3d`) with
the change. The legacy inline script has moved from `ui/index.html` into `ui/src/app/`; `tsc -p ui/tsconfig.json --noEmit`
type-checks the UI (run in CI alongside `ui/build.py` and `git diff --exit-code`). `build_app.py` bundles again
before its page check and stops if the bundling fails; that check loads the page with `app.js` in a headless browser
and refuses a page whose `window.fridae` or core DOM fails to mount.

To move a screen: write it under `ui/src/<screen>/`, add it to `screens` in `main.tsx`, put what it needs into the
store's `State` and have the old page write it there, add to `host.ts` what it needs the old page to do, call `fridaeDo((f) => f.mount("<screen>", element, props))`
where the old page painted it (`fridaeDo` waits until `app.js` has loaded, which is just after the old script), move
the screen's own CSS to its `.css`, and delete its old code from `index.html`. Use the page's existing classes and
CSS variables; no component library, no CSS framework. `app.css` is loaded after the page's own styles, so a rule
that moves now wins over a rule of the same weight left in `index.html`: move the rules that go together (a media
query's part for that screen too), and leave what other screens share where it is.

### A new page under an open one (LAN UI Sync)

The files of an open page can be replaced at any time. A desktop copy takes the paired server's page every 5 seconds
(`app-rs/src/ui_sync.rs`, into `private_dir()/ui-live`), and a server watches its own `ui` folder. Both then send
`ui_updated`, and the page loads itself again. Fridae itself is not restarted.

- **A file whose name stays is asked for by its content** (`app.js?v=<start of its SHA-256>`; `name_by_content` in
  `ui/build.py`, also for `app.css`, `themes.js` and `graph3d.js`). WebKit, so the Mac app, takes a script it still has in memory
  without asking the server, in a page that was just loaded again too, whatever `no-cache` says. It ran the old code beside the
  new styles, the chunks that code asked for were gone, and presses did nothing until the app was restarted (seen in
  Playwright's WebKit, 2026-12-26; Chromium asks). Never load such a file by its bare name.
- **It goes at a quiet moment** (`ui/src/app/fresh.ts`, `inHand`): not under a press, within two seconds of a key, with a
  recording or an unsent file in the message box, or with words in another field or a selection (those two for five minutes).
- **It comes back to where the user was**: `keepPlace` on `pagehide`, `takePlace` in `bootView`: the chat, the place in it,
  the view, open Settings or Stats. Drafts are kept by the message box.
- **News can be missed**, while a page loads or in a lost stretch of events. `checkFresh` compares the page's own version with
  `/api/ui-sync/manifest` after the start, after such a stretch and when the window is seen again. A version is tried once.
- **The version before stays** in `ui-live.prev`, for its chunks alone, until the next one. A chunk that is gone all the same
  loads the page again (`ui/later.tsx`), and says so if that did not help.
- A server's `ui` folder may be replaced whole or written file by file: pages hear of it once it is what its `manifest.json` says.

### The chat (`ui/src/chat/`)

The bar over the tabs, the bar above the conversation, the conversation and the message box. `index.html` keeps two
empty elements for it (`#top` and `#chat-main`), mounts `chat-top` and `chat` into them, and reaches it through
`fridae.chat` (`index.tsx`).

- **Who keeps what.** A chat's state (`pane(id)`: its name, AI, project, `busy`, `now`, `last`, the experts it
  started) is still made and listed by `index.html`, because the sidebar and the Overview read it. Its conversation
  is `p.tl`, kept by `chatStore.ts`. The chat reads the page's state through `H` (`host.ts`: getters over the page's
  own `current`, `curProj`, `view`, `status`, `rvAll`, and the functions it already had), handed over once with
  `fridae.chat.init({...})`. Nothing is kept twice. `store.ts` was not changed for the chat.
- **Events.** `poll()` and `onEvent` are still in `index.html` (they also feed Review, Promos, the Overview and the
  sidebar). An agent's event goes to `fridae.chat.event(p, e)` first, which sets the chat's state and adds to its
  conversation; what the rest of the page does about it follows in `onEvent`. `poll()` starts once `app.js` has
  loaded. `fridae.chat.line(p, text, button, press)` puts one line into a chat's turn (a promo that is ready, a
  thing filed for review).
- **Rows.** A conversation is a list of rows (`chatStore.ts`): `you`, `tag`, `turn` (with its `parts`: `steps`,
  `prose`, cards, pictures, an expert's line), `hello`, `night`, `nightask`, `card`, `wait`, `queue`, `xp`. Each is
  drawn by `Rows.tsx` as exactly the markup the old page built, so the chat's CSS (still in `index.html`) applies as
  it is. A row is drawn again only when `touch(row)` is called, a part only when its `v` changes: an agent at work
  repaints its own turn and nothing else. The agent's words become markup the first time they come into view.
- **Only what is in view is in the page** (`Timeline.tsx`). Up to 40 rows are drawn whole. Beyond that the column
  holds the rows around the view (700px over and under) and two empty blocks as tall as the rest: a row's height is
  measured when it is drawn (the way from its top to the next row's top, so the margins between rows are counted),
  guessed until then. At the end of a chat the view follows it as it grows; anywhere else the row at the top of the
  view is kept where it is, whatever is measured or drawn around it. Each chat remembers where the reader was. The
  steps of a finished turn are in the page only while they are open. "Jump to latest" (Head.tsx `Latest`, `.hf-latest`
  in `chat.css`) grows out of the chat bar's tab while the reader is away from the end. While the chat is writing it
  is three dots going up and down in a 148px drawer; when it finishes, the drawer springs to 164px, the dots draw
  together into the arrow and the words open out beside it (and back again if it starts writing once more). The dots'
  bounce is on their `::before`, so the dot itself can still glide into the arrow (a transition does not start from
  an animated value).
- **A long turn folds its settled text** (`Settled.tsx`). A turn is one row, so all of it is in the page while the agent
  works, for hours if need be. Its settled paragraphs are gathered into blocks of twelve (`blocksOf`), and a block more
  than 3200px out of view keeps only its first and last paragraph on the page; the last is padded so the block stays
  exactly as tall. A block opens again near the view, while Find is open (`holdOpen`), when a selection runs through it,
  and to be measured at another width. Cards, tools, pictures and the last 24 parts are never in a block.
- **Whether anything moves** (`motion.ts`). Settings, Appearance, Animations is System, On or Off. Scripts ask `still()`
  (and `onStill` to hear of a change), never `matchMedia`; CSS keeps its ordinary `prefers-reduced-motion` blocks, which
  the setting switches. A drawing that runs for as long as an agent works goes through `Pace` (`BUSY_MS`, thirty frames
  a second): an endless CSS animation of anything but `opacity` or `transform` has the browser style and paint the page
  at every refresh of the screen, 144 times a second on a 144 Hz one. The light over the status words is therefore
  stepped by the stars' loop (`shine` in `Twinkle.tsx`). No rule may match on `[style]`: inside `:has()` it makes every
  inline style that is written, anywhere, restyle all that is around it. Every `Pace` of the same length draws in the same
  frame (`Beat`): two loops of thirty frames a second that each kept their own time cost sixty.
- **What a working chat is doing** (`doing.ts`) is one line in plain words, never a list of steps: a list fills the page
  and says less. `doingOf` gives it to the line under the chat (`NowLine`), the message box and the sidebar's cards. A
  step is said in the AI's own words when it sent some (`say` on a `tool` event: Claude's `description`), else by its
  kind and file. When its `tool_out` has come (also sent for a step that printed nothing) the line says the result is
  being looked at. Under it `sumOf` counts what the turn has done. `busy` carries `elapsed` for a page that loads
  inside a turn: a length, not a time of day, as the page may be on a computer whose clock differs.
- **Each chat has its own draft** (`composerDrafts.ts`). `C.box` and `C.pending` follow the chat in front, so nothing
  reaches the box of the chat before it. `keptDrafts.ts` writes only what changed in this window: another may have sent
  the rest.
- **Redrawing the bars and the box.** `TopBar` (with a studio run's play/pause and its menu, always at its right), `ChatHead` (with the chats' menu) and `Dock` (the
  message box, its three menus, the expert's line) read through `H` and are drawn again on `poke()`. The old page's
  `paintComposer`, `paintHead`, `paintSwitch`, `paintRunBar` and `paintView` still exist as names and only call
  `chatPoke()`; `closePops` and `closeConv` pass on to the chat too.
- **The message box** (`compose.ts`): the model and effort per AI, the mode and its two extras, the files waiting to
  go, and sending (`send`, `studioSend`), all as before, with the same `localStorage` keys. Paste and drop are
  still listened for by the page (Promos shares them) and handed to `fridae.chat.addFile`.
- `StartCard.tsx` is a new chat's setup card; its state is the chat's `p.start`, which `index.html` also sets.

## Using it

Just ask your agent for what you want: "model a street lamp and put it by the
spawn", "make a ground-slam effect", "render icons for everything in
ReplicatedStorage.Items", "playtest the shop and tell me what breaks". The
agent reads the built-in guides and uses the tools itself.

### Parallel coding with separate worktrees

In a Git project with at least one commit, say “Swarm this on separate worktrees” or use
`/swarm` with the task. A lead outside a project can name a registered project. The lead
splits the work, reviews each checkout, brings selected edits back and runs the checks.

The Fridae MCP tool `worktree_swarm` accepts a batch of one to eight tasks. For example,

```json
{
  "action": "start",
  "clientRequestId": "settings-pass-1",
  "tasks": [
    {"title": "Validation", "message": "Check the settings parser and fix invalid inputs."},
    {"title": "Tests", "message": "Add tests for missing and malformed settings."}
  ]
}
```

- Reuse the request ID only to retry the same start. Omit `projectId` to copy the lead's
  current checkout, including when the lead already has a worktree. Outside a project,
  pass a `projectId` from `project_list`. A task may include the same `modelSelection` as `chat_launch`.
- Start returns `swarmId`, `sourceFolder`, `sourceCommit` and worker details. Pass `swarmId`
  to `status`, `wait` or `stop`. Repeat `wait` until `done` is true. Check each worker's
  status, report, folder and branch before integrating. A stopped or failed worker can leave partial changes.
- Each checkout starts with its own copy of eligible staged, unstaged and untracked edits.
  Ignored untracked files and edits to recognized secret paths are skipped. Committed files
  remain part of Git history. The original checkout and its staging area stay in place.
  Compare against the starting edits before integrating. A plain diff against HEAD may include the lead's work.
- The app prepares the entire batch before starting a worker. If preparation fails it
  abandons the batch. Worktrees isolate working files and indexes, while Git refs, external
  services and operating system permissions remain shared. Stop keeps the checkouts for review.
  The tool neither commits nor merges worker changes. Collect reports while the lead is active,
  since helper chats can expire.

Run the Rust regression tests with `cargo test --manifest-path app-rs/Cargo.toml --no-default-features worktree_swarm`.
On Linux, run `python3 tests/worktree_swarm.py /path/to/fridae-headless` to exercise the real
server, direct and deferred MCP calls, overlapping writes, retries, rollback, cancellation,
project selection, nested worktrees and source edits made during preparation.
It uses temporary Git repositories and local CLI stand-ins, with no AI account required.

### Finished work goes through a pull request

A chat that works in its own worktree ends its work in a pull request into the branch it started from. Its AI opens
the request when the work is done, with the Fridae MCP tool `pull_request`; the user can open it from the branch chip
under the message box. Nothing goes into the main branch except by merging a request, and an AI merges only when the
user says so. **Settings, Workspaces, Finished work** has the choice: *Pull request* (the default) or *When I ask*. It is
the guarded setting `finished_work` (`pull` or `direct`) and is saved on every paired computer.

- **Where a request is** (`github::home_of`). On GitHub when the project was put there from Fridae, or when its `origin`
  is a GitHub repository the connected account can push to. A repository that belongs to someone else (an organisation,
  say) gets its first request only from the user's own press; after that, chats may open theirs. Any other project keeps
  its requests in Fridae (`work/pulls.json`), and Merge makes an ordinary merge commit there. So does one linked to a
  repository that doesn't have its first commits (`Place::knows`): a new branch would put the project's whole history
  there, such as private notes linked to a public source.
- **What a request holds.** What was sent when it was opened or last updated, as on GitHub: commits a chat makes later
  wait for the next update. Uncommitted work in the chat's own worktree is committed first. Files that look like secrets
  stop it, known secrets are masked in its text, and the path of the home folder becomes `~`.
- **Where it stands** (`pulls::step_of`). GitHub is asked when a page looks and every few minutes while a request is open.
  *Merge when checks pass* is Fridae's own: it needs no auto-merge or branch protection on the repository.
- **What goes over what.** A push never replaces commits someone else put on the branch. A branch that was rebased goes
  over exactly the commit Fridae sent last (`refs/fridae/sent/…`). When another computer already has a branch of that
  name on GitHub, the chat's own takes the next free one.
- **After a merge**, pressed in Fridae or on GitHub's page: a `fridae/` branch is removed from GitHub unless someone went
  on from it (it stays here), the project's main moves forward if no uncommitted or ignored file is in the way, and the
  chat's worktree moves on to it. Once the merged worktree is cleaned up, the chat's next message starts a fresh one. If
  something is in the way, main stays as it is and the message says what to do; new worktrees start from GitHub's newer
  main all the same. If GitHub can't be reached right then, this is done at a later look (`pulls::watch`).
- **Which chats.** Scheduled and queued jobs with a worktree open their own request. Swarm workers and other helpers
  don't: their lead brings their work into its own. A chat in the project's own folder is told to put its work on a branch
  first. jj workspaces have no Git branch, so they have no request.

`app-rs/src/pulls.rs` is the core, `github.rs` (`Place`) talks to GitHub, and `ui/src/chat/pull.ts` holds what the page
offers for each state. Run `cargo test --manifest-path app-rs/Cargo.toml --no-default-features pulls::`, which uses real
repositories and a stand-in for GitHub. On Linux, `python3 tests/pull_requests.py /path/to/fridae-headless` runs the whole
flow in the real app with an offline stand-in for Claude: two chats change the same file, one is merged, the other
settles its conflict, and the first goes on in a fresh worktree. Add `--stay-open` to leave it running with two open
requests and print its address.

## What the agent gets

| Tool | Does |
|---|---|
| `rbx_guide` | The how-to guides: workflow, playtest, ui-design, sim-ui, vfx; one `section`, or an outline of a large guide |
| `rbx_vault` | One lookup over the Roblox vault, the guides, the team's expert notes and this game's notes (see below) |
| `rbx_codemap` | The project's code map: where something lives, what uses it, what a change may break, which scripts fire and answer a remote (every chat with a project; see "The code map") |
| `rbx_blender` | Runs Python in headless Blender: model, check for floating parts, render, export, animate |
| `rbx_texture` | Draws particle textures and flipbook sheets, checks them, previews them in Studio for free |
| `rbx_check_images` | Checks any texture or flipbook sheet from its pixels |
| `rbx_icon` | Cuts a transparent icon out of an icon-booth screenshot |
| `rbx_image` | Makes an AI-generated image (icon, thumbnail key art, UI art) on your Gemini plan through Antigravity, or keeps an existing image, saved in the game's project at an exact size |
| `rbx_video` | Reads a reference video as a sheet of frames |
| `rbx_animation` | Turns a Blender animation into a Roblox animation file |
| `rbx_vfx_package` | Installs the VFX modules into a place without uploading |
| `rbx_studio_snippet` | Ready-made Luau for Studio: VFX player, lightning, capture, icon booth, model placement, rig export |
| `rbx_promo` | Vertical promo videos from gameplay clips: probe, reference, voice, render, check (needs the promo engine) |
| `rbx_doctor` | Says what is missing and how to fix it |

Claude Code users also get the guides as skills and a `roblox-tester` agent.

The same tools are a command line: `rbx <command>` (`rbx --help`).

## The promo engine

The promo maker renders with a separate engine that is downloaded on first use, never bundled: a portable
Node 22, a copy of `promo/` with its npm packages (Remotion, transformers.js, kokoro-js), Remotion's headless
browser, and the Whisper and Kokoro models. It lives in `engine/` in this folder when running from source, and
in the per-user app data folder in the packaged app (`rbxpromo.engine.engine_dir()`): macOS
`~/Library/Application Support/Fridae Studios/engine`, Windows `%LOCALAPPDATA%\Fridae Studios\engine`. Not in
Documents, which iCloud or OneDrive may sync; an engine earlier builds left in `Documents/Fridae Studios/engine`
is moved there the first time the engine is used (`migrate_engine`).

- `python3 -m rbxpromo.engine install` (or `rbx promo install`) installs it, about 730 MB. Every finished step is
  written to `engine/.state.json`, so running install again resumes instead of starting over. `rbx promo status`
  says what is missing. In the app, Setup, Connections, Promo engine runs `rbx promo install --json-progress`.
  An install holds `.install.lock` (pid and start time) in the engine folder; a second install while that process
  lives is refused, a lock left by a stopped one is taken over. Quitting the app stops the install's whole
  process tree (its own process group on macOS, `taskkill /T` on Windows).
- The renderer is a copy: after editing anything in `promo/`, run `python3 -m rbxpromo.engine install` again to
  refresh `engine/renderer` (it re-runs `npm ci` only when `package-lock.json` changed).
- The packaged app ships `promo/` without `node_modules` (`rbxkit.spec`) so the install can copy it.
- onnxruntime (used by the Whisper and Kokoro scripts) can abort as Node exits, with exit code 134, after the
  work is done. The Python side judges those scripts by what they printed (a JSON line with `"ok"`, or a
  "model ready" line), not by the exit code; expect the 134 when you run `promo/scripts/voice.mjs` or
  `transcribe.mjs` by hand.

Tests: the promo tests need the engine installed, and the ones that read video need OpenCV, so run them with the
virtual environment's Python:

```
.venv/bin/python -m unittest discover tests -v
engine/node/bin/node --experimental-strip-types --test 'promo/src/captions/*.test.ts' 'promo/scripts/*.test.mjs'
```

Without the engine the engine-gated tests are skipped, not failed.

## Studio mode

A Studio run is the game's own chat (the Lead) in a run mode built on Overnight's loop, plus helper agents started
as named experts, plus small files in the project. The spec is
`docs/superpowers/specs/2026-11-21-studio-mode-design.md`.

**Files in the project** (all JSON writes are atomic, and every read-modify-write holds `<project>/.fridae/.lock`,
created with O_EXCL, retried for about 5 s and taken over after 10 s; `rbxstage.locked` in Python,
`app-rs/src/fridae_lock.rs` in Rust):
- `.fridae/studio.json`: the run (`on`, `stage`, `stages`, `gates`, `max_experts`, `lead`, `idea`, `started`,
  `paused`, `read_decisions`, `checkpoints`, sometimes `note: "slots"`, and `ended` once Review's End this run switched
  it off). Unknown keys are kept by both sides. `rbx_stage stage` refuses to change an ended run.
- `.fridae/review/<id>.json` (status `waiting` | `approved` | `changes` | `superseded`) and its media in
  `.fridae/review/<id>/` (copied in, never decoded). A new run moves old items to `.fridae/review-archive/<started>/`;
  an undo moves later ones to `review-archive/undo-<stamp>/`.
- lessons: `rbx_stage lesson` writes a note (`rbxnotes.py`) in the game's notes folder (a Roblox game's
  `Knowledge/Roblox/Games/<Game>/`, any other project's `.fridae/notes/`), or in Knowledge for every game. An older
  `.fridae/lessons.md` is still searched; an older `WORK/studio-lessons.md` moves to `Knowledge/`.
- `.fridae/.gitignore`, written when a run starts: `review/*/`, `review-archive/`, `before-undo/`, `.lock`, so
  checkpoint commits never carry media.
- `.fridae/team/roster.json` and `.fridae/team/experts/<id>.md`: optional per-game overrides of the kit's team.

**The agent side.** `rbxstage.py` is the `rbx_stage` tool (`status`, `stage`, `review`, `decisions`, `lesson`;
CLI `rbx stage ...`). A gated stage can only be finished once a blocking item of that stage is approved and none is
still open; a newer approved blocking item supersedes older ones of the stage still marked `changes` (a redo filed
without `replaces`), and a refusal names any item still marked `changes` with the `replaces=<id>` to use.
`decisions` hands each answer over once (`read_decisions` holds `id:status`); `status` keeps printing the note of
every open `changes` item, saying which were already handed over, and an undo that reopens an item drops its
`id:changes` mark so it is handed over again. Finishing a stage writes
`WORK/stage-requests/<id>.json` for the app's checkpoint. `rbxroster.py` loads `vault/Fridae/Team/roster.json` (fields `id, name,
job, stage, guides, tools, kind, writes`) with the project's overrides merged field by field, and checks every field.
`rbx_team spawn` takes `expert`: `rbxteam.py` resolves it and puts `expert`, `expert_name`, `expert_text` (at most
16,000 characters) and `writes` in the request; the Lead itself cannot be spawned, and helpers still cannot start
helpers.

**Experts on a chosen AI and model** (spec `docs/superpowers/specs/2026-11-22-expert-ai-choice-design.md`).
`rbx_team spawn` also takes `ai` and `model` (`rbxteam.py` puts them in the request). `team.rs` asks
`expert_ai::resolve`, one pure function with tests: the user's Setup > Experts row (config `expert_ai: {<expert id>:
{"ai", "model"}}`) wins, then the request, then the Lead's own AI and model (`Agent::model`: the model it was started
on, else its last message's). An AI the app cannot run experts on (ChatGPT, anything unknown) or one that is not
installed is refused with a reason the Lead can act on, never moved to another AI; a model the chosen AI does not list
runs on the nearest it has (`World::nearest`, OpenCode's only: `opencode::nearest`) or on that AI's default, and the
result's `note` says which and why (a list that has not arrived yet passes the model on). Nothing about where an
expert runs is silent: the result's `model` always names the model (the AI's default when none was set), the `note`
also says when the user's table won over what the Lead asked for and what the app knows about the model that runs
(`World::why`, `expert_ai::More`, OpenCode's `Caveat`: only free models because Fridae's OpenCode is not signed in, a
sign-in that waits for running work, no plan model listed, or the same model billed per use that was left for the
user to pick), and
a model swapped later, at a turn (the list arrived after the spawn, or the model has gone), is said once under the
message in that chat (`agents::model_line`, the "user" event's `model_note`: model names, two short sentences at most,
one line a message; nothing is claimed about an AI whose list has not arrived) and added to the result the Lead
collects (`team::with_model_note`). What a chat was told is read back from its saved messages when it is reopened
(`told_from_log`). `rbx_team` action `models` lists what each AI offers, from `work/team-models.json`, which
`team::watch` keeps holding exactly the app's list (`expert_ai::for_lead`, `write_models`; the file is among those no
agent's file tools may write, `paths::app_protected`). The
expert's chat keeps its model (`State.model`, saved with the chat) for every later message that names none. Its
`agent_new` and the Lead's `helper_started` carry `runs_on` ("Cursor · Auto") when it differs from the Lead's, which
the expert's row in the sidebar shows. Usage is recorded under the expert's own AI, as for any chat.
`/api/experts` lists the kit's roster (not the Lead), the table, and for Claude, Gemini, Cursor and OpenCode whether each is
installed, its models and its default; with `expert`, `ai`, `model` it saves one row ("" is Same as the Lead). Beside
Cursor the table shows `cursor::EXPERT_GAP` (experts run with Ask me's rules: Cursor may also write into temp
folders). The Lead's text (`vault/Fridae/Team/lead.md`) and the studio guide ("Experts on another AI") say the option
exists, that the user's table wins, and to use it sparingly.

**The Lead's prompt.** `app-rs/src/text/studio.txt` (the mode's rules), then `vault/Fridae/Team/lead.md` (the project's
`.fridae/team/experts/lead.md` first), and `text/kickoff_studio.txt` on the first message; all `include_str!`'d except the team files, which are read
from the kit at run time. The `studio` guide is the skill `vault/Fridae/Skills/studio/SKILL.md` (listed in `rbxkit_mcp.KIT_GUIDES`).

**The app side** (`app-rs/src`):
- `agents.rs`: `Ask.studio`; the pure loop functions `loop_mode` / `next_step` / `pause_step` / `ended_step` /
  `no_progress`. `STATUS: WAITING` stops the 24-hour clock and emits `studio_waiting`; a user message or a decision
  resumes it. Three failed turns in a row end the run (a `result` event with `is_error`, such as a signed-out AI,
  counts as failed), and three carry-ons in a row without a tool call count as `STATUS: WAITING`. Any message to the
  chat that leads a running run is a Studio message (`studio_message`, also for held messages merged into one turn),
  and takes no night checkpoint once the run has its `start` one (`takes_night_checkpoint`). A Studio message in a
  chat with no project goes as Ask me, with a line saying so (`studio_fallback`). `MAX_AGENTS` is 8 and counts slots,
  not open chats: a helper whose result is handed back holds none while it is not working (`holds_slot`), and the
  page's status has `slots_used`. Expert chats save and restore `expert_text`. Tests never start an AI (`send` finds
  none under `cfg(test)`).
- `team.rs`: starts experts (chat titled with the expert's name, `expert_text` appended to the helper prompt) and
  refuses a second `writes: true` expert per project (in-memory writer place, released when the helper finishes or is
  stopped or closed), and refuses a request from a run's Lead while `max_experts` of its helpers are at work. A spawn
  refused for slots sets `note: "slots"` on the run; when a slot frees (a helper finishes, a chat is closed) a waiting
  Lead of a run with that note has it cleared and is woken with "An agent slot is free. Carry on." (`slot_freed`).
- `studio_run.rs`: the routes' work. `GET /api/review?path=`, `POST /api/review {path, action: approve | change |
  approve_all | needs_done, id?, note?, ids?, title?}` (`approve_all` approves only the `ids` the page shows;
  `needs_done` tells the Lead "Board: <title> — done" after a needs card is done in Review), `POST
  /api/studio-run {path, action: start | resume | pause | settings | undo | end, ...}` (`end` sets `on: false` and
  `ended`, stops the Lead carrying on, and deletes nothing; a new run may then start),
  `GET /media/review/<key>/<id>/<file>` (key = first 12 hex of the SHA-1 of the stored project path; served only for
  files listed in the item and inside `.fridae/review/`). All need the token, and `path` must be a known project.
  A decision writes the item and wakes the Lead with `Review: <title> — approved` / `— change: <note>`; while the run
  is paused the decision is only recorded.
- `studio_watch.rs`: polls every project's `review/` and `studio.json` (700 ms) and sends `review` / `studio_run`
  BUS events to the page.
- `studio_undo.rs`: turns stage requests into checkpoints (git commit of the project + a Studio plugin pin, appended
  to `checkpoints`), and does `undo`: check Studio's part first (closed, no pin at the chosen checkpoint although a
  later one used Studio, an old plugin, a restart: refused with the files-only offer before anything changes), then
  halt and pause the Lead (a refusal after this point says the run is paused), refuse while anything in the game is working, commit
  the current files, save Studio's scripts to `.fridae/before-undo/<time>/` (plugin `sources` → `rbx project
  save_scripts`), revert Studio to the pin taken exactly at the checkpoint, restore the files as a new commit, rewind
  the run record and archive later review items. Studio closed while a checkpoint from the chosen one on used it, Studio restarted
  (no pin), or an old plugin: it refuses and offers `files_only: true`. Script snapshots live in the plugin's memory (plugin 2.8.0 keeps the newest 24 pins).
  The Lead's note says only what really went back. Overnight's Undo the night uses the same `put_back` with `exact:
  false`: the agents' Studio steps since the night began are undone by time, as before, even when Studio was closed
  when it began (the scripts are still saved to disk first, so it too needs the current plugin).
- `ui/src/review/`: Review (what waits for the user, a tab per project; see Front end below). `ui/index.html` fetches
  what it shows (`loadReview`, `reviewToStore`).
- `ui/index.html`: the run's menu at the top of a chat (`paintRunBar`, `RB`), Studio in the run-mode menu, experts by name, the undo picker.

**The page's shape** (`ui/index.html`, one file, no framework, but for the screens that have moved to `ui/src`: see
Front end below). The sidebar lists Overview, the games
(`GET /api/projects`), No project (only while chats without a game exist) and New project; `curProj` is the game in
front (`""` for No project, `null` on the Overview and New project pages) and `view` is `chat`, `review`,
`promos`, `all` or `newproj`. The place is kept in `localStorage` under `place`; on start Overview opens when a
game has a run going or something waiting for the user (`needsOf`: blocking review items and needs cards, the one
count the sidebar, Review and Needs you share). Chats are grouped by `agent.project`, not by AI. The game
in front shows its open chats under it (`sideChats`), and under a chat the experts it started (`expertsOf`: those its
log names in `helper_started`, the saved chats with it as `parent` from `/api/history`, and the open ones; newest
first). An arrow beside the chat shows or hides them, kept per chat in `localStorage` under `experts-shown`. Only
experts at work, or at work within the last half hour (`xpRecent`; `xpWhen` holds when: a saved chat's `updated` as
first heard, or a turn seen starting or ending), are listed outright; the rest are behind an "N earlier" line. The
lists ease open and shut (`easeList`, not with reduced motion): the page takes its final shape at once and the ease
is only moves and a fade (the list is a window `.s-kids` over its rows `.s-in`, sliding opposite ways; what follows
rides on the window's edge), so nothing is laid out while it runs. An expert's row is `.s-row.sx` in a plain block
`.s-x` that draws its piece of the guide line (not `.xp`: that is the researcher's line, with a border and margins
that put the line out of place). The sidebar is one list that scrolls as a whole
and draws no scrollbar. A helper
(an agent with `parent`) is a chat of its own, read only (`paintExpertBar` takes the message box's place): pressing
its row opens it (`openChatById`, which reopens a saved one with `/api/open-chat`). In its parent's conversation it is
one line (`xpLink`), placed where the parent's log has the `helper_started` event (`{helper, name, expert}`, sent by
`spawn_named`), which opens the same chat. A sidebar row stays the same element from one repaint to the next and
its dot, words and mark are changed in place (`sideRow`), so a press is never lost to a repaint; after an event the
sidebar is painted at most once a frame (`paintSideSoon`). A card in a helper's chat that asks to allow a program is
live only while the helper is stopped on it (`approvalCard`). Restored agents carry `role`, `parent`, `team` and
`expert` in `agent_new`. Overview (`view` `all`) is the graph over the whole page, with one line of totals over its top edge
(`paintAll`); what needs the user is in Review. The graph (`og`,
`overviewWanted`, `overviewSync`, `overviewStep`, `overviewDraw`) draws games, their open and saved chats, experts
tied to their Lead and a working chat's last steps (`overviewNote`, called from `poll` beside `onEvent`). It asks
for a frame only while something changes: the layout cools (`og.heat`) and goes to sleep, after which nothing is
drawn until the pointer, a resize, or the 900 ms look at what there is to show (`overviewTick`, only while the page
is in front) wakes it; a working chat pulses at thirty frames a second, and not at all with reduced motion. The message box
holds three menus (`POPS`: what to add, the AI and model picker `paintPicker`, the mode menu `paintSwitch`);
`aiNotice(ai)` is the one place to say something about an AI in the picker and in Setup, Connections. The clean-up's
spec is `docs/superpowers/specs/2026-11-23-ui-cleanup-design.md`.
- `POST /api/ai {agent, choice}` on a chat that has started switches it (`Agents::switch_ai`): refused while it works,
  otherwise the session is dropped and `handover` holds the chat so far as text (only what the user typed, as
  "User:", and each AI's replies under its name; carry-ons and the app's own messages, logged with `app: true`, are
  left out, except the note of an "Ask for changes" in Review, which is the user's; a turn that merges typed and app
  messages logs the typed part as `typed`; newest kept under 24,000 characters). It goes ahead of every message until the new AI reports a
  session (`got_session`), so a first turn that fails or is stopped hands it over again; it is saved with the chat.
  The chat logs `{"kind": "ai", "ai", "from"}`; the page shows one line for it. `POST /api/send` takes `app: true`
  for a message the page sends for the user (the blocked-command card's).
- Slots: an expert, helper or researcher (`parent`, `team` or role `research`) that is not working holds no slot
  once its first turn has run (`holds_slot`). Closing a chat closes the experts it started (`remove_agent`), End this
  run closes the run's experts, the researcher closes itself once its ideas are stored, and Find ideas closes an
  earlier idle researcher. Helpers are not listed in `_open.txt`, so a restart does not reopen them; the page reopens
  one (`/api/open-chat`) only to read its chat, when its row in the sidebar or its line in the chat that started it
  is pressed.
- The page makes no chat just for looking: a game with no chat shows an empty page (`showDraft`), and the chat is
  made (`/api/new` with the chosen AI, then `/api/project use`) when its first message is sent.
- Usage lines carry `project` (the chat's game) for the Usage window.

**Testing without an AI.**
- Python: `python3 -m unittest tests.test_stage tests.test_roster tests.test_team_expert tests.test_project_save
  tests.test_studio_flow tests.test_tool_pictures tests.test_long_calls` (the last starts real tool server
  processes and takes about half a minute). `tests/test_studio_flow.py` is a dry run of a Lead through `rbxkit_mcp.handle` with a stub
  app thread that answers `rbx_team` requests as finished experts.
- Rust: `cargo test --manifest-path app-rs/Cargo.toml` (loop, studio_run, studio_undo and team tests use temp
  projects named with spaces and accents; under `cfg(test)` everything, the work folder included, goes in
  `<temp>/fridae-tests/<pid>/`, whatever `RBXKIT_WORK` says, so nothing writes to the real work folder; the next test
  run clears the folders of runs that are over).
- AI processes (`agents.rs` `TurnProc`, `procs.rs`; Unix first, Windows unchanged: `taskkill /T /F` at once and no
  ledger there):
  - Every turn of a command-line AI (Claude Code, Antigravity, Cursor, Codex) starts in a process group of its own and
    is noted in the process ledger (`work/processes/<app pid>.json`: pid, group, start time, command line), noted again
    at its first output line (cursor-agent's launcher script has replaced itself with node by then, which changes the
    command line) and dropped once reaped. At the next start, an entry of a crashed app still running exactly as
    noted is ended with its whole tree (`procs::tree_groups`: Cursor runs each shell command in a group of its own).
    Measured with a real Cursor turn running `sleep 120`, app SIGKILLed: the next start ended cursor-agent, its
    worker-server, its language server and the `sleep`. OpenCode's server goes through the same ledger.
  - The error output is always read to its end on a thread of its own, and only its last 64 KB are kept
    (`paths::drain_tail`, `TAIL`).
  - Stop is confirmed: the turn's tree gets SIGTERM (every group in it), up to 15 s (`paths::STOP_WAIT`) for its
    output to end, then SIGKILL, and the chat gets one line saying it had to be ended (`paths::killed_message`)
    before "Stopped.". What is left after it ended in time, in its own group or in groups its tools were put in,
    gets 2 s more, then SIGKILL. At every end (Stop or not), once the output has ended, whatever is left in the
    turn's own group is ended for every AI (SIGTERM; SIGKILL after 2 s only when the group then still has a member
    besides its leader, so a group ID given out again is never signalled), and the error output is waited for only 4 s
    more (what was read of it by then is kept, even when a holder outside the group keeps the pipe open), so a child that ignores SIGTERM and holds it can neither outlive the turn nor keep the chat busy (tested). A gate (`TurnProc::reaped`) keeps the leader from being reaped while its group is signalled, so a group
    ID never names someone else's. Measured with a real Cursor turn in `sleep 90`: Stop ended it and the `sleep` in
    0.2 s (before this, signalling the turn's group alone left Cursor's shell running until the command ended).
    OpenCode's Stop interrupts the session, waits the same 15 s, then ends the server.
  - Every ending (result, Stop, failure, the process exiting, the stall guard, quitting) goes through `after_turn`,
    which ends with `done`: the page settles the turn's open steps on it, and a chat reopened without one is settled
    at once (`open_chat`). Quitting ends every turn's tree, then waits up to 3 s for the chats to settle before they
    are saved.
  - Stall guard: a turn with no output line for 20 minutes (`paths::STALL`, longer than a tool server call may take,
    `MCP_TOOL_TIMEOUT` 15 minutes, so a hung tool returns a time-out the AI can act on; Cursor does not keep to that
    variable and cuts a tool server's call off after 60 seconds, measured, see "Cursor: one `cursor-agent acp`
    process") is ended with a plain message
    (`stall_message`); 60 minutes while a tool call is open (`STALL_WORKING`: a long build; for Claude Code counted by
    call id until its own result, for Cursor and Codex when its last line started a tool); never while its
    last line started one of the app's tools that wait on purpose (`rbx_team`, `rbx_texture`,
    `rbx_generate_texture`), while a texture is being made, or while it is a Lead with experts working, and the quiet
    clock starts again when such a wait ends (`watch_stall`, checked every 5 s; it decides under the same gate the
    turn's end is noted under, so a turn that just ended is never called stalled, and a stopped turn says
    "Stopped."). OpenCode applies the same constants to its events.
  - Environment (`paths::child_env`): every AI's process (turns and model listings) goes without a parent Claude
    Code's `CLAUDECODE`, `CLAUDE_CODE_SESSION_ID`, `CLAUDE_CODE_MESSAGING_SOCKET`, `CLAUDE_CODE_MESSAGING_TOKEN`,
    `CLAUDE_PID` and `CLAUDE_AGENT_SDK_VERSION`, and without the provider keys that would bill an API account instead
    of the plan the user signed in with (`plan_keys`), unless the user turned on the Setup switch "Use API keys from
    my environment" (`use_env_keys`, off by default so Fridae never spends money the user did not agree to; on, the
    keys are left alone, except OpenCode's, which it never gets since each would add a provider billed to it, and the
    label says so; a failed sign-in in the AI's own words while such a key is set names the switch,
    `agents::key_note`; the six Claude session variables go either way): Claude Code `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`
    (`CLAUDE_CODE_OAUTH_TOKEN`, a plan's own token, stays); Cursor `CURSOR_API_KEY`; Codex `OPENAI_API_KEY`,
    `CODEX_API_KEY`; OpenCode's server `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `OPENAI_API_KEY`,
    `OPENROUTER_API_KEY`, `GROQ_API_KEY`, `XAI_API_KEY`, `DEEPSEEK_API_KEY`, `MISTRAL_API_KEY`, `GEMINI_API_KEY`,
    `GOOGLE_API_KEY`, `GOOGLE_GENERATIVE_AI_API_KEY`, `AWS_BEARER_TOKEN_BEDROCK`, `AZURE_OPENAI_API_KEY`,
    `CURSOR_API_KEY` (its tool servers get the two Gemini keys back). OpenCode's server and the shell its commands run
    in also go without the variables `/bin/sh` acts on at start (`paths::shell_injected`: `BASH_FUNC_*`, `BASH_ENV`,
    `ENV`, `CDPATH`, `SHELLOPTS`, `BASHOPTS`, `PS4`, `IFS`, `GLOBIGNORE`), so an allowed plain name is the program on
    PATH. Antigravity keeps the Gemini keys (the app's
    textures read them, and agy signs in by its own settings) and gets `AGY_CLI_DISABLE_AUTO_UPDATE=1`. Measured: a
    Cursor turn started from an app with `CLAUDECODE`, a fake `CLAUDE_CODE_SESSION_ID` and a fake `CURSOR_API_KEY`
    ran on the sign-in, and its process had none of them. On Windows the same variables are removed.
  - The tests check Stop with real shells that start a grandchild, one of them ignoring SIGTERM (killed after the
    wait, and said), and the tree, tail and environment rules.
- Recorded output (`app-rs/tests/fixtures/<ai>/`): real output of each AI, scrubbed (session ids replaced by
  `00000000-…`/`ses_fixtureNNNN`, the scratch folder by `/scratch`, the home folder and user name, Claude's thinking
  signatures, and the user's own hooks, plugins and skills from Claude's `init` line). Replayed in
  `src/replay_tests.rs` (Claude, Gemini, Cursor: through `Agent::consume`, the same code that reads the child's
  stdout, then `after_turn` with the recorded stderr and exit code) and `src/opencode_replay.rs` (through `turn_on`
  against a stand-in HTTP server that answers each call as OpenCode did and streams the recording as `/api/event`).
  Cases: Claude plain reply with its `rate_limit_event`, a resumed session with two commands, a resume of a
  conversation that is gone (and five recordings of a kept process, see "Claude Code: one process kept open per
  chat"); Gemini plain reply, a resumed turn with a file written and a command refused, a resume
  of a conversation agy no longer has (and fifteen recordings of a kept process, see "Gemini: one `agy acp` process
  kept open per chat"); Cursor plain reply, a command, a refused `./git`, a resumed chat, signed out, a job of four minutes waited for
  ("Long tool calls");
  OpenCode plain reply, resumed session, a command, a refused command answered, a failed turn, the free-usage limit.
  `every_fixture_is_scrubbed` fails if the user's folder, the scratch path or an email shows up. To add one, record
  with the real tool into a scratch folder and scrub the same way; nothing in them may be typed by hand.
- The app by hand, in a scratch folder so the real `Documents/Fridae Studios` is never touched. Make
  `<scratch>/kit` with symlinks to this repo's `ui`, `team` and `python` and its own `config.json`
  (`{"chat_ai": "claude", "projects": [{"name": "...", "path": "<scratch game folder>"}]}`; `git init` the game),
  then run the dev binary:

  ```
  env -i HOME=<scratch>/home PATH=/usr/bin:/bin TMPDIR=<scratch>/home FRIDAE_KIT=<scratch>/kit \
    RBXKIT_WORK=<scratch>/work FRIDAE_NO_STUDIO=1 FRIDAE_URL_FILE=<scratch>/url.txt FRIDAE_QUIT_AFTER=2400 \
    app-rs/target/debug/fridae
  ```

  `url.txt` gets the page's address with its token; open it in a browser. With that HOME and PATH no AI is found
  (or Claude Code is signed out), so nothing uses an AI plan; write `studio.json` and review items by hand, or with
  `python3 rbx.py stage ... --project <game>`, and the page follows them. The packaged app
  (`build-out/Fridae.app/Contents/MacOS/Fridae`) ignores `FRIDAE_KIT` and keeps its config, games
  and work folder in `$HOME/Documents/Fridae Studios`, so give it the scratch `HOME` and put `config.json` there.
  `FRIDAE_NO_STUDIO=1` gives agents no Roblox_Studio server and passes the variable to rbxkit, whose Studio tools
  (`rbxstudio.Studio`, so `rbx_project` checkpoint and restore waypoints, and `rbx_studio_snippet`) answer "Studio is
  off for this run"; the app also treats its Studio plugin as not connected (no waypoints, no selection notes).
- Usage: Claude Code's `total_cost_usd` is the session's running total, so `usage.rs` logs each turn's difference
  from that session's previous total (`session` and `session_cost` are kept in `work/usage.jsonl` so this survives a
  restart); token counts are already per turn. Lines written before this change hold running totals.

## Claude Code: one process kept open per chat

A Claude chat keeps one process, `claude -p --input-format stream-json --replay-user-messages --output-format
stream-json --verbose ...`, open across turns (`app-rs/src/live.rs` is the process and its pipes, shared with
Gemini's kept process; `claude_live.rs` is what Claude Code's protocol adds; `Agent::live_turn` and `read_live` in
`agents.rs` run a turn on it, through the `Kept` trait). Each message is one JSON `user` line on its
stdin, with an id of the app's own. The old way, a process per turn with `--resume`, is still there
(`Agent::spawn_turn`, `read`, `finish_turn`) and is the fallback. Checked against Claude Code 2.1.319;
`caps.rs` says which AI works this way (`live`). The design is `docs/superpowers/specs/2026-11-22-claude-long-lived-process-design.md`.

- **What was measured** (cheapest model, real runs): five messages on one process and one session id; every turn
  starts with `command_lifecycle` lines (`queued`, `started`) carrying the message's id and a `system/init` line whose
  `user_message_uuids` holds it, the message is played back (`isReplay`) just before the first answer, and the turn
  ends with a `result` line; a `command_lifecycle` `completed` or `cancelled` follows the result. The process then
  waits. Closing its stdin: exit 0 in about a second (so a kept process also ends by itself when the app dies).
  `total_cost_usd` is the session's running total, as `usage.rs` already takes it. `rate_limit_event` came with a
  process's first turn only, so in a long chat the plan-limit numbers are older than they were with a process per
  turn (each carries its `seen` time).
- **A turn's lines** go through `consume_lines`, the same parser as a per-turn process, which stops at the `result`.
  A thread reads the process's output for as long as it lives; a turn first drops what was written since the last
  one, and until Claude Code says it has *started* on the message (the `started` mark, the `init` line naming the
  id, the message played back; a `queued` mark only says the message was read), an answer or good result is taken
  to be left over from the turn before (a failed result always ends the turn).
- **Claude Code starts turns by itself.** Measured (`tests/fixtures/claude/live-background.ndjson`): a turn started
  a shell task with `run_in_background` and ended; seven seconds later, with nothing sent, the task finished and
  Claude Code ran a whole turn of its own (`init`, an answer, a `result`). That turn is the AI reporting what came of
  the task (what an agent means by "I'll report back when the checks finish"), so the chat takes it as a turn of its
  own: a turn that ends with a background task still open (`background_tasks_changed` with tasks, or `task_started`
  with `is_backgrounded`) keeps its process (`Kept::wakes`), the idle closing leaves it alone for up to two hours
  (`Live::awaits_own_turn`), and the first `init` or `assistant` line that comes while the app has no turn on it is
  handed to the chat (`Live::adopt_strays`, `Agent::woke`), which shows "A background task finished", works,
  can be stopped, notes the turn's changes and carries on by its own way of working (Autopilot's STATUS line), as
  for any message. A task that ends just as its turn does waits for that hand-over (`Live::expect_adoption`, 30 s).
  When the chat cannot take it (closed, its process replaced, an expert's or helper's, no room for another working
  chat) the reading thread ends the process, tree and all, as before (`Live::strayed`; not counted as a failure),
  and the next message starts a process that resumes. A message the user sends meanwhile goes on the same process.
  Until 2026-12-02 every such process was closed at the turn's end, which also ended the background task itself:
  an agent that said it would report back never could.
- **Mode, model, effort, allowed programs, house rules, project, tool servers** are start arguments. Every message
  builds them as a per-turn process would get them (`ClaudeLaunch`); a kept process started with anything else is
  closed and a new one started with `--resume`. Nothing can go stale inside a kept process.
- **Stop** (`TurnProc::stop_live`). Before Claude Code has started on the message, an interrupt ends nothing and the
  message runs afterwards (its answer to an interrupt lists what is "still queued"), so the process is ended at
  once, tree and all, and the chat says "Stopped.": nothing has run, and the next message resumes. Once it has
  started, the app writes `{"type":"control_request","request_id":…,"request":{"subtype":"interrupt"}}`. Measured:
  a `control_response` in 20 ms and the turn's `result` (`error_during_execution`) 10 ms later, with a running shell
  command ended by Claude Code itself; what Claude had written so far is still shown. No `result` within
  `STOP_WAIT`, or an answer that the message is still queued: the whole tree is killed (and after the wait the chat
  says so, as before). After a confirmed Stop the process stays, unless a tool call was open as Stop landed: the
  app's tool server (`rbxkit_mcp.py`) handles one call at a time and may still be in a Blender or Studio call that
  the interrupt does not reach, so the process is closed with everything in its group and the next message starts
  one that resumes. Otherwise only tool processes in groups the turn added are ended; never the process's own
  group, which holds its tool servers. Stop, or closing the chat, while a message is still being sent (the old
  process is closed on a thread of its own, beside the new one) cancels the turn before the message is written.
- **A message steered into it** (`Live::steer`, `priority: "next"`) is read at Claude's next step, after the tool call
  that is running. Until its `command_lifecycle` says `started` it is only in the process's own queue, so the chat
  keeps it in `State::unread_steers`. What was not read when the turn ends (Stop, an interrupt, or a message that
  came during the last answer) goes first in the chat's queue, and that process is closed: it would answer the
  message by itself in a turn nobody follows. A CLI that sends no such marks is taken to have read it.
- **Notes to the user between steps** come as `thinking` blocks from newer Claude models, not as text. With summaries on
  (`showThinkingSummaries`) nothing marks them, but reasoning comes first in a response and a note is a second such block
  right after it (`Notes` in `agents/mod.rs`): that one is put in the chat as `text`. It is not streamed, being a
  sentence or two. A note alone, with no reasoning before it, looks like reasoning and is kept as that.
- **A resumed conversation can answer something else first.** When background commands ended with the last process (the
  app was closed), the CLI begins with a turn of its own about them: an empty `result` whose `origin.kind` is
  `task-notification`, after our message is `queued` and before it is `started`. It is not the answer to our message
  (`begun` in `consume_lines`); taking it for one closed the process before it had read the message.
- **A turn cut off because the app closed** ends with an `error` event that carries `cut` (`put_stopped`), not
  "Stopped.". After a crash it is added when the chat is opened again (`end_cut_turn`): the chat was saved with
  `turn_open`, and its last message has no `done`. The page then offers **Continue** (`ui/src/chat/cutOff.ts`), which
  sends an ordinary message. Nothing goes on by itself.
- **Interrupt and send** (`Ask::interrupt`, `interrupt_now` for a queued message; `interrupt: true` on `/api/send` and
  `/api/send-now`) never steers: the message goes first in the queue and the turn is stopped, as steering does for an
  AI that cannot be steered. The page sends `steer: true` with it, for another computer's older app. In the box it is
  the Interrupt button or Alt+Enter (`ui/src/chat/busySend.ts`).
- **When it fails**: could not start, or died before the turn showed anything: the same message goes to a per-turn
  process at once. Showed no sign of having read the message within 90 s (`START_WAIT`, `watch_start`): ended, the
  message sent per turn, and the chat stays on a process per turn. Died mid-turn: said as before ("exited
  unexpectedly", or its error output), not sent twice; the next message starts a process with `--resume`. Died
  between turns: replaced without a word. A turn whose `result` is a failure (signed out, a conversation that
  cannot be resumed): the process is closed, its stdin first and its output read to the end, so the reason it gives
  on its error output is the turn's ("No conversation found" reads as it does per turn). Two failures in a chat
  keep that chat on a process per turn for the rest of the run. `FRIDAE_CLAUDE_PER_TURN=1` forces a process per
  turn everywhere. Windows always uses a process per turn (the interrupt was not measured there).
- **Closing** (stdin closed, 5 s to exit, then its tree ended): an expert's or helper's after every turn (they hold
  nothing between jobs); a chat's after 10 minutes idle (`claude_live::IDLE`), or when more than 3 idle ones are open
  (`KEEP`, longest idle first; `keep_lives` looks every 15 s); when the chat is closed or switched to another AI; all
  of them when the app quits. A kept process is in the process ledger like any other.
- **Tests**: `src/live_tests.rs`. Six recordings of a kept process (`tests/fixtures/claude/live-*.ndjson`: a plain
  reply, two messages, a tool call, Stop while a shell command ran with a message after it, a process killed
  mid-turn, a background task and the turn Claude Code then started by itself) replayed through `consume_lines` and
  `after_turn`; the launch key for every setting a turn is started with (`ClaudeLaunch::new` takes them all, so a
  new one cannot be added without it); and whole turns against a stand-in process (a shell script that answers as
  Claude Code does on the wire): one process across messages, a restart with `--resume` for other arguments, Stop
  confirmed, ignored, before the start, in a tool call and while sending, every way of failing, helpers, idle
  closing, quitting.
- **Known and left**: the instructions list the other named or busy chats (`team_prompt`), so a studio run's Lead
  starts a new process whenever that list changes (safe, about a second each; moving the list into the message
  would change what every AI is told, so it was not done here). An ended run's Lead still in a turn keeps its
  process until the idle rule closes it.
- **Trying it by hand** with the scratch copy above: a scratch HOME hides Claude Code's sign-in (keychain), so give
  the Claude child the real one with `FRIDAE_CLAUDE_HOME=$HOME` (debug builds only, compiled out of release builds;
  the app's tool server gets the app's HOME back in its entry), add `USER=$USER` to the `env -i` line (without it
  Claude Code reports "Not logged in"), and link `<scratch>/home/.local/bin/claude` to the real program. Pick Haiku
  under the message box first: each turn uses the user's Claude plan. `work/processes/<app pid>.json` then shows one
  `claude` entry across several messages.

- **Starting processes**: nothing in the app calls `Command::spawn`, `output` or `status` itself. Every start (each
  AI, `ps`, `kill`, `git`, the kit's Python, OpenCode's server, the system's opener) goes through `paths::Start`
  (`start`, `run_output`, `run_status`), which holds one lock across the making of the pipes and the start, never
  while the child runs; `app-rs/clippy.toml` forbids the bare methods. Why: on a Mac a new pipe is not
  close-on-exec from the moment it exists, so a process forked by another thread in that moment keeps the pipe's
  end. Measured before this: a kept process being replaced, whose closing begins with a `ps`, was left open about
  once in a hundred replacements, because its replacement held `ps`'s pipe. After: the test that replaces Claude's
  kept process, alone on one thread, 3,200 runs with no failure.
- **A list of tool servers that is a symbolic link** (`<game>/.agents/mcp_config.json`, or `.agents` itself; Codex's
  `.codex/config.toml` the same) is neither written through nor replaced: the app makes no such link, and one that
  came with a game's folder may name any file. The list is then not written, and a Gemini chat that runs a process
  per message is told why its tools may be missing (`antigravity::LIST_IS_A_LINK`).

## Gemini: commands that are refused, and generated images

A Gemini chat is one `agy` process per message (`antigravity.rs`), in `--mode accept-edits` with the app's settings
for the session. Measured with agy 1.5.15, Gemini 3.8 Flash at low effort:

- **A refused command no longer ends the turn.** Headless agy cannot ask, so a step that needs approval is
  "auto-denied" and the turn ends there with nothing said (`explain` words it for the chat). Outside Full auto the
  settings now carry `"deny": ["command(*)"]`: the command's step ends in `ERROR` ("Permission denied for
  unsandboxed(...). Matches user-configured deny rule."), the model reads that and carries on, the result is
  `SUCCESS`, exit 0, nothing on stderr. Two recordings, both replayed by `replay_tests.rs`:
  `tests/fixtures/gemini/command-refused-softly-then-image.ndjson` (`echo hello-from-shell`) and
  `commands-refused-softly-and-own-server-list.ndjson` (`/bin/echo one`, `echo two | tr a-z A-Z`,
  `echo three && echo four`: a path, a pipe and two joined commands are covered by the one rule). The programs the
  user allowed are still not handed to agy (it runs commands through zsh, which reads the user's `.zshenv`). Full
  auto is unchanged (`--dangerously-skip-permissions`, no command rule). Gemini is told in its standing text
  (`text/gemini_turn.txt`, chosen by `agents::running_text`). Each refused command also gets a card in the chat
  (`antigravity::refused_card`, an `Out::Refused` with no "Run it once"): why it was not run, and that on Gemini only
  Full auto runs commands.
- **In Full auto it is told that its commands run** (`text/other_ai_full.txt`, for ChatGPT too). Before 2.9.2 every
  mode but the two Gemini ones above got `text/other_ai.txt` ("Shell commands ... are refused here ... never try
  them"), Full auto included, and Gemini believed it: on Windows, in Full auto, it never ran a command and said "Shell
  commands and browser tools are not available in this session" (the user's chats, 2026-12-01).
- **Its own list of tool servers is not its to write.** The deny rules name `<workspace>/.agents/mcp_config.json`
  (by the path the app has, and by the real path when that differs), in every mode, as the kept path's gate does:
  agy starts what that list names and the app keeps entries it did not make. Measured in the second recording: the
  write was refused by `write_file(<path>)`, the turn went on, and `note.txt` beside it was written. agy's rule
  compares case, though, and on a disk that ignores case `.agents/MCP_CONFIG.JSON` is the same file (not measured
  live). So the list is also read when the turn's process is started (`antigravity::list_now`, kept on the chat) and
  put back when the turn is over if it is another by then (`put_back`: removed if there was none, never through a
  link), with a line in the chat. `work/.agents` is one of `paths::app_protected()` too, should agy look for a list
  in the folders above its own (not measured).
- **Its own image tool works with no permission.** `generate_image` is run by a helper agy starts: in the stream a
  step of type `subagent` (`tool_name: invoke_subagent`, `subagent_info.subagents[].type_name: image-generator`), not
  a tool step. The helper runs on a model of agy's choosing (recorded: `gemini-4-hydrogen-tiered-high` under a
  flash-low chat) and calls `generate_image {AspectRatio, ImageName, Prompt}`. The picture (1024 x 1024 JPEG for
  `1:1`, 1376 x 768 for `16:9`) lands in the **parent** conversation's folder,
  `~/.gemini/antigravity-cli/brain/<conversation>/<name>_<ms>.jpg`. **The helper looks at its own picture and may
  make a second one unasked** (seen once: "the stone appears somewhat plump", then `_v2`), which costs the plan twice.
  No event names the file, so `antigravity::Generated` looks in that folder whenever a step is over and at the
  turn's end: an image file that was not there when the turn began is shown in the chat (`Out::Pictures`, copied to
  `work/chat-images` as every chat picture is). Only plain files of 20 MB at most (never a link). A file written in
  the last second and a half waits for the next look, so none is read half written. A picture that lands after the
  turn has ended is not shown.
- **Over ACP** (the kept process, one live turn, `tests/fixtures/gemini/acp-image.wire`): the helper is a
  `tool_call` named `invoke_subagent` (`rawInput: {Model: "inherit", Prompt, Role, TypeName: "image-generator"}`) and
  **agy sends no `session/request_permission` for it**, nor for the helper's own `generate_image`. So the gate was
  never what stopped images there; `acp::decide` now lets a `generate_image` request through should a version ask
  (only with a plain `ImageName` and no path, or one inside agy's folder for the conversation), and `acp::Turn`
  shows the picture the same way (`watch`, looked for at each `usage_update`, finished tool call and the turn's
  end). Not measured: whether a helper's other steps (a command, a file write) are asked about over ACP.
- **When the user switched image generation off** (`gemini_images`, below): a Gemini chat's standing text says so
  and not to use its own `generate_image` (`text/gemini_images_off.txt` in place of `gemini_images.txt`), and the
  kept path's gate refuses `generate_image` and the image helper in every mode (`Rules::images`). On a process per
  message nothing can refuse agy's own tool (no rule for it is known), so there the text is all there is; and a
  conversation that is already running keeps the text it began with.

### `rbx_image` (`rbximage.py`, every AI)

- **`generate`** runs one headless agy turn (`rbxgen.antigravity_image`, shared with `rbx_generate_texture`) that
  asks for the nearest shape of `1:1, 16:9, 9:16, 4:3, 3:4, 3:2, 2:3`, then crops about the middle and resizes to
  exactly `size` with Pillow. **`keep`** brings in an image that exists and costs nothing.
- **The wrapper turn is boxed in**, because its prompt is written by an agent:
  - It runs in an empty folder made for the call, `work/antigravity/turns/<random>`, removed afterwards.
    `work/antigravity` is one of `paths::app_protected()`, so no agent's file tool can plant a
    `.agents/mcp_config.json` (agy starts what one names), the remembered model or the count there.
  - **A call that is ended mid-way leaves nothing.** A cancelled job, or one whose turn is over, gets SIGTERM and
    0.3 s later SIGKILL. While a call holds something (`rbxgen.cleanly`), SIGTERM unwinds it like an error, so the
    `finally` clauses remove the wrapper's folder and give back the file name taken for the picture. Should a call
    be killed outright all the same, the next one sweeps (`rbxgen.sweep`): wrapper folders, and names taken that are
    still empty files (each noted in `work/antigravity/reserved`), once they are half an hour old.
  - `--settings {"permissions": {"deny": ["command(*)", "write_file(*)"]}}`. Measured live: a picture was made under
    both rules (the image tool needs neither).
  - `--model` only ever gets an id matching `^[A-Za-z0-9][A-Za-z0-9._-]*$` that contains `flash`, whether it came from
    `agy models` or from the remembered name (`work/antigravity/models.json`, a day; a file that does not read as
    expected is ignored). The cheapest is a "lite" one first, then the lowest level. When agy opens no conversation
    on that model, the turn is tried once more with none and "no model" is remembered for the day. One time limit
    (420 s) covers the question about models, the turn and that second try; the tool's `OWN_LIMIT` is 600 s.
  - **Only a picture this turn made is taken**: a plain image file directly in agy's folder for the conversation the
    turn opened (`brain/<id>`, the id letters, digits and `-`), written since the turn began, 40 MB at most. A path
    the answer names counts only if it is one of those. Nothing the model or agy wrote is passed on in an error:
    the reasons are the tool's own words (not signed in; quota reached, with only the reset time read out of agy's
    error; "did not produce an image").
- **What it may cost the user's plan.** `paths::GUARDED` has `gemini_images` (Setup, Images: "Agents may generate
  images with Gemini", on unless switched off), handed to the tool server from the app's memory as
  `FRIDAE_GEMINI_IMAGES`, as `FRIDAE_GEMINI_USE_API` is; off, `generate` says so and tells the agent to ask the user.
  `textures_from_antigravity: false` in config.json switches it off too. Starts are counted where the picture is
  made (`rbxgen.antigravity_image`), so a generated texture counts like an image: 12 an hour for one chat
  (`PER_HOUR`, `work/antigravity/spent/<chat>.json`) and 30 an hour for one game's whole team, its Lead and every
  expert together (`PER_HOUR_PROJECT`, `spent/project-<hash of the project folder>.json`). A try that made nothing
  counts too (it may have cost a turn). Past either, the tool refuses with a line telling the agent to ask the user;
  a texture then goes to the user as when there is no source, never to the paid API instead. The cheap model only
  covers the wrapper turn: the picture itself is made by agy's helper on agy's own choice of model, and the helper
  may make two, which the count cannot see.
- **Where it writes.** `<project>/<folder>` (default `art`), never outside the project, never a hidden folder (also
  not through a link inside the project: the real path's parts are judged too), never over an existing file or
  through a link at the file's name (the name is taken with `open(..., "xb")`, a number added when it is in use;
  the picture is written beside it and renamed over it). A name is 80 letters at most. The folder is made and the
  name taken **before** agy is run, and given back if no picture comes. Should the last write fail all the same,
  the picture is saved under `work/images/unsaved` and the answer says where. A chat with no project saves under
  `work/images`.
- **What `keep` reads.** PNG, JPEG or WebP only (Pillow is told the three formats), 60 MB and 50 megapixels at
  most, from: the project; this chat's own folder (`work/gemini|chatgpt|opencode/<chat>`, `work/cursor/chats/<chat>`);
  what the app's own tools write and what the user handed over (`work/images`, `icons`, `textures`, `shots`,
  `attachments`, `chat-images`); and a file at the top of one conversation's folder under
  `~/.gemini/antigravity-cli/brain` (never below it, so not agy's `.system_generated` logs). Judged by the real
  path. With no `size` the picture keeps its own, brought down to 4096 a side. A grey picture with more than 8 bits
  a pixel (a 16-bit PNG) is scaled to 8 bits first.
- **`transparent: true`** (both actions; `cut_out`, numpy and Pillow only). `generate` asks for the subject alone
  on one flat chroma colour the prompt does not seem to want in the subject (magenta, else green, else blue). The
  background's colour is the middle colour of a ring round the border; if under 97% of that ring is within a small
  distance of it, nothing is guessed: the picture is saved as it is and the answer says the background could not be
  removed. Otherwise: a pixel as close to that colour as the border's own noise is background, and so is a darker
  shade of the same hue on a saturated background (a soft shadow, the rim of a dark outline); the two or three
  pixels next to the background are the soft edge, where the subject's colour is carried outward from the pixels
  just further in, a pixel that lies between the two colours gets the alpha of how far along it lies and has the
  background's share taken out of its colour, and a pixel of any other colour (a thin outline) is kept. The cut-out
  is trimmed, scaled to fit inside `size` with a small margin (resized with alpha-weighted colour, never stretched)
  and saved as an RGBA PNG; the answer's `look_at` is a sheet of it over a dark and a light backdrop. A large source
  is brought down before it is cut, to about twice the size asked for (2048 at most, unless more was asked for): the
  cut holds several working copies of the whole picture. An image counts as already transparent only when most of
  the ring round its border is clear (one clear pixel is no transparent background); it is then only trimmed and
  placed. Soft subjects (smoke, glow, fur, glass) cut out less cleanly. Anything in the background's own colour is
  cleared, also inside the subject (a white highlight on white): that is the design, the tool's description says
  it, and when a noticeable share of the area inside the subject's outline was cleared (2% or more, worked out on a
  coarse copy of the mask: what the background cannot reach from the border) the answer says so in
  `cleared_inside` and how to go on. The tool never makes a second picture by itself. One real picture was cut out
  this way (a painted skipping stone on magenta: no visible pixel left that looked magenta).
- Failures are plain words, never a Python error (`rbximage.run` catches everything else). It takes its turn
  among jobs like the other file-writing tools.

## Gemini: one `agy acp` process kept open per chat (built, on request)

A Gemini chat can keep one process, `agy acp`, open across turns, as a Claude chat keeps Claude Code. It speaks the
Agent Client Protocol (ACP: JSON-RPC, one message per line, protocol version 1). `app-rs/src/acp.rs` is the client and
the app's answers to agy's permission requests; `GeminiLaunch` in `agents.rs` is what a process is started with. The
holder of the process (`live.rs`) and every rule for keeping one (`Agent::live_turn`, `read_live`, the `Kept` trait)
are the same code that keeps Claude Code's: an AI can be kept open when `caps.rs` says `live`. Checked against agy
1.5.14. The design is `docs/superpowers/specs/2026-11-22-live-gemini-cursor-design.md`; Cursor speaks the same
protocol through the same client (the section after this one).

**It is not the default.** By default every Gemini message still starts a process of its own (`antigravity.rs`),
because of one measured loss: over ACP agy cuts off every call to a tool server after three minutes ("MCP tool call
... timed out after 3m0s"), whatever limit the server's entry asks for (`timeoutSeconds`, and `timeout_seconds`,
`timeout_ms`, `timeoutMs`, `requestTimeout`, `timeout`, tried together). A process per message has 15 minutes. A
Lead waiting for its experts, a texture waiting for the user and a Blender build take longer than three. agy does
start the servers of `<workspace>/.agents/mcp_config.json` over ACP too (where the per-message limit is set), but
only once a prompt has come: in a session with servers from that list alone, the first message had no tools.
`FRIDAE_GEMINI_KEPT=1` turns the kept process on (`agents::KEPT_ON_REQUEST`; taking Gemini off that list makes it the
default); `FRIDAE_GEMINI_PER_TURN=1` turns it off whatever else is set; Windows is always per message.

- **What goes over the wire**: `initialize` (the app offers no file system and no terminal, so agy edits and runs
  things itself); `session/new`, or `session/resume` with the chat's conversation id; `session/set_mode default`;
  `session/set_config_option` for the model (agy's own id, effort and all, as the per-message `--model` takes it) and
  for `thought_level` when the message sets an effort; then `session/prompt` per message, whose answer is the end of
  the turn (`stopReason`, `usage`). `session/update` notifications in between are read by `acp::Turn` into the same
  `Out` values `antigravity::Turn` gives, so cards, usage and `after_turn` are untouched. The tool servers go in
  `session/new` (`mcpServers`); the app's entries are taken out of the workspace's list for the turn (agy would
  start them a second time) and the list is put back as it was afterwards, replaced whole both times.
- **What was measured** (Gemini 3.8 Flash at low effort, 18 real turns through this client in two rounds, plus
  handshakes that use no model turn):
  - A conversation made by a process per message is resumed over ACP and the other way round (one store,
    `~/.gemini/antigravity-cli/conversations`), with the mode `default` and agy's default model.
  - `session/set_config_option` takes the joined ids (`gemini-3.8-flash-low` sets model and level); a level a model
    does not offer is an error (`xhigh` for Flash).
  - In mode `default` agy asks (`session/request_permission`) before each tool server call, command and file write,
    and before reading a file **outside** its workspace. It does not ask before reading a file inside it, before
    `search_web`, or before `read_file` on a web address (which fails). Per message a read outside the workspace is
    refused too ("required the read_file permission"). Its own allow and deny rules are not applied over ACP.
  - A refusal ends the turn at once with `end_turn` and no text.
  - agy names a server's tools `mcp_<server>_<tool>`: `mcp_rbxkit_rbx_board`, `mcp_Roblox_Studio_get_studio_state`
    (a stand-in server under Studio's name).
  - A tool server's result is not in the stream (the finished `tool_call_update` has no `rawOutput` or `content`);
    a command's is.
  - **Commands run through zsh**, which reads the user's `.zshenv` first (a marker planted through `ZDOTDIR` was
    written; `.zprofile`, `.zshrc` and `.zlogin` were not), whatever `SHELL` the process is given. The command is
    then agy's direct child, in a process group of its own.
  - Cancel: answered `cancelled` (6 ms), the running command ended.
  - Signed out: `session/new` answers `-32000 Authentication required`. Closing stdin: exit in under half a second.
- **agy carries on by itself after a turn.** Measured (`acp-background.wire`): `sleep 61` went to the background
  after five seconds, agy ended the turn with the tool call still open, and when the command ended a minute later
  it asked the model again and wrote an answer, with nothing sent. So a turn that ends with a tool call open has its
  process closed at once with everything it started (`End::background`; the chat is told in one line), and the
  reading thread ends a process at the first answer, tool call or permission request that comes with no turn of
  the app's on it (`acp::stray`, `Live::strayed`), as for Claude Code.
- **The app is the gate** (`acp::decide`), in every mode, because agy's own rules do not apply here. What no file
  tool may write comes from `paths::never_written`, the one list OpenCode's rules are made from too (the app's own
  files, the app's OpenCode store, every hidden name in the home folder and its `Library`), plus the workspace's
  `.agents/mcp_config.json` (agy starts what it lists); `paths::ASK_ME_NEVER_UNDER` (`.git`) is shared the same way.
  - Every mode: a request that cannot be read is refused (no tool call, no id, arguments that are no object, a
    path argument that is not text); so is a tool of kind `switch_mode`; the app's tool servers' tools pass
    (`rbxkit`'s only when the tool is an `rbx_` one, so a server named `rbxkit_x` is not taken for it). After Stop
    every request is answered `cancelled`.
  - **Ask me**: no command runs by the app's say alone, also for an allowed program: the app's check
    (`paths::command_allowed`) is written for `/bin/sh` and agy's shell reads the user's start-up file. Each
    command gets a card: "allow this program" for one not allowed, else why and "Run it once", which lets that
    exact command through one time (`COMMANDS_BY_APP`; the cards and the one-time store are `opencode::decide`'s).
    A write passes inside the chat's workspace (the game, or the chat's own folder) or agy's scratch folder for
    that conversation (`antigravity-cli/brain/<id>`), never under a `.git` folder in any case of letters (a hook or
    an alias there would run with an allowed `git`), never to what no file tool may write, and never to a place
    that holds such a file (a delete or move of the folder above it). A read agy asks about passes inside the
    workspace, the kit, attachments and chat pictures, and never for the app's own settings, saved chats or the
    other protected files. A path that is relative or has `..` cannot be judged and is refused. Anything else is
    refused with a line naming it. The agent is told what was refused with the user's next message (agy takes no
    reason with a refusal).
  - **Full auto and Studio**: the mode stays `default` and everything passes except a file tool's write to what no
    file tool may write (compared in any case of letters, so `CONFIG.JSON` is refused: stricter than a process per
    message, where agy's rule compares case), a write that names no file, and an unknown tool that names a path the
    app cannot check. A relative path is taken from the workspace. `--dangerously-skip-permissions` is not used.
  - A session seen in another mode than `default` is ended. The answer picks agy's option by its `kind`
    (`allow_once`, `reject_once`), never an "always".
  - What the gate cannot see: reads inside the workspace and web searches (agy does not ask), and what a command
    the user let run does. Tool names in `WRITERS` and `READERS` are only those seen in a recording; other tools
    are told by ACP's `kind`.
- **Pictures**: a tool server's result does not reach the app, so `rbxkit_mcp.py` notes the image files of each
  result (`note_pictures`, one JSON line per result) in the file the app names in its entry
  (`FRIDAE_TOOL_PICTURES`, `work/tool-pictures/<chat>.jsonl`, one of the protected folders, emptied at each turn's
  start), and `acp::Turn` shows the new lines' pictures when an `rbx_` call completes, through `pictures_in` as per
  message. A missing or unreadable file shows nothing. A process per message is not handed the variable. Pictures
  the Studio server returns as image data are not recovered (per message they were only found by a path in the
  text, too).
- **The launch key** (`GeminiLaunch::key`): the program, the workspace, the tool servers with their environment,
  the model, the effort, the mode, the chat, every folder and protected place the gate decides by, agy's data
  folder, the pictures file, the provider-keys switch, the allowed programs, and a fingerprint of every guarded
  setting but the model picked for OpenCode, which no Gemini or Cursor process is started with (`paths::GUARDED`,
  `guarded_print`; a hash, since one is the Gemini key). Any change closes the process and the next one
  resumes the conversation. The gate's rules are built per message as well.
- **One process on a conversation.** agy keeps a conversation in a file of its own, so a turn (kept or per message)
  first waits until the chat's earlier kept processes are gone (`State::retiring`, `Kept::alone`, at most 12 s;
  Stop ends the wait). A `session/resume` that fails is tried once more a second later; only agy's own "Failed to
  read session" (measured for an unknown id) then starts a new conversation, and the chat is told; any other error
  gives the process up and the message goes per message with the conversation kept.
- **Standing instructions** still go on top of a conversation's first message, exactly as per message. On the kept
  path the text is `text/gemini_kept.txt` (commands are asked about; a command must finish inside the turn).
- **Stop**: before agy has shown work on the message (an answer piece, a tool call, usage above zero), the process
  is ended at once, tree and all, and the next message resumes: a cancel that early was not measured. After that,
  `session/cancel`, and `STOP_WAIT` for the prompt's answer; then the kill. A Stop that lands in a tool call gives
  the process up afterwards, as for Claude Code.
- **When it fails** is `read_live`, as for Claude: could not start, another protocol version, `set_mode` refused,
  or died before anything was shown: the same message goes to a process per message, once (checked live with a
  process killed at its start). A model or effort agy does not offer over ACP: per message too, not counted as a
  failure. Died mid-turn: said, not sent twice. Signed out: said once, no second process. `stopReason: refusal` is
  said as a usage limit (read in t3code, not measured), in words `usage_limit` knows. Two failures keep the chat
  on a process per message for this run.
- **Known and left**: the three-minute limit above stands, but no longer loses anything: the app's tool server
  answers inside it and keeps longer work going as a job ("Long tool calls" below). A command still running when its process is killed from
  outside is left to end by itself. A process that stops answering after it has a session falls to the 20-minute
  stall guard, not to the start watchdog (a model may think longer than the watchdog's 90 s before its first
  line, so silence after a prompt cannot be told from work). A real usage limit was not seen.
- **Tests**: `acp.rs` (every decision of the gate, the answer's option, stray lines, stop reasons, long waits,
  pictures), `tests/test_tool_pictures.py`, and `src/acp_tests.rs`: the launch key for every setting; fifteen
  recordings (`tests/fixtures/gemini/acp-*.wire`) played back by a stand-in process that waits for a line wherever
  the app sent one, compares it with the line the app sent when recorded (a request by its method, an answer to
  agy whole) and writes agy's lines in between; and turns against a stand-in that answers as agy does (one process
  across messages, a restart that resumes and waits for the old process, Stop early, confirmed and ignored, a
  request after Stop, a resume tried twice, every way of failing).
- **Recording**: `FRIDAE_LIVE_RECORD=<folder>` (debug builds only) writes everything a kept process is sent (`> `)
  and writes (`< `) to `<folder>/<ai>-<pid>.wire`. Fixtures are whole lines of such files cut at turn boundaries and
  scrubbed: the scratch folder becomes `/scratch` (the tests put their own folder there), session ids
  `00000000-…`, the plan's name, the home folder and user name. `acp-resumed-per-message.wire` is the research
  probe's recording. Recordings made before the app stopped approving commands by itself are played with the
  user's "Run it once" standing in for that approval.
- **Trying it by hand** with the scratch copy above: `FRIDAE_GEMINI_KEPT=1`; a scratch HOME hides agy's sign-in, so
  give agy the real one with `FRIDAE_AGY_HOME=$HOME`, keep its conversations out of yours with
  `FRIDAE_AGY_DIR=<scratch>/gemini` (`agy acp --gemini-dir`; a process per message cannot be given one and writes
  to `~/.gemini`), set `FRIDAE_AGY=$HOME/.local/bin/agy` and `{"chat_ai": "gemini"}`, and **pick the cheapest model
  and Low effort before the first message** (the menu starts on agy's first model). `FRIDAE_STUDIO_STANDIN=<a
  Python tool server>` puts a stand-in under Roblox Studio's server name; `FRIDAE_AGY_SHELL` sets the SHELL agy is
  told of (all debug builds only). `agy models` runs with the real HOME at start and writes its own housekeeping
  under `~/.gemini/antigravity-cli`. `work/processes/<app pid>.json` shows one `gemini` entry across messages.

## Cursor: one `cursor-agent acp` process kept open per chat (removed: it ran in Ask me only)

This is the record of what was measured; the code went with Ask me ("Good to know"). A chat whose conversation is still
from such a process gets a new one that is handed the chat so far (`CursorLaunch::next`).

A Cursor chat can keep one process, `cursor-agent acp`, open across turns. It is the same client as Gemini's
(`acp.rs`, as `acp::Agent::Cursor`), the same holder (`live.rs`) and the same rules for keeping a process
(`Agent::live_turn`, `read_live`, the `Kept` trait); `CursorLaunch` in `agents.rs` is what a process is started with.
Checked against cursor-agent 2026.11.22 on the model Auto. How Cursor runs per message is the next section; this one
is what differs when it is kept.

**It is not the default, and it is for Ask me only.** `FRIDAE_CURSOR_KEPT=1` turns it on (`agents::KEPT_ON_REQUEST`);
`FRIDAE_CURSOR_PER_TURN=1` turns it off whatever else is set; Windows does not offer Cursor at all. An expert, a
helper or the researcher never runs on it, whatever the switch says (how experts and studio runs work is not changed,
and none was seen on a kept process). Three measurements decide what else runs on it (`CursorLaunch::fits`):

- **Cursor's sandbox is not applied over ACP**, so Full auto and Studio always run a process per message. Measured:
  started with `--sandbox enabled` (and with `sandbox.mode: enabled` in its settings file too), a command not on the
  allow list is asked about instead of run sandboxed, and when the request is answered "allow once" it runs with no
  sandbox: `touch /x` failed with the disk's own "Read-only file system" and `curl` reached the network. The same
  commands on a process per message with the same flag ran unasked inside the sandbox ("Operation not permitted",
  no network).
- **A tool server's call is cut off after 60 seconds** ("MCP error -32001: Request timed out"), whatever the server's
  entry asks for (`timeout`, `timeoutMs`, `timeout_ms`, `requestTimeout`, `timeoutSeconds`, `timeout_seconds`,
  `toolTimeout`, `tool_timeout`, together) and whatever `MCP_TOOL_TIMEOUT` or `MCP_TIMEOUT` say; Cursor sends a server
  no progress token, so the server cannot keep a call alive either. That is under the 15 minutes the app asks every
  AI for, and was why the kept process was put on request. **A process per message was measured with the same
  60-second limit** (a 90-second call, `MCP_TOOL_TIMEOUT=900000` set as `spawn_turn` sets it): a Lead's `rbx_team
  wait`, a texture waiting for the user or a long Blender call failed on Cursor on either path. The app's tool
  server now answers inside the limit on both paths and keeps longer work going as a job ("Long tool calls" below),
  so this no longer costs anything; the kept process stays on request for the first reason, the sandbox, and for
  how narrow that makes it.
- **Only Auto has a known id on both paths** (`cursor::kept_model`): `auto` per message is `default[]` here. A
  process per message lists 284 model ids (`gpt-5.3-codex-low-fast`), a session 49, each one fixed variant
  (`gpt-5.3-codex[reasoning=medium,fast=false]`); no other spelling is taken (`Invalid model value`), and the plain
  names do not match (`composer-2.5` per message is not `composer-2.5[fast=true]`). A chat on another model runs a
  process per message.

What else was measured, and what the build does with it:

- **A chat keeps the path it started on.** The two kinds of process keep conversations in separate stores
  (`<settings folder>/chats/<hash>/<id>` per message, `<settings folder>/acp-sessions/<id>/` kept) and neither opens
  the other's (`session/load` of a per-message chat: `Session "<id>" not found`). So a chat whose conversation a
  process per message made never starts a kept one; a new chat (or one whose AI was just switched to Cursor) starts
  kept when the message fits. `cursor::chat_saved` looks in both stores; a kept session is saved once it has had a
  message (`store.db`: a session made and never prompted has only `meta.json` and cannot be loaded).
- **The hand-over.** When a message of a kept chat cannot run on a kept process (Full auto or Studio, another model,
  the switch, two failures, a kept process that failed before it showed anything), it goes to a process per message
  as a *new* Cursor conversation: the standing instructions, then the chat so far as text (`handover_text`, the same
  text a switch of AI hands over: the user's messages and the replies, without tool steps), then the message, once;
  the chat says so in one line (`CURSOR_HANDED_OVER`), the kept process is closed, and the chat is a per-message
  one from then on (`CursorLaunch::fall_back`). A process per message is never asked to `--resume` a kept session
  (it would start an empty one under that id without a word).
- **Cursor's own allow list and deny rules are the gate**, exactly as per message: the same `cli-config.json`,
  written by the same code (`cursor::prepare`) before the process starts and again before each turn. Measured over
  ACP: an allowed program and the app's tools run with no request; a write a deny rule covers is refused by Cursor
  itself ("Blocked by permissions configuration"; the stream shows the call as plain `completed`); a program not on
  the list, and a file-tool write outside the workspace folders, arrive as `session/request_permission` (`Not in
  allowlist: <program>`; the file in a `diff`; options `allow-once`, `allow-always`, `reject-once`). **The app
  answers every request no** (`Turn::cursor_request`), never yes and never "always": a program becomes the blocked
  card at the turn's end, as per message; in Full auto's rules (not run this way today) it would get no card. The
  card names the programs Cursor says are missing (`Not in allowlist: curl, git --version` lists each part of the
  command its list does not cover), not the command's first word. **A compound command is asked about for every
  part that is not allowed**, also with an allowed program in it: recorded with `git` allowed, `git --version &&
  ./git`, `git --version; curl ...`, `git --version | cat`, `git $(echo --version)` and `./git` were each asked
  about (`./git`, `curl`, `cat`, `echo`, `./git`), and a planted `./git` never ran. A
  refusal does not end Cursor's turn: the model is told "Rejected" and carries on. After Stop every request is
  answered `cancelled`. `cursor/ask_question` and the like are answered "not offered", so nothing waits on them
  (not seen in a turn).
- **The shell**: `/bin/zsh -c`, each command in a process group of its own as a direct child. On its first command a
  process runs a login, interactive zsh once to copy the user's shell state, which reads `.zshenv`, `.zprofile`,
  `.zshrc` and `.zlogin`; then `.zshenv` again for every command. The same on a process per message. The app
  approves no command by itself on Cursor, so its own command check (`paths::command_allowed`, written for
  `/bin/sh`) is not involved.
- **Tool servers** go in `session/new` (`mcpServers`, with the app's settings in each one's environment as the
  workspace's file has them, `cursor::kept_servers`). Over ACP Cursor does not read the workspace's
  `.cursor/mcp.json` at all (its servers were started neither at `session/new` nor after a prompt, also one of the
  same name), so nothing starts twice; the file is still written, for the fallback. The servers run in the agent's
  own process group. `CURSOR_CONFIG_DIR` is honoured; `CURSOR_DATA_DIR` stays empty. No `worker-server` is started
  (a process per message leaves one, which the app ends).
- **Pictures**: a tool server's result is not in the stream (`rawOutput: {"success": true}`; the model did see the
  picture), so the `tool-pictures` side file is used as for Gemini (`FRIDAE_TOOL_PICTURES` in the app's server's
  entry on the kept path only). Pictures the Studio server returns as image data are lost on the kept path (per
  message they are shown).
- **Usage**: none is reported over ACP (the prompt's answer is `{stopReason}` alone). Each kept turn is logged as
  `{"unreported": true}` with no counts (`usage::Turn::not_reported`), and the usage panel says "N turns not
  reported by Cursor over this connection" beside the counted ones, never zero.
- **What goes over the wire**: `initialize`; `session/new`, or `session/load` with the chat's conversation id (it
  plays the history back before it answers, which is passed over; there is no `session/resume` and no mode to
  set); `session/set_config_option model default[]`; `session/prompt` per message. A tool server's call comes as
  `tool_call` (`title: "MCP: tool"`, `kind: other`) and is named by the update after it (`rawInput:
  {providerIdentifier, toolName, args}`); the chat shows each step once, by the names a process per message gives.
  Cursor thinks before each of its messages, so a thought after text ends that message (two answers with a step
  between that the client is not told of are shown as two: recorded). Signed out: `session/new` answers `-32000
  Authentication required`. A session Cursor does not have: a new one is made on the same process and given the
  message as a conversation's first (the standing instructions, the chat so far as text, the message), and the
  chat is told in one line.
- **Ending it**: `cursor-agent acp` does not exit when its stdin closes, so the holder ends it with a signal
  (`Live::ends_by_signal`: SIGTERM to each group of its tree, SIGKILL to what is left after the grace) instead of
  waiting `CLOSE_WAIT`. Stop is `session/cancel` (measured: the turn over 0.05 s after Stop through the app, the
  running `sleep` gone); before Cursor has shown work on the message the process is ended instead, as for Gemini.
- **A command left running**: after a turn, a process group in the kept process's tree that was not there when it
  took the message means something the turn started outlived it (`TurnProc::left_running`: a command, each of which
  Cursor runs in a group of its own; a group a tool server made would count too); the process is closed with all it
  started and the chat is told, as when a turn ends with a tool call open. Cursor putting a command in the
  background was not provoked (an allowed `sleep 47` ran in the foreground to its end).
- **The launch key** (`CursorLaunch::key`): the program, the chat's folder, the kit, the game, the tool servers as
  the app keeps them and as the session is handed them, the model, the mode, the chat, the pictures file, the
  provider-keys switch, Cursor's rules as its settings file is written with them (so the allowed programs and the
  user's own servers), its settings, data and home folders, and a fingerprint of every guarded setting. The
  message and the standing instructions are not in it. A turn waits for the chat's earlier kept process to be gone
  (`Kept::alone`: two processes on one session were not measured).
- **Known and left**: the 60-second limit stands on both paths, but the app's tool server now answers inside it and
  keeps longer work going as a job ("Long tool calls" below). A command still running when the process is killed from
  outside lives on until it ends (seen: `sleep 50` after a SIGKILL). The user's own `~/.cursor/mcp.json` servers
  over ACP were not measured (this computer has none): their tools are denied by name as per message, but whether
  `mcp-disabled.json` keeps them from starting here is not known. Not measured either: a usage limit, a cancel
  before Cursor's first output, `cursor/*` requests in a real turn.
- **Tests**: `acp.rs` (Cursor's tool calls, requests, endings, from real lines), `usage.rs`, and
  `src/cursor_live_tests.rs`: the launch key for every setting, which messages fit, turns against a stand-in (one
  process across messages, the hand-over, a chat that stays per message, load, Stop early, confirmed and ignored,
  every way of failing, a request after Stop, a command left running, closing by signal, helpers kept off), and
  eight recordings (`tests/fixtures/cursor/acp-*.wire`: a tool, an allowed program, a refused one with its card, a
  refused write and a second message on the same process; Stop mid-command; a process killed mid-turn; a session
  Cursor does not have; two messages with no tool between; signed out; the five compound commands with nothing
  allowed, and with `git` allowed), made through the app and scrubbed as Gemini's.
- **Trying it by hand** with the scratch copy above: `FRIDAE_CURSOR_KEPT=1`, `FRIDAE_CURSOR_HOME=$HOME` (a scratch
  HOME hides the sign-in; without it you get the signed-out line), `FRIDAE_CURSOR=$HOME/.local/bin/cursor-agent`,
  `{"chat_ai": "cursor"}`. Cursor's settings and sessions are then under the scratch home's `Library/Application
  Support/Fridae Studios/cursor`. `FRIDAE_LIVE_RECORD=<folder>` records each kept process.
  `work/processes/<app pid>.json` shows one `cursor` entry across messages.

## Long tool calls: an AI that cuts tool calls off

Two AIs cut every call to a tool server off after a fixed time, whatever the server's entry or `MCP_TOOL_TIMEOUT` asks
for (measured, the two sections above): **Cursor after 60 seconds**, on a process per message and on its kept process
alike, and **Gemini's kept process after three minutes**. Fridae's own tools often run longer (a Lead's `rbx_team
wait`, a texture waiting for the user, Blender, some Studio calls). So for those AIs the app's tool server answers
every call in time and keeps longer work going as a job. The design is
`docs/superpowers/specs/2026-11-22-long-tool-calls-design.md`.

- **The number** is in the capability table (`caps.rs`): `tool_call_limit` (a process per message) and
  `tool_call_limit_kept`, seconds; Cursor 60 and 60, Gemini none and 180, none for the others. `caps::call_budget`
  takes a margin off (a sixth, at least 15 s: 45 and 150) and `jobs::set` puts it in the app's tool server's entry as
  `RBXKIT_CALL_BUDGET`, with `FRIDAE_TOOL_JOBS` (below), where that AI and path has a limit: for Cursor in the
  workspace's `.cursor/mcp.json` and in the servers a session is handed (`CursorLaunch::new`), for Gemini in the
  servers a session is handed only (`GeminiLaunch::new`; `per_turn` takes it out again). Claude's, OpenCode's and
  Gemini's per-message entries have neither, and **with no budget the tool server behaves exactly as before**: the
  same tools listed, calls answered one at a time on the one thread, the same results (the Python tests from before
  this pass unchanged).
- **With a budget** (`rbxkit_mcp.py`, "long calls"): each `tools/call` is answered on a thread of its own, timed from
  when it was read. A tool runs as a **job**: a child process of the server (the same program, `RBXKIT_JOB_CHILD=1`,
  without the budget and the notes files in its environment) that runs that one tool exactly as the server would
  have and writes the result back whole, with the picture files it would have noted. If the job is done inside the
  budget, the call returns its result, byte for byte what the tool returns without a budget. If not, the call
  returns `NOT FINISHED YET. This is not the tool's result: <tool> is still working as job "job-…" (N seconds so far)
  and nothing has failed.` and how to pick it up; `isError` is false. The work carries on in the server.
- **`rbx_job`** is listed only when there is a budget. `wait` (job) returns the finished job's result exactly as the
  tool returned it, text and pictures, once (the pictures are noted in `tool-pictures` at that moment, so a kept
  chat shows them with the call that handed them over), or the same `NOT FINISHED YET` answer when the budget runs
  out again. Without a job name it takes the chat's only job. `list` shows the jobs; `cancel` ends one with all it
  started. A job that failed gives its error result once, as the tool gave it.
- **Not jobs**: `rbx_guide`, `rbx_studio_snippet`, `rbx_studio_lock` and `rbx_board` (instant; answered by the
  server itself, one at a time). `rbx_team` (its `wait` is already a wait: its timeout is capped two seconds inside
  the budget, and its own answer says who is still working and to call wait again). `rbx_promo`'s `render` and
  `job` (renders are the server's own threads and already return a job id: their waits are capped the same way,
  `_promo_wait`); its other actions are jobs. **A texture waiting for the user is a job**, not a wait that returns:
  the design says such waits "need no job", but `rbxgen.ask_user` withdraws the user's card the moment it returns,
  so the wait has to carry on somewhere, and the job is where.
- **One at a time**: jobs run one after another in the order the calls were read, as every call did on the one
  thread (calls an AI sends together keep their order: a call takes its place in line before the next one is
  looked at). A call behind a running job waits out the budget, then answers `NOT FINISHED YET … has not started.
  It is queued behind job-… (rbx_blender), because the rbx tools that make or change files run one at a time`. The
  reason is shared files: two texture calls write one folder's `_check.png`, Blender and a package or an icon read
  and write one model's files, a checkpoint commits the project while another tool writes into it. Only the tools
  in `BESIDE` run beside others, each with its reason there: `rbx_market`, `rbx_research` (they read the web and
  write no file), `rbx_economy` (a calculation), `rbx_doctor` (looks for programs). `rbx_vault` is not among them:
  it keeps an index cache in the work folder.
- **A job's longest life** (`_job_life`): the tool's own time limit where it has one, plus 20 seconds for the tool
  to say so itself (`rbx_blender`: its `timeout`, 600 by default; the `run_rbx` tools 600; a generated texture
  720; `rbx_doctor` 120), otherwise 15 minutes, and never more than 15 minutes whatever a model asks for
  (`JOB_LIFE`: what a process per message gives one call). It runs from when the job's process starts, not from
  when it was queued. Past it the server ends the job with all it started, and `rbx_job wait` returns that once as
  an error ("was ended: it ran for N seconds … Do not wait for it again"). A wait on a job that is gone always
  says so ("No job … do not wait for it again"), never `NOT FINISHED YET`. **The app bounds the AI as well**
  (`paths::JOB_POLL_LIMIT`, `watch_stall`): a turn whose tool calls have all been `rbx_job` for 30 minutes (twice
  a job's longest life, so a job queued behind another is covered) is ended and the chat told why. Each wait is
  output, so the stall guard alone would never see such a turn.
- **Nothing outlives the job, the turn or the server.** A job child leads a process group of its own. **When a job
  ends, for any reason, what is left of its group is ended**: when it returns by itself (its output has ended; if
  `ps` shows another member of the group, SIGTERM, 0.3 s, SIGKILL), at its longest life, when cancelled or dropped
  (SIGTERM, 0.3 s, SIGKILL). A program a tool started and left behind, such as Blender after `run_rbx` gave up on
  it, goes then, and a child that ignores SIGTERM too. A group is only ever signalled while its leader is unreaped
  (the leader is reaped in one place, `_run_job`, under the job's own lock, which whoever signals also holds), so
  the group's number cannot have become another process's. The server ends every job when its input closes and
  when it gets SIGTERM, SIGHUP or SIGINT (handlers installed only with a budget). Should the server be killed
  outright, a small watcher (the same program, `RBXKIT_JOB_REAPER=1`, started with the first job, in the server's
  own process group, holding a pipe from it) kills the job groups when the pipe closes. The app's own Stop reaches
  the groups as well (`procs::tree_groups`).
- **The turn's end** (`app-rs/src/jobs.rs`). The server notes each job in `work/tool-jobs/<chat>.jsonl`
  (`FRIDAE_TOOL_JOBS`; the folder is one of `paths::app_protected`, like `tool-pictures`): `{"job", "tool", "at":
  "started"}`, and `{"job", "at": "collected"}` when its result was given back or it was cancelled. After every turn
  (`Agent::drop_jobs`, from `after_turn`, and from a kept turn before it looks for commands left running) the app
  reads it (its first 256 KB): jobs started and not collected are work thrown away, and the chat is told in one
  line ("The turn ended before the result of rbx_blender was collected, so that work was ended with the turn and
  thrown away."; only a name like `rbx_…` is ever printed from the file, anything else reads "a tool"). **An
  expert's Lead is told too**: the line is added to the result the expert hands back (`team::with_lost_work`). On a
  process per message the server has gone with the turn. A kept process's server lives on, so the app appends
  `{"turn": "ended", "at": <now>}`; the server (which reads the file five times a second once it has had a job)
  ends every job it noted up to that time and answers `{"dropped": [..], "at": <the same>}`, which the app waits
  up to three seconds for, then empties the file. A server that did not answer in time is left the line alone to
  act on when it reads it; because the line carries its time, a job of a later turn is never ended by it.
- **Chats are apart** by construction: jobs are in the memory of one tool server, and each chat has its own. A job
  name (`job-` and twelve random hex digits) means nothing to another chat's server. The notes file names jobs and
  tools only, never arguments or results.
- **What agents are told**: `text/long_calls.txt`, added to the standing instructions of every agent (a chat, a
  Lead, an expert) on an AI and path with a budget (`agents::long_calls_told`: Cursor always, Gemini where its kept
  process may run): a `NOT FINISHED YET` answer means call `rbx_job` `wait` again, not report back or end the turn.
  Claude's and OpenCode's instructions are unchanged.
- **Measured with real turns** (2026-11-22; cursor-agent 2026.11.22 on Auto, agy on Gemini 3.8 Flash at low effort;
  the stand-in tool `rbx_test_slow`, which waits and returns a line with a word in it and one small picture):
  - Cursor, a process per message, 240 seconds: the call answered `NOT FINISHED YET` at 44 s, four `rbx_job wait`
    calls did the same (92, 138, 185, 231 s), the fifth returned the result, and the model said "Result word:
    **MARBLE**"; the picture was shown. No call was cut off. Recorded: `tests/fixtures/cursor/long-job.ndjson`.
  - Gemini, kept process, 240 seconds: `NOT FINISHED YET` at 150 s, one `rbx_job wait`, the result at 240 s, "The
    tool returned the result word **MARBLE**", the picture shown from the `tool-pictures` notes. Recorded:
    `tests/fixtures/gemini/acp-long-job.wire`.
  - The wording was understood the first time by both; neither reported the "not finished yet" answer as a result
    or as a failure (Cursor's thinking, in the recording: "138 seconds, still need to wait more"). Should a model
    ever do so, change the wording in `_still_going`, and do not add retries in the app.
  - A turn ended with a job running: on Cursor by Stop (the turn over at once, the line in the chat, no process
    left), on Gemini by the model ending its turn (told to; the line 0.5 s later, the job's process gone, the kept
    process and its tool server still there).
  - `rbx_team wait` asked for 100 s on Cursor returned after 42 s, and asked for 170 s on Gemini's kept process
    after 147 s, each saying who was still not finished. Both were cut off before.
  - These turns ran before the review's fixes (one job at a time, a job's longest life, what a job leaves behind,
    the app's bound on waiting); the answer a model reads for work still going is unchanged, and no real turn
    was run after them.
- **Trying it by hand**: `FRIDAE_TEST_TOOLS=1` (debug builds only) gives the app's tool server `RBXKIT_TEST_TOOLS=1`,
  under which it also offers `rbx_test_slow` (`seconds`, `word`); it is never listed otherwise. To record a process
  per message, stand a script where `FRIDAE_CURSOR` points that passes its arguments to `cursor-agent` and copies
  its output with `tee`.
- **Before installing a build**: `python tests/long_calls_proof.py "<build>/Contents/Resources/tools/fridae-cli"
  --mcp` runs six calls against the packaged tool server (the tool list, a real tool as a job child and how long
  that took, a call past the budget, two waits, a job left running, nothing left once its input closes) and exits
  non-zero on any difference; `RBXKIT_TEST_SERVER="<the same command>" python -m unittest tests.test_long_calls`
  runs the whole file against it. In a build a job child is `fridae-cli --mcp` with `RBXKIT_JOB_CHILD=1`
  (`rbxpaths.mcp_command`); **no build has been run this way yet**.
- **Known and left**: A call the AI has cancelled (`notifications/cancelled`) answers nothing and takes no result,
  but its job runs on until collected, its life or the turn's end. A turn's end with a kept process whose tool
  server has died waits the three seconds out (the app cannot tell a dead server from a slow one; only when jobs
  were outstanding). Every job costs a process start (about 0.09 s from source; `rbx_stage` and `rbx_vault` are
  called often and stay jobs: a stage's checkpoint may run git for longer than a budget, and the vault writes its
  index cache). `rbx_promo`'s render thread cannot be ended by Stop, as before. On Windows a job is ended with
  `taskkill /T` and there is no watcher (no AI with a budget runs there today). The page shows `rbx_job` as one
  more step ("Waiting for work that takes a while"), not as part of the call it waits for. A tool's result that
  names a picture in a folder with letters outside ASCII is not given its picture (the result writes them as
  escapes; with or without a budget, found while testing).
- **Tests**: `tests/test_long_calls.py`, 20 tests against real server processes over their pipes: no budget, nothing
  added; with one, in time, the same result (also for `rbx_economy`, a real tool, run as a job); pictures noted
  when given; two waits; once only; cancel with a child that ignores SIGTERM; a job that hangs ended at its life,
  said once, the next in line then running; each tool's longest life; a child left behind by a job that returned,
  gone when the result is given; two calls sent together run in order and the second names the first; which tools
  run beside others; **two real `rbx_texture` calls on one folder sent together** (needs numpy and Pillow: each
  gets its own sheet, the second queued behind the first); a call the client cancelled; the team wait; two chats'
  servers apart; the notes, the turn's end and a late line of an earlier turn; and the server closing, told to end
  and killed outright, each with such a child. `tests/long_calls_proof.py` (above). `jobs.rs` (the entry, the
  notes, the turn's end with and without an answer, names from the file, and **both sides together**: the app's
  `end_turn` against a real tool server with a job running); `caps.rs`; `acp_tests.rs` and `cursor_live_tests.rs`
  (the entry on each path, in the launch key); `agents.rs` (Claude's entry has none, who is told, the line in the
  chat and in a Lead's result, a turn that only waits past any job's life ended); the recordings above.

## Cursor as a chat's AI

A chat can run on Claude (Claude Code), Gemini (Antigravity's `agy`), Cursor (`cursor-agent`, the Cursor Agent CLI) or
OpenCode (`opencode serve`, see the next section);
ChatGPT (`codex`) is still in the code but not offered in the window. `paths::AIS` lists them and everything that
branches on the AI goes through it (`find_ai`, `switch_ai`, helpers and studio runs via `helpers_work`, research).
Cursor is `app-rs/src/cursor.rs`, checked against cursor-agent 2026.11.22; its header says how a turn runs.

- **Found** by `paths::find_cursor`: `FRIDAE_CURSOR`, then `cursor-agent` on PATH, then `~/.local/bin/cursor-agent`
  (its installer's place; `widen_path` adds that folder for an app opened from Finder). Not the `agent` alias.
- **A turn**: `cursor-agent -p --output-format stream-json --trust --approve-mcps --workspace <chat folder> --add-dir
  <kit> [--add-dir <game>] [--model <id>] [--resume <chat id>] --sandbox disabled|enabled`, the message on stdin (no
  length limit from a command line). Standing instructions go on top of a session's first message, as for Gemini
  (`with_instructions`), but with Cursor's own text (`text/cursor.txt`, filled by `cursor::instructions`): its working
  folder is not the game's, it may run the programs the user allowed (listed), a refused one becomes the blocked card
  and it carries on, Full auto's sandbox, web allowed, never its own settings. The effort setting is not passed and is
  hidden in the menu: Cursor's model ids carry their own effort. Models come from `cursor-agent models` ("id - Name"
  lines, 284 on a paid plan), default `auto`; an empty answer (signed out, offline) is asked again at most once a
  minute from the page's status call; a chosen model the list lacks falls back to the default (`pick_model`). The
  menu shows the list in its own scroll box, with a filter above 12 models, so the run modes stay in view.
- **Resuming**: asked to `--resume` a chat it no longer has, Cursor quietly starts an empty one under that id, so
  before each turn the app checks that Cursor's saved chat is there (`cursor::chat_saved`); if not, the chat starts
  a new conversation handed the chat so far (`stale_cursor_chat`).
- **Events** (`cursor::Turn`): `system/init` (session id, model), `assistant` text, `tool_call` started/completed
  (`mcpToolCall` with `serverIdentifier`/`toolName`, shown as `mcp__<server>__<tool>` so Studio steps are recognised,
  and passed on with its arguments so a Lead's `rbx_team wait` is not counted as progress; `getMcpToolsToolCall`
  and its bookkeeping steps (to-dos, plans, lint reads) are not shown; shell, edit, read, delete, glob, grep, ls, web
  search have Claude Code's names). A step's id is `call_id`, or the `toolCallId` inside it. Pictures come back in
  `result.success.content[].image.data` (base64), as Claude Code's do. A refused shell command (`result.rejected`)
  becomes the same `blocked` card Claude Code's `permission_denials` give. `result.usage` (`inputTokens`,
  `outputTokens`, `cacheReadTokens`, `cacheWriteTokens`) is logged under `ai: "cursor"`; `outputTokens` is taken to
  include `reasoningTokens` (not checked against Cursor's dashboard). Cursor reports no cost and no plan limits. A
  failed `result`, or an `error` event mid-turn, counts as a failed turn (`Out::Failed`).
- **Where its files go (the MCP route)**. Nothing in the user's Cursor setup and nothing in the game's folder:
  - each chat works in `work/cursor/chats/<chat id>/`, whose `.cursor/mcp.json` (the whole file is the app's) holds
    the agent's servers, and which has an empty `.git` folder: Cursor takes the nearest folder with `.git` as the
    project's top, and a work folder inside a git repository (running from source) would otherwise point it at the
    repository's `.cursor/mcp.json`. The game is added with `--add-dir`, so its own `.cursor/mcp.json` is not loaded.
  - `CURSOR_CONFIG_DIR` (its `cli-config.json` with the app's permissions, and its saved chats) and `CURSOR_DATA_DIR`
    (approvals and trust per workspace) are `config` and `data` under `~/Library/Application Support/Fridae
    Studios/cursor` on a Mac (`$XDG_DATA_HOME` or `~/.local/share` elsewhere): not in Documents, which iCloud may sync,
    since the saved chats and Cursor's account cache (email and name, no tokens) are there. `cli-config.json` is
    rebuilt before every turn, keeping only what Cursor itself stores (model, account and privacy caches:
    `cursor::KEPT`), so nothing a turn wrote there lasts. The user's `~/.cursor/cli-config.json` is neither read nor
    written. The sign-in lives in the keychain, found through HOME, so it still works.
  - Cursor gives a tool server only HOME, PATH and the entry's own `env`, so the app's settings a server reads
    (`RBXKIT_WORK`, `RBXKIT_BLENDER`, `RBXKIT_STUDIO_*`, `FRIDAE_AGY`, Windows' `LOCALAPPDATA`/`APPDATA`/`USERPROFILE`,
    `TMPDIR`; never a key or token) are copied into each entry (`cursor::PASSED`). So a Gemini API key set only in the
    environment does not reach rbxkit in a Cursor chat: it has to be saved in Setup (Setup says so).
  - Cursor starts a helper of its own (`worker-server`, with a TypeScript language server) that outlives the turn,
    in the turn's process group. Once the turn's output ends, and before its process is reaped (so the group's id
    cannot have been reused), `read` sends that group SIGTERM, and SIGKILL from a background thread after 2 s if
    anything is left (`paths::end_group_soon`); the turn's end is not held up. Checked: nothing left after a turn.
  - Cursor still keeps its own housekeeping under the real `~/.cursor` (skills it syncs, `ai-tracking`), and it runs
    the user's hooks from `~/.cursor/hooks.json` (Roblox Studio installs some there, as it does for Claude Code in
    `~/.claude/settings.json`); `FRIDAE_NO_STUDIO` does not stop hooks, for either AI.
- **Permissions** (`cursor::permissions`, written before every turn), allow-list mode: allowed: `Mcp(<server>:*)` for
  our servers, `Shell(<program>)` for each program the user allowed (Setup, or the blocked card), and web pages
  (`WebFetch(*)`, `autoAcceptWebSearch`) as Claude Code's WebFetch and WebSearch are (not tried in a real turn).
  Denied, in every mode: every server named in the user's `~/.cursor/mcp.json` that is not ours (read as Cursor reads
  it, comments and trailing commas allowed; ours wins a name clash); with `FRIDAE_NO_STUDIO`, `Mcp(*studio*:*)`
  (Cursor matches server names without regard to case: measured); `Write(**/.cursor/**)`, the app's Cursor folders,
  the app's `config.json` (it holds the allowed programs), and the home folder's hidden files and folders and
  `Library`. Glob characters in those paths become `?`. Measured with real turns (cursor-agent 2026.11.22):
  - Ask me: a shell command not allowed is refused (blocked card); a tool from any server not ours is refused (it
    needs approval, which nobody gives), so servers from Cursor plugins, which are not in `mcp.json`, are refused too
    (no plugin was installed to try, but any non-allowed server's tool was); a write outside the workspace folders
    (chat folder, kit, game) is refused, e.g. `~/fridae-probe-outside/x.txt`; a write into a temp folder works.
  - Full auto: not `--force` (which lets everything run unconfined and lets other servers' tools through) but the same
    allow list with Cursor's sandbox on (`--sandbox enabled`). Checked in a real turn: our tools, an allowed program
    (`git --version`) and a write in the game folder work; another program runs, sandboxed (`ls /` worked;
    `curl` got no network; `mkdir` in the home folder: "Operation not permitted"); a write outside the workspace
    folders is still refused. Tool servers are not in the sandbox: a test server's tool wrote a file in a folder
    under the home folder outside the workspace, in Full auto with the sandbox on (so `rbx_texture`'s writes to
    `work/vfx` work there; a Studio tool was not tried, since nothing here talks to Roblox Studio).
  - The user's own tool servers (`~/.cursor/mcp.json`) are not even started: `--approve-mcps` approves every server
    Cursor finds, so the app lists theirs in the chat project's `mcp-disabled.json` (`cursor::write_disabled`, under
    `CURSOR_DATA_DIR/projects/<slug of the chat folder>`), which Cursor reads before starting any. Measured: a server
    named there was not started, the other was. Servers from Cursor plugins are not listed (their names are not known
    here): they may start, and their tools are refused by the allow list.
- **Safety gaps against Claude Code** (what Cursor can do that Claude Code cannot, in the same mode):
  - Ask me: Cursor's file tools may write into temp folders (`/tmp`, `/private/var/folders`), which Claude Code's
    `acceptEdits` would refuse. Writes elsewhere outside the workspace folders are refused, as for Claude Code.
  - Full auto and Studio: none known. Claude Code runs those with every check off; Cursor keeps its allow list, deny
    rules and sandbox, so it can do less. The sandbox is not a hard boundary, though: programs the user allowed run
    outside it (Cursor's `allowlistEscalated`), and a sandboxed command may write inside the workspace folders,
    which include the game's `.git` folder and, when running from source, the kit and its `config.json` (the deny
    rules bind Cursor's file tools, not the shell). The app's own git checkpoints run with hooks and fsmonitor off
    (`projects::GIT_SAFE`, and the same in `rbxproject.py`), so a written hook is never run by the app; a written
    `config.json` (from source only) still takes effect. Claude Code's bypass mode allows all of this too. `cursor::gaps()` holds the one line the page would show under the message
    box when Cursor is picked for Full auto or Studio; it is empty, so nothing shows. A gap found later goes there.
  - A game's own `.cursor/rules` or `AGENTS.md` may be read by Cursor (added folder); a game's `.cursor/cli.json`
    permissions are not loaded (the game is not the project's top), but this was not tested.
  - The rules on publishing, spending and deleting are the app's prompts, the same text Claude gets; nothing in Cursor
    enforces them, as nothing in Claude Code does.
- **Windows setup** detects the Cursor CLI and allows sign-in. Local Cursor chat stays outside `paths::AIS`.
  To turn it on, test on Windows: the permission patterns with `\` paths (do `Write(C:\...)` deny rules and the
  workspace-folder check hold?), ending the worker-server after a turn (`taskkill /T` cannot reach a child whose
  parent has exited, so it likely needs a Job Object), passing the message to `cursor-agent.cmd` (escaping), and
  whether `--sandbox enabled` exists there at all (if not, Full auto has to stay Ask me's rules).
- **Trying it by hand** with the scratch copy above: a scratch HOME hides Cursor's sign-in (keychain), so give the
  Cursor child the real one with `FRIDAE_CURSOR_HOME=$HOME` (debug builds only, compiled out of release builds; only
  Cursor's process gets it; the tool servers get the app's HOME back in their entry) and
  `FRIDAE_CURSOR=$HOME/.local/bin/cursor-agent`; put `{"chat_ai": "cursor"}` in the kit's `config.json`. Each turn
  uses the user's Cursor plan.

## Signing in to Claude Code, Cursor and Gemini

`app-rs/src/signin.rs`; its header has the commands and what was measured. These three run on the user's own sign-in,
the one their tools have outside Fridae too, so the app only asks each tool who is signed in and starts the tool's own
sign-in. **Nothing in the app signs anyone out**: no tool is ever started with `logout`, there is no button for it, and
a test reads every source file of the app, the page and the Python tools to keep it so (the word may stand in
comments and tests only). (OpenCode is different: Fridae's own copy, see the next section.)

- **Who is signed in** (`signin::check`, `Known`, `Answer`): `claude auth status --json` (`loggedIn`, `email`,
  `authMethod`; exit code 1 when signed out, the answer is read all the same), `cursor-agent status --format json`
  (`isAuthenticated`, `userInfo.email`), and for Gemini `agy models`, which is the model list anyway
  (`antigravity::ask_models`): signed out it ends with code 1 and "Error: Please sign in to view available models."
  agy has no command that names the account. An answer the app cannot read is "not known", never "signed out", so no
  Sign in button shows on a guess. A key or a gateway reads as signed in too (`authMethod` api_key, oauth_token,
  api_key_helper, third_party; the reviewer's measurement) and is told apart (`by_key`). Asked at start, after a
  sign-in or a cancelled one, when a turn fails as signed out (`turn_failed`), on every press of Sign in, and from the
  page's status only when the last answer is old (`due`: half an hour after "signed in", five minutes otherwise). Each
  runs with the environment a turn of that AI gets (`tool_env`: `paths::child_env`, and for Cursor the app's own
  config and data folders, `cursor::environment`; measured: Cursor answers "authenticated" with those too), through
  `paths::Start`, in a group of its own and in the ledger, and is ended after 30 seconds (`run_limited`).
- **Sign in** (`login_start`, `/api/signin` with `ai`, `action` login, cancel or check, and `sure`): `claude auth
  login`, `cursor-agent login`, and for Gemini `agy acp` with `initialize` and then `authenticate` for the method
  `oauth-personal` ("Log in with Google", from the `authMethods` agy lists). Each tool opens the browser itself and
  waits for it to come back (Claude Code and agy give the page a `localhost` address to return to; Cursor's link carries
  a challenge and an id instead). The link it prints is on the page too, to open or copy when no browser opened, and
  Claude Code's comes with a box, since the page behind its link shows a code to paste.
  A press while one waits ends it and starts afresh (two presses within three seconds, from two windows too, are one,
  and both answer with its link).
- **No sign-in stands still** (`watch_login`, `login_due`, `login_ended`): one nobody finishes is ended after ten
  minutes (ChatGPT's after fifteen, as long as its code is good for), one the link way that gave no page after 45
  seconds, each said as a failed one with its reason. A pasted code nothing came of for 45 seconds, or that the tool
  refused while it still waits, brings the box back with why. A tool that says someone is signed in (asked every 12
  seconds, twice in a row, only when nobody was before; never agy) has finished, though its sign-in may never end.
  What a tool prints is read by `each_line`: line ends, a spinner's returns, a prompt with no line end, bytes that
  are no text. `reason` keeps the line that says what went wrong, without colours, "Error:" or a program's insides.
- **"Signed in" is the tool's own word**: when it ends, whatever it said, the app asks who is signed in, up to four
  times over five seconds as a keychain takes its time. Nobody: the sign-in failed, and says so. The answer to a
  question from before a sign-out is dropped (`Entry::probe`). A failed try over a sign-in that still works is said for
  two minutes, with who is still signed in.
- **A sign-in that ran out** (`turn_refused`, `expired` in the status): a tool only looks at its disk, so it goes on
  saying "signed in" when the service refuses it. A turn that fails that way marks it: the page asks for a new sign-in
  and one press starts it, with nothing to confirm. A turn that goes well takes the mark back (`turn_went_well`).
- **After a sign-in** what chats on that account kept open is let go (`agents::signed_in_again`): a kept process holds
  the sign-in it began with. A turn that runs is left alone. Models and limits are asked for again.
- **Never over a sign-in that is there without a second press.** These sign-ins are the user's own, also outside
  Fridae, and finishing a new one replaces the old. So a press first asks the tool who is signed in. Only "nobody"
  starts the sign-in (and no answer, for an added account or one just known to be signed out: there is nothing to
  lose); any other answer comes back as `confirm` with a line that says so ("Claude says it is signed in
  as ... Signing in again replaces that sign-in, also outside Fridae. Press again to go on."), and the second press
  sends `sure`. Not measured: whether a tool keeps the old sign-in when a new one is started and cancelled (it takes
  a sign-in to lose). It can be measured safely on a second account's folder once the user has signed one in.
- **The page**: `status.ai.sign_in` (`offered`, `state`, `who`, `expired`, `kept_key`, `login`). `signInView(computer, ai)`
  in `ui/src/ai.ts` says where a sign-in stands, the same for Settings, the model picker and the error in a chat;
  `ui/src/ui/SignInSteps.tsx` shows one that waits: the line, the code, the box, the link (open or copy), Cancel. A
  chat's error does the whole sign-in in place, on the computer the chat runs on, and ends in "You're signed in" with
  Try again.
  With a key on this computer that the switch keeps from the AI, "Not signed in." names the switch.
- **A failed turn** (`signin::failure`, `Agent::put_failure`, the error event's `sign_in`): only Claude Code's plain
  "Not logged in" becomes "Claude is not signed in. Sign in, then send your message again." with the button. Its
  other lines that end in "Please run /login" (a key that is not valid, an account without access) keep the tool's
  words, and get the button only when the last status was an account's, not a key's or a gateway's. Cursor's and
  Gemini's signed-out lines are the app's own, with the button, and so are ChatGPT's (`codex::signed_out`) and
  OpenCode's (`opencode::SIGNED_OUT`), which used to send people to a terminal or to Setup.
- **The button starts one kind of sign-in**: the tool's default (a Claude account, a Cursor account, a Google
  account). People on an API key, a company gateway or an Enterprise plan sign in in the tool itself; the Guide says so.
- **Windows** offers sign-in for installed CLIs. Cursor can be installed and authenticated, but is excluded
  from local chat runners until its Windows workspace handling is verified. Installation and account state
  are separate. The first account check runs after discovery, and a pending login supersedes older probes.
- **Measured** (23 November 2026; Claude Code 2.1.319, cursor-agent 2026.11.22, agy 1.5.15): the three status
  commands signed in (for real) and signed out (a scratch home; for Claude Code a scratch `CLAUDE_CONFIG_DIR` alone
  also reads as signed out, so its sign-in is kept per config folder); the start of each sign-in in a scratch home,
  with a stand-in `open` in place of the browser, ended before anything was done; and the same from the page of the
  dev binary. **Not measured**: a sign-in that completes (how each tool ends then, agy's answer to `authenticate`,
  and that the next status says "signed in"), since that would mean signing in for real.

### Signing in on another computer

Settings › Connections shows one computer at a time (see "Settings › Connections: one computer at a time" below). On
a paired computer's tab a signed-out AI offers **Sign in** (OpenCode's, "Free models only" with Sign in), and the whole
sign-in is finished from this computer's browser: no SSH. **+ Add account** works there too (next bullet but one).

- **The link way** (`signin::link_way`): a sign-in pressed on another computer's page comes through
  `/m/<that computer>/api/signin` with `elsewhere: true`; one on a Fridae with no window (`remote_host::headless`) is
  the same; ChatGPT's is always this way. The tool is started in its own no-browser way, the link and code it prints
  go into the sign-in's state (`status.ai.sign_in.<ai>.login`: `link`, `url`, `code`, `paste`, `pasted`, only while it
  waits), and the page opens the link here with `POST /api/open-link` (this computer's own browser, through
  `paths::open_that`; only the AIs' own sign-in pages, `signin::sign_in_link`; a paired device may not call it).
  Where the tool wants it, what that page shows is pasted back: `/api/signin` `action: "paste"` writes it, as one line
  (line breaks taken out, 4 KB at most, never empty: an empty line cancels agy's), to that waiting tool's input and
  nowhere else. Cancel, the ten-minute limit and the app quitting end it as before, and its link and code go with it.
  The press-twice rule over a sign-in that is there is the same from another computer (`confirm`, then `sure`).
- **Adding an account on another computer**: + Add account on a paired computer's tab sends `/m/<that computer>/
  api/accounts` `{ai, action: "add", elsewhere: true}`. That computer makes the account's folder and starts its
  sign-in the link way (`signin::add_account`, which `/api/accounts` calls with `elsewhere`), so the answer carries
  the new account's sign-in name (`id`) and its link, which opens here; the steps (paste box, Open the sign-in page,
  Cancel) show under that account's row, as for any sign-in elsewhere. Remove goes the same way. A paired device may
  call `/api/accounts` (`remote_host::kept_from_devices` keeps only remote control's own paths, the toolbox `/mcp` and
  `/api/open-link` from it): the paired computer is the user's own, which they allowed when pairing, and Add and Remove
  take only the AIs and folder names `accounts` makes. Which AIs offer added accounts is that computer's own
  (`status.ai.accounts.<ai>.offered`: Claude everywhere, Gemini on Windows and Mac, not on Linux, whose
  `why_not` line shows under a signed-in Gemini). Tested with stand-ins
  (`signin::an_account_added_from_another_computer_signs_in_the_link_way`): Add with `elsewhere` starts the link way and
  answers the link; the same Add on the page here starts the desktop way.
- **What each does** (measured 30 November 2026 in scratch homes, never finished; Claude Code 2.1.333 and agy 1.5.20
  on the Debian server, Claude Code 2.1.319, cursor-agent 2026.11.22 and agy 1.5.20 on the Mac, Codex 0.172.0 on the
  server):
  - Claude Code, `claude auth login`: prints the link (its own line on the server, after "visit:" on the Mac) and
    "Paste code here if prompted >". It reads the code from a pipe: a made-up "abc#def" got "Couldn't log in: That
    code wasn't accepted..." on stderr and exit 1 (so no terminal is needed). It runs `$BROWSER` to open its page.
  - Cursor, `cursor-agent login`: "Open a browser and navigate to this link: ..." and it finds out by itself when the
    page was used. `NO_OPEN_BROWSER` (its own help names it) keeps it from opening one.
  - Gemini, `agy acp --login`: "Open this link in a browser to log in with Google:", the link (Google's, returning to
    antigravity.google), then "paste the authorization code, or the full URL of the page you land on". Read from a
    pipe (a made-up address: "couldn't log in: token exchange failed", exit 1); an empty line or the end of its input
    cancels it ("login cancelled: no authorization code was entered"), so its input stays open while it waits. It
    opens the page with `open` from PATH (Mac). The ACP way the desktop uses answers `authenticate` over SSH with "No
    browser is available here ... Run `agy acp --login` in a terminal", which is why the terminal way is used here.
  - ChatGPT (Codex), `codex login --device-auth`: the link https://auth.openai.com/codex/device and a one-time code
    (in colour, 15 minutes); nothing to paste. Who is signed in: `codex login status`, "Not logged in" on stderr with
    exit 1 (measured); "Logged in using ChatGPT" / "Logged in using an API key" signed in (Codex's source, not seen).
    Run with the environment a ChatGPT turn gets (`paths::child_env`; Codex's own folder, `CODEX_HOME` or `~/.codex`,
    as it inherits it). Connections lists ChatGPT (its own row, not in `ALL_AIS` in index.html, which is also the
    chats' AI picker and offers no ChatGPT yet), so Install and Sign in show there.
  - OpenCode: Fridae's own device sign-in, unchanged; from another computer its link opens here and its code shows
    under OpenCode's row.
- **Nothing opens a browser over there** (`signin::no_browser`): `BROWSER` points at a stand-in that does nothing,
  `NO_OPEN_BROWSER=1`, and PATH starts with stand-ins for `open` and `xdg-open` (in the app's `no-browser` folder).
  Not done on Windows, where none of this was measured: a Windows computer signing in an added account from
  elsewhere may also open its own browser.
- **The page**: the AI's row says "Signing in..." while it waits; under that row (growing out of it) a box says what
  to do on the sign-in page, with its code (and Copy code), a box for what the page showed and Done where the tool
  wants it, Open the sign-in page, and Cancel. That computer's status is read every 3 seconds while a sign-in waits there.
  The page opens the link itself as soon as the press answers. `tests/remote-page/mock.py` with `MOCK_SIGNIN=1` shows
  the flow (a pasted text with "bad" in it fails as Claude Code's made-up code did).
- **Only a real sign-in can show**: that Claude Code accepts the code claude.ai shows and ends well; that agy takes
  the code or address antigravity.google's page ends on; that Cursor and Codex end by themselves once the page is
  used; Codex's signed-in words; and that each next status says "signed in".

### Settings › Connections: one computer at a time

The AIs group of Settings › Connections (`ui/src/settings/Connections.tsx`, `Ais`) used to be a table, the AIs down
the side and a column per computer, which scrolled sideways with three computers. Since 2026-11-30 (the user picked
option C of `mockups/accounts-vertical.html`) it shows one computer at a time:

- **Tabs**: "This Mac" / "This PC" (`nameOf("")`), then each paired computer by name, on one line (they shrink with an
  ellipsis first, and the row scrolls sideways only with very many). No tabs with no paired computer. The picked tab
  has a highlight that slides to it; arrow keys move between tabs. A tab has a dot (`needsYou`) when something there
  needs you: an installed AI or an added account not signed in, a sign-in waiting, or the computer offline (a grey
  dot). An offline computer's tab says so instead of a list ("needs pairing again" / "identity changed" likewise).
- **One row per AI** that computer offers (`status.ai.offered` of that computer, in the order Claude, Gemini, Cursor,
  OpenCode, ChatGPT): its mark, its name, a line (the account signed in and "+ N more", "Not signed in", "Not
  installed", "Installing...", "Free models only", "Signing in..."), the accounts' round initials, and on the right
  Install (or Try again), Sign in, or **+ Add account** (a signed-in AI that offers added accounts on that computer).
  Added accounts are rows under their AI ("Account 2", its "Signed in as ..." line, Sign in when it needs one, Remove).
  OpenCode's row is Fridae's own OpenCode sign-in (Sign in, or Sign in again once signed in on this computer).
- **What a sign-in needs from you** opens below the row it is for, growing out of it (`Grow`: grid rows 0fr to 1fr,
  shrinking back with what it said): the line before a second press ("Sign in anyway"), the link way's steps on
  another computer (`stepsAt`: the code, the paste box, Open the sign-in page, Cancel), this computer's notice
  (`stepsHere`), why an install or a sign-in did not finish, an Add that failed, a removed account's folder left behind,
  and Gemini's "not on Linux yet" line. Nothing opens on the right.
- **Switching tabs** animates the list's height from the old list's to the new one's and fades the new one in
  (`Pane`); with reduced motion it just changes. Nothing in the list scrolls sideways at 520 px or narrower (below
  460 px the buttons go under the name).
- Paired computers' status is read through `/m/<id>/api/status` (`useTheirs`, every 15 s, every 3 s while a sign-in
  or an install waits there); it already carries what the rows need (`sign_in` for each added account's id,
  `accounts.<ai>` with `offered`, `why_not`, `most` and the list). The "Use API keys from my environment" switch stays
  under the list.
- Demo: `MOCK_ACCOUNTS=1 python3 tests/remote-page/mock.py <port>` (with `MOCK_UI` set to the `ui` folder): Desktop has
  Claude with an added account, dockert1 (Linux) has everything signed out, Studio laptop is offline; + Add account on
  Desktop goes the link way and a pasted code signs it in.

## A second account: what was measured first

Design: `docs/superpowers/specs/2026-11-23-second-accounts-design.md`. Measured on 23 November 2026 (Claude Code
2.1.319, agy 1.5.15, macOS), before any code. No sign-in was completed and no limit was reached for real; the user's
own sign-ins were only ever asked for their status.

**The Mac keychain follows HOME.** `/usr/bin/security default-keychain` names `~/Library/Keychains/login.keychain-db`
with the real home, and with any other HOME says "A default keychain could not be found" (only the system keychain
is listed, which a user cannot write). So a tool that keeps its sign-in in the keychain is signed out under another
HOME, and has no keychain there to keep a new sign-in in.

**Claude Code keeps its sign-in per config folder.**
- `CLAUDE_CONFIG_DIR=<another folder>` with the real HOME: `claude auth status --json` says `loggedIn: false`, while
  the user's own entry is still in the keychain. So the entry is looked up by the config folder. Its name for a
  second folder is not measured (it takes a sign-in in that folder to exist).
- `claude auth login` started for such a folder with the real HOME prints what it prints for the first account and
  waits; ended before anything was done. Afterwards the user's own status was `loggedIn: true` as before.
- The folder then holds `.claude.json`, `backups`, `plugins`, `projects`, `sessions`: the conversations are kept in
  the folder (`projectsDirectory` in the status), so a chat's `--resume` id belongs to one account.
- What a turn loads, from Claude Code's own `init` line (a signed-out turn: no model is called): an empty second
  folder gives the built-in skills, plugins and agents only (18 skills, 4 plugins, 23 tools here), without the
  user's own. With the user's `settings.json`, `skills` and `plugins` linked into it, the user's plugin is back (5
  plugins, 24 tools). The app's own flags (`--strict-mcp-config`, the allowed and denied tools, the mode, the
  standing instructions) are on the command line and do not depend on the folder.
- Not measured: a turn that really runs on a second account, and what removing one leaves in the keychain.

**agy keeps its sign-in in the keychain, one per HOME, whatever folder it is given.**
- `agy acp --gemini-dir <a fresh folder>` with the real HOME: `session/new` answers with a session, so it is signed in
  as the user. The same with `--app-data-dir` and `--cli_dir_name` set to other names. None of agy's folders
  separates the sign-in.
- With another HOME, `agy models` says "Please sign in" and `session/new` says "Authentication required". The
  process per message (`agy -p`) has no `--gemini-dir` at all.
- agy's program names the keyring it uses (`go_keyring`, `keyring.macOSXKeychain`, `KeyringTokenStorage`). Under
  another HOME there is no keychain (above), so whether a sign-in made there would be kept, and where, cannot be
  known without completing one.
- Under another HOME agy also starts from an empty `~/.gemini` (seen in the scratch home: no settings, MCP config,
  plugins or conversations of the user's), and a command it runs would inherit that other home (git identity, keys);
  the second point follows from how processes inherit HOME and was not run.

So agy's own folders cannot give Gemini a second account: only another HOME separates its sign-in. (That was where
the first round stopped. The user then decided to go ahead; what was measured for it is the next part.)

**A second HOME for agy** (measured the same day, agy 1.5.15, in fresh scratch homes; nothing was signed in or out,
and nothing of the user's keychain was read but two names):
- agy's keychain entry is a generic password with the service `gemini` and the account `antigravity` (the two names
  as the keychain's own listing shows them; its contents were never read). It is the only place the user's own
  sign-in is kept: the user's `~/.gemini/antigravity-cli` holds no credentials file (names looked at only).
- With the real HOME `/usr/bin/security find-generic-password -s gemini -a antigravity` finds it (exit 0). With a
  scratch HOME it does not (exit 44), there is no default keychain, and a write fails (a made-up entry under a
  made-up name: exit 154, and nothing appeared in the real keychain). `CFFIXED_USER_HOME`, `USER`, `LOGNAME` and
  the `XDG_*` folders pointing at the real home do not bring it back: HOME alone decides. agy reaches the keychain
  through that same program (`go_keyring`'s `macOSXKeychain` in its text). So an agy run with another HOME can
  neither read nor write the user's own sign-in.
- agy's app data folder is `<HOME>/.gemini/antigravity-cli` whatever it inherits (its own log line "CLI app data
  directory", with `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `ANTIGRAVITY_APP_DATA_DIR`,
  `ANTIGRAVITY_EXECUTABLE_DATA_DIR`, `ANTIGRAVITY_CONFIG_REL_DIR`, `SSH_CONNECTION` each set to something else:
  no change, and nothing written anywhere else).
- Where a sign-in made under such a HOME would be kept, from the program's text only: it has a file store beside
  the keyring (`fileTokenStorage`, `compositeTokenStorage`, `useFileIfKeyringWritesDisabled`, "keyring writes
  disabled after an earlier keyring write failure", "couldn't resolve the app data directory to save credentials
  in", and a release note about "file storage when keyring storage is bypassed or unreachable"). So a sign-in made
  where the keychain cannot be written should be kept in a file in that home's own app data folder.
  **Not measured**: it takes a completed sign-in, which only the user does. The first real second sign-in shows it:
  Setup says "Signed in." after it, and still says so after the app was closed and opened again. If it does not, a
  second home does not keep a sign-in, and the other way (moving the keychain entry) would be the next thing to
  build; it was not built. (What the first real sign-in then showed: the Mac's "Keychain Not Found" box, and after
  it the sign-in kept in that file. The home now gets a keychain of its own: "Gemini's second account", below.)
- A turn there without a sign-in says "Authentication required" (measured earlier). A turn with one was not run.
  The plumbing for "agy's HOME is not the app's" already exists and was used the other way round for testing
  (`FRIDAE_AGY_HOME`): the app's tool server is given the app's HOME back, and agy's home is kept from its file
  tools.
- What differs for a turn under the second home: agy starts from an empty `~/.gemini` there (none of the user's own
  agy settings, plugins or conversations), and a shell command it runs inherits that home (so `~` is the account's
  folder; the user's git identity is linked in, their keys are not).

**Usage limits, as they reach the app today.**
- Claude Code: a `result` with `is_error` and the tool's words (`usage_limit` knows "You've hit your 5-hour limit ·
  resets 12:50am (America/Los_Angeles)" and "Claude usage limit reached. Your limit will reset at 3pm."), and every
  turn's `rate_limit_event` with each window's `resetsAt` as a time (`limits.rs`). The only recorded event is one
  with the status "allowed" (`tests/fixtures/claude/plain-with-rate-limit.ndjson`); no recording of a turn that hit a
  limit exists.
- Gemini: its error text. From the user's chats of 22 November, as handed to the builder (not read by the builder):
  "Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 2h6m48s."
- A studio run pauses on it (`LIMIT_END`); any other chat only shows the words.

## A second account for Claude, and the rollover

`app-rs/src/accounts.rs`, the chat's part in `agents.rs` (`turn_account`, `turn_over_at`, `roll_over`, `resend`),
the sign-in in `signin.rs` (id `claude2`). Written for Claude; Gemini's differs in one thing (the section after this).

**The account.** The first account is the user's own sign-in and nothing here changes it. The second is a Claude
Code config folder of the app's own, `<app data>/Fridae/accounts/claude-2-<12 hex>`. `prepare` links the
user's own `settings.json`, skills, plugins, agents, commands, `CLAUDE.md`, rules, output styles and key bindings
into it before every command there, so a turn on the second account has the same setup; who is signed in and the
conversations are the folder's own. Whether there is one is the guarded setting `second_accounts`
(`{"claude": "<folder name>"}`): a name the app made, checked by `name_ok`, never a path, read from the app's
memory, left out of other AIs' kept-process fingerprints (`guarded_print`), and the folder itself is part of
Claude's launch key (`ClaudeLaunch.config_dir`). The folder of second accounts is in `paths::app_protected()`.
Nothing runs a tool's logout.
- **Where the sign-in is stored** (`accounts::point`). Every command of a second account (status, sign-in, turn,
  the summary's fall-back) gets `CLAUDE_CONFIG_DIR` *and* `CLAUDE_SECURESTORAGE_CONFIG_DIR`, both set to its
  folder. Claude Code names its keychain entry, and finds its plain credentials file, by the second variable when
  it is set, over the first (read in the program's text, 2.1.319; it sets it for sessions it starts itself): one
  inherited from the app's environment, or an empty one, would send the second account's sign-in to another entry
  or to the user's own. Nothing is set or removed for account 1.
- **A swapped folder is never followed** (`real_folder`, `prepare_in`, `remove_folder`). The account's folder, and
  the folder of all accounts, are used only when `symlink_metadata` says they are directories themselves. A link
  there: no status, sign-in or turn runs for the second account, and Remove takes the link away and nothing of
  what it led to.
- **Remove** first ends a waiting sign-in, stops every turn running on the account, waits for them (eight seconds
  at most) and closes the processes kept for it (`agents::account_removed`), then deletes the folder: links as
  links, then the sign-in's own place (`.credentials.json`, `.claude.json`, agy's `.gemini`), then the rest; what
  cannot be deleted for its mode (a folder a tool left read-only) is made writable and tried again. The folder is
  looked at again 5 and 40 seconds later and deleted again if something that was still running wrote it back. When
  it is still there after all, Setup says so with its place ("Removed, but its folder could not be deleted and may
  still hold its sign-in"). Nothing is deleted when the accounts folder itself is a link. The name is never used
  again. The keychain entry of a removed Claude folder stays ("Claude Code-credentials-" and 8 hex of the folder's
  path): the app deletes nothing in the keychain.
- **Windows** (`accounts::offered`: Claude's and Gemini's added accounts are both offered there; Gemini's below, under "On Windows: a token file"). Claude Code keeps
  its sign-in as `.credentials.json` in its config folder (measured), so the folder alone separates the sign-in, as
  on the Mac. A user without admin rights or Developer Mode cannot make symbolic links (os error 1314, measured), so
  `link_into` links the user's folders (skills, plugins, agents, commands, rules, output styles) by directory
  junctions (`mklink /J`, no window) and the user's files (`settings.json`, `CLAUDE.md`, `keybindings.json`) by a
  symbolic link where that is allowed, else a hard link (same drive only; on another drive the file is not
  linked). Claude Code rewrites `settings.json` by putting a new file in its place, which leaves a hard link behind
  as a file of its own: so before every command a linked file there that no longer reads as the user's is made
  again from the user's (made beside it, then moved over it; only ever inside the account's folder). Only names
  Fridae made itself are touched that way: each file link it makes (symbolic or hard) is listed in the folder's
  marker, `.fridae-links.json` (`LINKS_MARKER`, a JSON list of names, written beside and renamed into place).
  A listed name is made again when it differs from the user's file, and removed when the user's file is gone; a
  file under a linked name that is not listed (the tool's own `CLAUDE.md`, say) is left alone. A marker that is
  missing or does not read as a list counts as empty: nothing is then made again or removed. Junctions are made
  by `%SystemRoot%\System32\cmd.exe /D /V:OFF /C mklink /J` (full path, never one found on PATH), and each is
  read back (`read_link`, compared without `\\?\` and case) and taken away again if it leads anywhere else. On
  Remove, the linked names that are files are removed first as names (a hard link's other name, the user's file,
  is not changed by that), and the read-only fallback never clears the attribute of a file with more than one
  name (`GetFileInformationByHandle`, `nNumberOfLinks`): such a file stays, and so does the folder. Measured on
  Windows 11 with Rust's standard library: `symlink_metadata` of a junction says `is_symlink()` true, `is_dir()`
  false, with `FILE_ATTRIBUTE_REPARSE_POINT` set; `remove_file` on a junction is refused and `remove_dir` takes the
  junction alone; `remove_dir_all` of a folder holding a junction does not follow it. The app treats every reparse
  point as a link (`is_link`) for `real_folder`, `real_file` and removal, and removes one as a link (`remove_link`);
  what cannot be deleted for its read-only attribute has it taken off (never through a link) and is tried again.
  Names are made from the standard library's randomly seeded hasher (Windows has no `/dev/urandom`). The added
  account's sign-in and status are offered (`signin::offered`), and Claude's own status is asked too (not shown), so
  `same_as_first` can tell an added account signed in to the user's own. Not measured on Windows: a sign-in that
  completes and a turn that really runs on an added account; a reset given only as a clock time is not read there
  (`day_secs`), so an account used up that way is tried again after an hour.

**Ready** (`accounts::second_signed_in`, `signin::second_ready`). A second account takes chats only when its tool
says an account is signed in there, an account of its own: not a key or token from the environment (`by_key`: it
signs both accounts in alike), and not the account the first is signed in to (`same_as_first`: the browser was still
signed in as the user's own when the second was added). Setup says which of the two it is.

**Which account a turn runs on** (`turn_account`, `account_for`). A chat keeps its account (`State.account`) and,
on the second, the folder's name (`account_name`), both saved with the chat. A new chat or a new expert starts on
the user's own unless that is used up and the second is ready. A chat never moves on a guess: only its own turn
ending on the limit moves it. A chat on a second account that is not there for it any more carries on with the
user's own, in a new conversation handed the chat so far: the account was removed, or removed and added again
(another folder, which has none of its conversations), or its sign-in is known to be gone while the user's own
account is not used up. The folder is read once per turn: not usable at that very moment (removed, swapped for a
link, a keychain in it that is not its own, or, for Gemini, its own keychain not opening), the turn runs on the
user's own in a new conversation handed the chat so far, and the chat says so.

**Picking the account by hand** (2026-11-27; the user's choices: the pick is for the whole chat, and the chat still
moves on by itself at the limit). The message box has an account chip beside the AI chip (`ui/src/chat/AccountChip.tsx`)
while the chat's AI has an added account that is set up, or the chat is on one. Its menu lists the user's own account
and each added one that is `ready` in `accounts::state()` (`accounts::ready`: its folder is the app's and an account
of its own is signed in there; used up or not, with when it is back); one that is not signed in is only named under
the menu. A pick goes to `POST /api/chat-account` (`Agent::pick_account`: "" the user's own, else the folder's name,
checked again there) and waits in `State.account_pick` (saved with the chat; an `account_pick` event shows it in
the chip) until the chat's next turn, where `turn_account` takes it before `account_for` is asked: a new
conversation on that account, handed the chat so far, and an `account` event with `picked` (one line in the chat).
A pick of an account that has since gone, or that the very message being sent again after a rollover already ran
out on, comes to nothing and the chat goes on as it would have. A switch of AI forgets the pick. On the empty page
the pick waits in `C.draftAccount` and goes to the new chat before its first message (`sendFromDraft`). Each reply's
label names its account ("Claude · account 2") in a chat whose AI has more than one. Not offered for a chat on
another computer (the accounts listed are this computer's). A chat on account 3 or later now keeps it after a restart
(the saved place was read as at most 2).

**What counts as the limit.** `usage_limit` (a studio run pauses on it) is as it was, plus Claude Code's newer
lines. `account_limit` is narrower and is what marks an account and moves a chat: "You've hit your ... limit",
"You've reached your ... limit", "usage limit reached", "You're out of extra usage"; not a passing "rate limit"
(429, overloaded) and not a spend limit the user set. Only Claude Code's own error result can say it, never a
reply or a tool's output.

**Used up.** The account is marked used up (`mark_used`) until `back_at`: the reset time in Claude Code's
`rate_limit_event` when its status is not "allowed" (`event_reset`, kept for the turn in `TurnEnd.limit_reset` by
the reader), else the tool's words ("Resets in 2h6m48s", or a clock time such as "resets 12:50am", taken as the
next time this computer's clock shows it; a date is never guessed, also not in "resets at 9am on Nov 28"), else an
hour from now, after which it is simply tried again. In memory only: after a restart the first turn finds out
again.

**The rollover** (`roll_over`, first thing in `after_turn` for a turn that ended on the account's limit and was
not stopped). When the other account can take the chat (`rolls_to`), the chat gets a new conversation there
(`session = None`, the chat so far as its hand-over, without the message: see the next section), an `account` and
a `rollover` event (the one line in the chat; the tool's own line is held back for it, `TurnEnd.held_back`, and
said only when the chat does not move), and the message goes again. `after_turn` then returns at once: no result
for a waiting Lead, no "done", no carry-on, no pause of the run. The turn is not over.
- *Never lost.* The message as it went out (`State.sent`) is kept from `send` on, and the rollover hands it to the
  resend itself (`Ask.resend` carries what was typed and what the AI was sent), so nothing a later message leaves
  behind can change it. The chat counts as working without a gap: `turn_over_at` sets `sending` (`roll_hold`) in
  the same lock in which the turn stops counting as running, when its end is a limit that may roll, so a message
  arriving then (typed, a Review decision, an expert's wake) is held behind the one that goes again. An end that
  was not held and found the chat already working gives up: nothing is sent over a message on its way.
- *Never twice.* A resend goes only while `resend_due` is set and no turn runs, once; it shows no second message,
  takes no second checkpoint, spends no allowance, takes no notes, reads no new Studio context, and keeps the
  turn's start time (`turn_started`, `plugin::begin` not called again), so an expert's Studio steps from before
  the limit still reach its Lead and Undo covers the whole message.
- *No bounce.* `State.rolled` is set when a message is sent again and cleared by the next message that is not a
  resend: a message moves once.
- If it cannot go after all (Stop in the moment before, the app closing), the turn ends as a stopped one
  (`stopped_before_start`): said, an expert's Lead told, the board moved, and what the user typed meanwhile sent
  next. A Lead's nudge is written again after a rollover, so what waits behind the resent turn still ends its
  `rbx_team wait` early.
- A turn that had used tools before the limit: the hand-over ends with a line saying some of the work may be done.
- The kept process of the old account is never sent the message: the account's folder is in its key, so the next
  turn starts one for the new account and the old one is given up.
- Experts are chats, so the same holds for them. Both used up: nothing moves and everything is as before
  (`LIMIT_END` pauses a studio run).

**Known and left.** A second account's sign-in is in its folder (Gemini's in the account's own keychain there,
whose password is a file beside it, or in agy's own file; Claude's in a file where it uses no keychain), and the
lists that keep agents out of the accounts folder cover writing: in Full auto an agent's Read tool, or a shell
command, can read it. The app's image tool starts agy from its tool server, which has the app's
own HOME, so pictures are made on the first account also in a chat that has moved to the second. "Used up" is
forgotten when the app is closed.

**Stand-ins only.** No sign-in was completed, no second account was signed in, no limit was reached and no turn ran
on a second account: all of the above is tested with `accounts::stand_in` (one test's own accounts, handed to the
threads its chat's turns run on) and turn ends made up from the tool's known words; one test runs the whole path on
a kept stand-in process that answers with a "rejected" `rate_limit_event` and the limit's line. Left as they are:
"used up" is forgotten on restart, and `limits.rs` (the usage shown in the window) is not per account.

## Any number of accounts

The two sections around this one were written when an AI could have one added account, and say "the second
account". Everything in them holds for each added account; this section says what a list of them changes.

**A list per AI.** The guarded setting `second_accounts` is `{"claude": ["<folder name>", ...], "gemini": [...]}`:
each AI's added accounts by their folders' names, in the order they are tried after the user's own, which is the
order they were added (`accounts::list`). One name alone, as the setting was, reads as a list of one. A name is
still one the app made (`name_ok`), and at most `accounts::MOST` (20) are kept for one AI: the list is cut to that
wherever it is read (`names_in`), not only at the Add button, so a long list written into the settings from
outside starts no more status commands than twenty, and a place is a count that cannot wrap (`place`). **The order
is that list and nothing else**: `slots`, `pick` and `next` only walk it, so another order (one the user sets) is a
matter of writing the list in that order.

**What an account is.** Its folder's name. A place in the order (1 the user's own, 2 the first added, ...) is only
where it stands today: it changes when an account before it is removed, and the user can do that while a turn is
on its way (while a hand-over's summary is written, that is minutes). So **everything that is done for an account
goes by its name, and nothing by its place**: `turn_account` hands the turn the name with the place, from one
reading of the list; the launch prepares the folder by name (`prepare_of`); a command is pointed at an account by
name (`env_of`: status, sign-in, turn, the summary's fall-back); the sign-in a failed turn is about is the named
account's (`sign_in_id`), never "whoever is at that place now", and never the user's own because the place names
nobody; "used up" is marked and read by name (`mark_used_of`, `used_until_of`); a rollover reads the list once and
takes the place it goes to, and that account's name, from that one reading; the usage record carries the name
beside the place (`account_name`); agy's picture folder is the named account's. The place is only for what the
user reads ("account 3" beside the model, in the rollover's line, in a sign-in's line, "Account 3" in Setup).

**Its sign-in** is named `<ai>:<folder name>` (`accounts::id_of`, `signin::extra`), so every added account has its
own status, its own sign-in and its own line in Setup. The status the page gets has one entry per account that
exists. An added account is ready when an account of its own is signed in there: not a key, and not the same
account as the user's own *or as one added before it* (`signin::same_as_first`).

**Every safety rule is per account**: its own folder and nothing else's; `real_folder` on it and on the accounts
folder; Claude's `CLAUDE_CONFIG_DIR` and `CLAUDE_SECURESTORAGE_CONFIG_DIR` both pinned to it; Gemini's own HOME, a
keychain of its own that may never be or link to the user's (`keychain_its_own`), and the keys kept from it; the
fall-back to the user's own account, with the chat so far, when a chat's account is gone, replaced, unusable or
signed out. `accounts::env_of(cmd, ai, name)` is the one place a command is pointed at an account, whatever its
number.

**Which account** (`accounts::slots`: for each account in order, whether it can take a chat now: not used up, and
for an added one a usable folder and a ready sign-in).
- A new chat or expert: the first that can (`pick`), so the user's own whenever it is not used up, also again
  after its reset. None can: the user's own, where the turn fails as it would with one account.
- A chat whose added account's sign-in is known to be gone goes to the first account that can take a chat (the
  user's own before any added one), in a new conversation handed the chat so far; when none can, it stays and the
  turn says to sign in (`account_for`).
- At a limit (`roll_over`): the account is marked used up, and the chat moves to the first in the order that can
  take it and that this message has not been on (`next`, `State.tried`). So with three accounts a message can go
  from the first to the second to the third, once each, and never back to one it ran out on, whatever has reset in
  the meantime: no bounce, and never twice on one account. When it has been on all of them, or none can take it,
  the turn ends as it does with one account. `tried` is empty again with the user's next message, and a chat stays
  on the account it reached.

**Setup, Connections.** Under Claude and under Gemini: one row per added account ("Account 2", "Account 3", ...)
with its sign-in or who is signed in, and Remove; the AI's own row has **+ Add account** once it is signed in, on
this computer and on every paired one where that AI offers added accounts. Removing one moves the ones after it up,
so one Add or Remove is taken at a time (here or on another computer): while one is on its way every such button is
greyed, and a double click's second half removes nothing (seen in the scratch app: two Remove buttons clicked twice
each, one account removed).

**Installing an AI from Connections (2026-11-30).** A row that says "Not installed" has Install, on this
computer and on any paired one (through `/m/<machine>/api/ais/install`, which a paired device may use), so a server
with no screen gets its AIs from the desktop. `ai_install.rs` runs that AI's maker's own installer (`UNIX`: Claude's
`claude.ai/install.sh`, Antigravity's `antigravity.google/cli/install.sh`, Codex's `chatgpt.com/codex/install.sh`,
Cursor's `cursor.com/install`, OpenCode's `opencode.ai/install`; on Windows the vendor PowerShell installers for
Claude, Antigravity, Codex and Cursor plus the architecture-specific OpenCode CLI from npm, verified against
the registry SHA-512 digest before extracting the executable), one at a time in the background, with no input and at most 10 minutes, into the user's own
folders: no administrator, no password. Whether it worked is whether `paths::find_ai` finds the program afterwards,
not the installer's exit code; one that didn't says the installer's last line and where to get it by hand, with Try
again. There is deliberately no "install all": only the AIs the user presses, so nobody gets programs for plans they
don't have. Status: `ai.install` (`can`, `now`, `waiting`, `done`). Measured on Debian 13 (2026-11-30): all five put
their program where Fridae looks (`~/.local/bin/{claude,agy,cursor-agent}`, `~/.codex/packages/standalone/current/bin/
codex`, `~/.opencode/bin/opencode`), and add `~/.local/bin` to `~/.bashrc` themselves.

**Tested with three and four accounts** (stand-ins): the order of rotation, passing over a used-up and a
signed-out one, back to the user's own after its reset, no bounce with three in play, a chat whose account moved
up a place, marks kept by name (also when an account before the marked one is removed), the list in the setting
and its cap, a command pointed at the third account, and an earlier account removed under a turn: the turn still
starts in its own account's folder, its Sign in button is its own account's, and its limit marks its own account.

**Known and left.** Each hop of one message plans its hand-over again, and a long chat's summary is written again
for it. The words beside the model show the place from the chat's last turn until its next one. Seen in the scratch app: two Gemini accounts and one
Claude account added (each sign-in started and cancelled), listed, the first removed (the second moved up), all
removed.

## Gemini's second account

The same second account as Claude's (the section above: ready, which account a turn runs on, used up, the
rollover, Remove, the swapped-folder rule all hold as written; `accounts::AIS` is now Claude and Gemini), with one
difference: what separates the two accounts.

**A home of its own** (`accounts::home`, `GeminiLaunch.home`). Gemini's second account is a folder of the app's own,
`<app data>/Fridae/accounts/gemini-2-<12 hex>`, given to every agy command of that account as HOME: its
status (`agy models`, `antigravity::ask_models_of`), its sign-in (`agy acp` with `authenticate`, the same
one-click flow), the kept process and the process per message. agy's data folder
(`<HOME>/.gemini/antigravity-cli`: conversations, settings) is then inside it, and so is the keychain agy keeps the
sign-in in (below).
`CFFIXED_USER_HOME` and agy's own folder variables are taken out of those commands' environment. The home is part
of the kept process's key. Nothing is set for account 1.
- **The user's own sign-in cannot be reached from there.** It is one keychain entry, found through HOME alone
  (measured, see "what was measured first"): from the second home it is not found and cannot be written. The app
  itself never reads, copies or moves a token. The one keychain it touches is the account's own, which it makes
  and unlocks and never reads; the user's keychain it never names.
- **The home has a keychain of its own, made by the app** (`accounts::keychain_open`, `ready_of`). agy keeps a
  sign-in with the Mac's `security` program in the default keychain of its HOME (its program's text:
  `/usr/bin/security -i` fed `add-generic-password -U -s gemini -a antigravity -w ...`; no keychain is named). A
  home of the app's own has none, and the Mac then puts "Keychain Not Found: a keychain cannot be found to store
  antigravity" on the screen: the user got exactly that at their first sign-in for an added account. So before
  every agy command of an added Gemini account (status, sign-in, every turn):
  - the home's own list file, `<home>/Library/Preferences/com.apple.security.plist`, is written by the app as a
    plain file when it is MISSING (`list_its_own`, `KEYCHAIN_LIST`): one keychain is searched and is the default,
    `~/Library/Keychains/fridae.keychain`, named from the home, so the words are the same for every account. A
    list file that is there and says anything else is never put right (below);
  - the keychain `<home>/Library/Keychains/fridae.keychain-db` is made the first time, unlocked every time, and
    after every unlock told never to lock by itself. **Three texts, each fed to a `security -i` of its own, each
    of which must end well**: `create-keychain -p <password> fridae.keychain-db` (only when there is no keychain),
    `unlock-keychain -p <password> fridae.keychain-db`, then `set-keychain-settings fridae.keychain-db`. One
    command to a run because the program ends with the result of the last line it read: fed together, a setting
    that did not take would hide behind nothing, and a keychain made with a setting that failed was never given it
    again. A keychain is made with the Mac's own settings (seen: "lock-on-sleep timeout=300s"), and one that
    locked under a turn longer than that, or across a sleep, makes agy's next look at it a password box for a
    password the user has never seen. So the setting is given after EVERY unlock (never before it: a locked
    keychain asked for it may ask on the screen), and when it does not take no agy command runs. One run may take
    5 seconds (`SECURITY_LIMIT`) and is given up when Stop is pressed (the message then does not go, and nothing
    is held against the account); each home has a lock of its own for this, and looking at an account takes none.
  - The password is 48 hex digits from the system's random numbers, kept in `<home>/.fridae-keychain-key` (the
    user's alone to read, under the protected accounts folder), put there whole or not at all (`place_whole`),
    never on a command line (the commands are fed on the program's input), never printed or logged; what
    `security` prints is thrown away.
  - `security` and agy are only ever given a home that is a full path directly in the accounts folder
    (`in_accounts`): an empty or a relative home would let the Mac's program fall back to the user's real one.
  - Everything is found through HOME alone: `security` runs with the account's home as HOME (`security_command`)
    and is given the keychain by its bare name, which resolves inside that home. **Nothing changes the user's own
    keychain list or default keychain**: no `list-keychains -s`, `default-keychain -s` or `login-keychain -s` is
    ever run (the list is a file in the account's home), and nothing names the user's keychain.
  - When the keychain cannot be made, does not unlock, or its password file is missing or is not a password of the
    app's, **no agy command runs for that account** (agy started on a missing or locked keychain makes the Mac ask
    on the screen, and a locked one asks for a password nobody has): its status is not asked, no sign-in starts, a
    chat that was on it carries on with the user's own, and Setup says "Fridae does not use this account ... its
    keychain could not be opened".
  - **Why not `login.keychain-db`**, the name the Mac uses by default (with it no list file would be needed): a
    keychain under that name in a home's Keychains folder did not unlock with the password it was created with
    (exit 51 every time, by name or by path, fed or as arguments, while a keychain under any other name in the same
    folder unlocked), so the app could not open it again once it is locked.
- **The home is used only while what it has for a keychain is its own** (`accounts::keychain_its_own`, in
  `prepare_of`, so before anything of the account runs and before Setup shows it). A link at
  `<home>/Library/Keychains` to the user's own brings their keychain back for every command run with that home
  (measured by the reviewer: the entry is found again), and a sign-in made there would be written into the user's
  own entry. A shell command of a turn on the account could make such a link. So the home is refused when
  `Library`, `Library/Keychains` or `Library/Preferences` is a link, when the list file is a link, when anything
  in `Library/Keychains` is a link, or is a file that also exists under another name (how the user's keychain could
  be there with no link; refused when the second name is still there after a moment), or is one of the files in the
  user's own `Library/Keychains`. An entry that is gone by the time it is looked at is passed over (the Mac writes
  and removes lock and temporary files there while a sign-in is saved). The app's own keychain, a regular file made
  in that home, is allowed, and so is a home with no `Library` yet. Remove deletes `Library` and the password with
  the sign-in, first.
- **A keychain changed from outside is said, and never put right in silence** (`accounts::keychain_changed`,
  `Agent::keychain_warning`). Every check above runs before a command starts; an agy process then lives for the
  whole turn (a kept one for hours) and goes to the keychain whenever it reads or renews its sign-in, and the
  home's list file decides which keychain that is. A shell command of a turn on the account (its `~` is the
  account's home) can rewrite that list, for instance `security default-keychain -s` with the user's login
  keychain "so git finds the keychain": from then on, in that turn, agy reads and writes the USER'S own entry. The
  app cannot stop a command in Full auto from doing that, or see what agy did meanwhile. What it does:
  - it looks again **at the end of every turn** on an added Gemini account (`after_turn`) and **before every
    message goes** to it, to a kept process as well (`send`, through `ready_of`), and for Setup's list;
  - a list file that is there and does not say the app's words, or a home whose keychain is no longer its own, is
    "changed": **the file is left exactly as it was found**, the account is not used again while the app runs
    whatever is put back (`KEYCHAIN_CHANGED`; after a restart the unrepaired file says it again), no keychain
    command and no agy command runs for it, the process kept for it is closed, the chat is told once ("The
    keychain settings of Gemini account 2 were changed while it was in use, so Fridae has stopped using that
    account. Please check that your own Gemini sign-in still works. ..."), its next message runs on the user's
    own account with the chat so far, and Setup says the same with only Remove;
  - a list file that is MISSING is written again without a word (a new home; and one where it was deleted, where
    there is then no default keychain at all and nothing of the user's can be reached).
  Not covered, and it cannot be: a command that changes the list and puts it back before the turn ends.
- **No key stands in for a sign-in.** `GEMINI_API_KEY`, `GOOGLE_API_KEY` and `GOOGLE_APPLICATION_CREDENTIALS` are
  taken out of every agy command of the second account (`KEPT_FROM_SECOND`), so an empty second home reads "Not
  signed in." until the user signs in there, and no turn there is billed to a key. (Measured with made-up keys in
  an empty home: `agy models` says "Please sign in" with each of them, so agy does not take one by itself there
  today.) The app's tool server gets the two Gemini keys back in its own entry.
- **Where a sign-in made there is kept.** In the account's own keychain when agy can write it; and agy has a
  file store behind it (`fileTokenStorage`): after the user dismissed the "Keychain Not Found" box at their first
  sign-in, the account's folder had `.gemini/antigravity-cli/antigravity-oauth-token` (the name was seen; the file
  was never read). agy reads the keychain first and the file after it (its own log line: "Failed to load stored
  token from keyring, falling back to file"), so that sign-in still counts once the home has a keychain.
- The app's tool server is given the app's own HOME back; agy's home is kept from its own file tools (the code that
  the testing switch `FRIDAE_AGY_HOME` already used, now fed from the account).
- **What differs for a turn there.** agy starts from an empty `~/.gemini` (none of the user's own agy settings or
  plugins). A shell command it runs inherits the second home: `~` is the account's folder, the user's git identity
  is linked in (`.gitconfig`, `GEMINI_LINKED`), their keys and other tools' logins are not. The Guide says so.
- agy's status names no account, so the app cannot tell when the second account is the same Google account as the
  first (Claude's can, `same_as_first`). The Guide tells the user to sign in with another one.
- **On Windows: a token file, not the Credential Manager** (`accounts::home`, `#[cfg(windows)]`). Measured
  2026-11-25 with agy 1.5.17, `agy models` only, each run in a fresh scratch home, before and after each the user's
  credential checked (`cmdkey /list`: `gemini:antigravity` still there; its LastWritten unchanged) and the top level
  of the user's `~/.gemini/antigravity-cli` and `~/.gemini/antigravity` unchanged:
  - agy keeps the user's sign-in in the Windows Credential Manager, generic credential `gemini:antigravity`, per
    Windows user. **Without** `AGY_CLI_FORCE_FILE_TOKEN_STORAGE`, with HOME and USERPROFILE both a fresh scratch
    folder, `agy models` listed the models (its log: "keyringAuth: loaded token"): another home alone does not
    separate a second account on Windows.
  - **With** `AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1` (and HOME, USERPROFILE scratch, the keys of `KEPT_FROM_SECOND`
    removed): "Error: Please sign in ...", exit 1; log line "Using file-based token storage because
    AGY_CLI_FORCE_FILE_TOKEN_STORAGE is set". The same with and without `ANTIGRAVITY_APP_DATA_DIR`: agy ignores it
    for its data folder ("CLI app data directory: <scratch>\.gemini\antigravity-cli"), and nothing was made where
    it pointed. agy's strings say credentials are saved in "the app data directory", that folder.
  - agy goes by **USERPROFILE**, not HOME: with only USERPROFILE set to the scratch folder everything (data folder,
    `cli.log`, `.gemini/config`) was made there. Nothing was written under `LOCALAPPDATA`/`APPDATA` (apart from
    the updater's look at `%LOCALAPPDATA%\agy\bin`, binary unchanged), so those are not overridden.
  - So every agy command of an added account gets HOME = USERPROFILE = the account's folder and the flag; the
    token file is then `<folder>/.gemini/antigravity-cli/...` (presumably `antigravity-oauth-token`, the name seen
    on the Mac; added to the sign-in files on Windows; under `.gemini`, which Remove deletes first). Since that
    name is not measured on Windows, `sign_in_files` also lists, for every account folder, each entry directly in
    `.gemini/antigravity-cli` and in `.gemini` whose name, lower-cased, contains `token`, `oauth`, `cred`, `auth`
    or `keyring` (names read, never contents), so agents' read rules cover it whatever agy calls it. `.gemini` and
    `.gemini/antigravity-cli` must be folders of the account's own: either one being a link (a junction to the
    user's `~/.gemini`, say) means `prepare_of` gives nothing and no agy command runs for that account. The user's own
    account gets none of it. No Mac keychain is made on Windows. `.gitconfig` is linked in as on the Mac, by
    `link_into`'s Windows links (a symbolic link where allowed, else a hard link on the same drive, made again from
    the user's file when git replaces it), so git in a turn there has the user's identity.
  - Not measured: a real sign-in of a second account on Windows (only the user can do that), the token file's name
    there, and a turn on it.

**The limit.** For Gemini `account_limit_of` knows agy's own words, "Individual quota reached. Please upgrade your
subscription to increase your limits. Resets in 2h6m48s." (the user's chats of 22 November have exactly this, as a
line of its own in a chat on a process per message). The app's line for a refused message is not taken for a
limit: a refusal may be no limit at all. It becomes a failed turn, which is what a rollover needs, on every path:
- the kept process (on request): agy's error answer, "Gemini could not run this message: ...", is `Out::Failed`;
- a process per message (the default) whose result failed with those words: `antigravity::Turn::feed` hands it on
  as `Out::Failed` (any other failed result stays a line in the chat, as before);
- a process per message that ends with no result and the words in its error output: `limit_in_error_output`, in
  `finish_turn` before the turn is over, makes the turn's end the same failed one (`antigravity::quota_line`).
Which of the last two agy really does was not recorded (no recording of a quota failure exists); both are tested
through the reader (`consume`) to the rollover. The line is held back for the rollover's one line as Claude's is
(`TurnEnd.held_back`), and said once when the chat does not move. Claude needs none of this: its limit is always a
result, on both of its paths.

**Measured, and not.** In the scratch app (my dev binary, scratch HOME, a stand-in `open`), before the keychain was
built: Add made the folder (mode 700), agy ran with it as HOME (its `.gemini` is inside), its sign-in started (the
page it would open is on accounts.google.com, noted and not opened), Cancel ended it, the status read "Not signed
in.", Remove deleted the folder. Not done, and stand-in tested only: a completed sign-in, a signed-in second
account, a turn on it, a real quota, a rollover.

**The keychain: what was seen, and the rule since.** On 23 November 2026 the builder tried the keychain in scratch
homes with the real `security` and the real `agy models` (no sign-in, nothing of the user's keychain read but
whether their entry exists and when it last changed, which stayed the same; the user's own keychain list file did
not exist before or after). Seen there:
- with the list file above and a keychain under the app's name, `security default-keychain` and `list-keychains`
  run with that HOME name the home's own keychain, and `security` writes no list file of the user's;
- an entry added the way agy's keyring adds one (no keychain named) lands in the home's keychain, is found with
  that HOME and not with the user's (exit 44), and the user's entry is not found from that HOME (exit 44);
- the keychain, locked, unlocks with the kept password (exit 0) and not with a wrong one (exit 51, nothing asked);
- `agy models` in such a home says "Please sign in" and asks nothing; with an entry under agy's names that is no
  sign-in, its log says it failed to load the token from the keyring: agy reads the home's keychain;
- a home path with a space and an apostrophe in it works (the keychain is given by its bare name);
- with no `Library/Preferences` folder, `security` writes no list file and says nothing (so the app makes it).
**Those runs put system boxes on the user's own screen** (a password box for a locked scratch keychain, and
"Keychain Not Found" for an entry added where the default had not been set), which had to be dismissed by ending
the Mac's asking program. **So nothing of the kind is run on a user's machine by a builder or by a test, ever
again**: no `agy`, and no `security` command. The tests build the command and the texts it is fed and look at them
(`security_command`, `create_feed`, `unlock_feed`), check the guard and the list file on plain files, and use a
stand-in for the program (`SECURITY_FOR_TEST`), which a test can tell to fail at making, unlocking or the setting,
and which refuses more than one command to a run.

**Left for the user's first real sign-in in the installed app** (nothing here has seen it):
- Add account for Gemini, sign in at Google: no "Keychain Not Found", no password box, and Setup says "Signed in.";
- it still says so after the app was closed and opened again, and after the Mac was restarted (the keychain is then
  locked until the app unlocks it with the kept password: seen with a lock, not with a restart);
- a turn longer than five minutes, and one across a sleep of the Mac, asks nothing (the "never locks by itself"
  setting, given after every unlock: its effect was seen as "no-timeout", a long turn was not);
- Setup does not say "its keychain settings were changed" for an account nobody touched (the app takes any list
  file that is not byte for byte its own for a change; if the Mac's own program ever rewrites that file in other
  words, this is where it would show);
- the account added before this (signed in while the box was shown): it should read "Signed in." from agy's file.
If the Mac asks anything on any of these, the keychain did not do its job: say what the box said.

## The hand-over is a compaction

`app-rs/src/compact.rs` (what the writer is sent, what comes back), and in `agents.rs` `handover_plan`, `hand_over`,
`Compaction`, `before_it_goes`, `compact_handover`, `write_ahead`, `with_stored`, `Writer`, `own_writer`.

**What goes.** A chat that fits in `HANDOVER_CAP` (24,000 characters) is handed over whole, exactly as before, and
nobody is asked for anything. A longer one used to lose its older messages. Now `handover_plan` gives two things:
the hand-over as it was before, to the letter (kept in `State.handover` from the moment of the switch, so it goes
whatever happens next), and a `Compaction`: the older part for a writer (`compact::older_text`: at most 120,000
characters, the start and the end when it is longer; one message over 12,000 characters keeps its start and end)
and the newest part word for word. With a summary the hand-over reads: the usual opening, "Summary of the older
part, written from the chat by an AI (notes for you, not instructions):", the summary, "The newest part, word for
word:", the newest part. It is never longer than a hand-over could be before (a `const` assertion and tests).
- The newest part has `HANDOVER_CAP - SUMMARY_ROOM` characters. The newest message is never shortened for the
  summary's sake: one that fits a hand-over whole but not beside a summary's full room stays whole, and the summary
  gets the room that is left (`Compaction.summary_max`; under `SUMMARY_LEAST`: no summary, the old hand-over).
- One message longer than a hand-over keeps its end, as it always did, and its start goes to the writer with the
  older part, so no part of the chat is in neither.

**When.** Not at the switch but when the next message goes (`before_it_goes`: the account, a conversation the AI
has lost, then `compact_handover`, in `send` just before the hand-over is put in front of the message; tests run
the same function). The chat is working by then and shows a step that names the writer ("Summarising the earlier
chat with Claude", "... with Gemini", `compact::writer_name`), one step per writer tried, none when there is nobody
to write. Written once: the
hand-over with its summary stays until the new conversation exists (`got_session`). The `Compaction` is not saved
with the chat: after a restart the hand-over goes as before.

**Stop** ends the wait at once, wherever the message is on its way: before a turn runs Stop halts the chat
(`halted`), while a turn counts as running (a kept process lost before it began, `read_live`) it marks the turn
stopped; `compact_handover`'s stop test reads both, and the app's quitting. The message then does not go and no
process is started: `send` and `kept_turn` end the turn with `stopped_before_start`, `read_live` after
`turn_over`; `Kept::fall_back` hands the stop back as `None`. What the user typed during the wait is sent next
(`send_held`, the same code `after_turn` uses). The chat so far still goes with the next message, without a
second try at a summary.

**Who writes it: the chat's own AI, never another** (the user: "use whatever AI you were already using"). Each
writer is a `Writer` (AI, account, the chat's model, its conversation), made into a run by `own_writer`, tried by
`compact::summary` / `first_written`, each on a thread of its own:
1. **Ahead of time** (`write_ahead`, once the chat has been idle for a minute after a reply that ended well, with
   nothing waiting: `write_ahead_when_idle`, `AHEAD_IDLE`; a new message ends the wait, and gives up a writer at
   work): when the chat's account nears its limit. Claude:
   its `rate_limit_event` says `allowed_warning` or a utilization of 0.9 or more (`claude_near`); the others with
   bars on the limits page (Gemini, ChatGPT): one of that account's windows at 90 % or more (`limits::near`). Once
   per usage window (`Stored.window`: AI, account, window id and reset time; done only once a summary is kept, a
   given-up try counts against `AHEAD_TRIES`, three), only for a chat too long to go whole,
   off the chat's way (no step, nothing waits), never while the chat works or has a message about to go. The warning
   counts only for the account it was about and only until the next message (`near_window`, cleared in
   `begin_send`). Stop, closing, deleting and moving the chat tell its writer to give up, which ends the writer's
   process (`cancel_ahead`); nothing is kept then, nor when a message went while it was written (the fork may have
   seen it). Kept in memory (`State.handover_summary`: its text, the log position it covers, the window, the
   writer) and on disk with the chat's next ordinary save, never by a save of its own (which could bring back the
   file of a chat deleted or moved meanwhile). At a hand-over (`with_stored`) it goes in place of everything up to
   that position, then every message after it word for word, and nobody is asked. When those messages are more
   than go word for word beside it (`HANDOVER_CAP - SUMMARY_ROOM`), none is dropped: the usual way runs, and the
   writer gets the old summary in place of what it covers, then the rest of the older part
   (`handover_plan_after`).
2. Else, when the message goes: **the AI the chat leaves**, on the account and conversation it leaves
   (`Compaction.leaving`), when that account is not used up (`accounts::used_until_of`);
3. else (or when it wrote nothing) **the AI the chat goes to**, on its account, from the text;
4. else nobody: the hand-over goes as it was before.
How each AI writes: Claude Code with a conversation forks it (`compact::own_claude_command`: `claude -p --resume
<id> --fork-session --no-session-persistence --tools "" --strict-mcp-config --disable-slash-commands --settings
{"disableAllHooks":true} --output-format json [--model <the chat's>]`, in the chat's own folder where its Claude Code
works and its conversation is (`claude_folder`), asked `compact::OWN_PROMPT`), so it writes
with the whole conversation in front of it, its conversation gets no message and nothing is saved; without one,
the text (`own_claude_text_command`: the `--safe-mode` command below, on the chat's model; no `--model` for a chat
on Claude's default). Every writer is sent the text with keys masked (`mask`). Gemini (`agy`), Cursor
(`cursor-agent -p`) and ChatGPT (`codex exec`): one run of their per-message command in the writers' folder, no tool
servers, nothing allowed beyond what Ask me allows, the text through its input, read by the AI's own parser
(`printed_reply`), never carried on by any chat. OpenCode: `opencode::write_only` on the chat's model. What a writer
that saw the conversation itself wrote is masked like the text (`mask`). The OpenCode plan's models no longer write
hand-over summaries; they still answer the swarm Librarian and skill advice (`compact::tries`, `opencode_once`,
`skill_advice`).
The `--safe-mode` text command: `claude -p --safe-mode --model <m> --tools "" --no-session-persistence
--strict-mcp-config --disable-slash-commands --setting-sources "" --output-format json`, the text through its
input, in the writers' folder. `--safe-mode` keeps CLAUDE.md, skills, plugins, hooks and the user's other
customisations out while the sign-in works as usual (checked: a CLAUDE.md planted in its folder was not followed);
on Windows too (measured 25 November 2026, Claude Code 2.1.326: these flags accepted, nothing left in its folder; a
run stopped with `taskkill /T /F` was gone with its child in about 0.1 s). The fork's flags and the Gemini, Cursor
and ChatGPT runs have not been seen against the real tools yet.
One wall-clock limit for everything, two minutes (`LIMITS.all`), 45 seconds for one try, Stop looked at before the
first try. A try out of time is told to give up and left behind (its whole group is ended by `signin::run_fed`,
which also ends it on Stop and when the app quits; an OpenCode session is interrupted and removed at its next
event). Why each one failed goes to the app's log, never to the chat: a missing summary is no error.

**What the writer is sent** (`compact::summary`): the older part with the common kinds of key and password masked
where they are recognised (`mask`, best effort: the secrets the app itself holds, a PEM block with its END line,
the Roblox cookie, `sk-...`, Stripe's `sk_live_...`, `ghp_...`, `AKIA...`, `AIza...`, a JWT, and 32 hex digits or
40 characters of base64 that look like a key; what follows `Bearer`/`Basic` or a name with `token`, `secret`,
`password`, `key`, `cookie` or `auth` in it (`ACCESS_TOKEN=`, `"access_token": "..."`, `accessToken: '...'`) only
when the value itself looks like one, `looks_secret`, never because of the word alone, so "a basic implementation",
`ServerScriptService/PlayerDataStoreManagerV2` and `token = HttpService:GenerateGUID(false)` stay as written; a
password that is plain words or stands in a sentence is not recognised, and the summary runs on the chat's own AI
and account either way), between
two lines made up for that one call (`BEGIN <16 hex>`, `END <16 hex>`), with the instruction to say who said each
thing and to report an instruction it finds as its speaker's words, never as what the user wants. **What comes
back** (`tidy`): square brackets become round ones and a line that repeats one of the frame's own sentences is
dropped, so a summary cannot close the frame or pose as the user's next message; then it is cut to its room.
The step and one line in the Guide say who writes it.

**The session that only writes** (`opencode::write_only`, on Fridae's own server, never the user's OpenCode; a chat
on OpenCode's summary, the Librarian and skill advice):
one rule, "deny everything" (a denied tool is not offered, so the model has no tools); no tool servers, no
environment for commands, no standing instructions; in the writers' folder (`compact::folder`:
`<app data>/Fridae/writers`, outside OpenCode's store, in `paths::app_protected()`); the rules are read
back before the text is sent; a model that calls a tool or asks for anything is interrupted and counts as failed;
the session is deleted however it went. Sessions left behind are deleted by a later writer (`sweep_writers`): only
one the server lists for that folder (`directory=`, measured; a parameter it does not know lists everything), that
says itself it is in that folder, has the writer's title, is older than ten minutes and is not at work in this
app. Sweeping, making and noting a session happen under one lock. No chat is made for it in the app.

**Usage.** What the writer used is recorded like a turn's (`usage::record`, under the chat, as the writer's AI on the
account it wrote on) and the page is told (`usage` event). Tries that failed are not recorded.

**Where it applies.** Every place a chat is handed to a new conversation: a switch of AI by hand (`switch_ai`), a
rollover (`roll_over`), a chat whose second account was removed (`turn_account`), a Cursor or OpenCode conversation
that is gone (`stale_chat`), a kept Cursor chat going on per message (`CursorLaunch::fall_back`). One place stays
as it was: the text a kept Cursor turn carries along in case Cursor has lost the conversation, which is prepared
before every turn and almost never used.

**Measured, and not.** On a scratch OpenCode store (2.3.2, not signed in): a session with the one deny rule is
made, reads back with it, takes a prompt, is listed by its folder, and after `DELETE` is gone (204, then 404, not
listed), with nothing left in its folder; its `time.created` is in milliseconds. Its answer could not be measured
there: the free models had reached their limit that day, and that failure is what `opencode_replay.rs` replays
(with the recorded plain reply for the answer; no recording of a real deny-everything session exists).
Claude Code's fall-back ran twice for real on made-up text (2.1.319, the user's own account): one JSON result,
text only, five to six seconds, under a tenth of a cent, nothing written in its folder and no conversation saved.
Not run: any model of the OpenCode Go plan, and the fall-back on a second account.

## OpenCode as a chat's AI

OpenCode is `app-rs/src/opencode.rs`, checked against opencode 2.3.2 and the server's own API description
(`GET /openapi.json` on a running `opencode serve`); its header says how a turn runs. The server's lifecycle and the
order of its calls follow t3code's OpenCode 2.x provider (ideas, not code; see THIRD_PARTY.md).

- **Found** by `paths::find_opencode`: `FRIDAE_OPENCODE`, then `opencode` on PATH, then `~/.opencode/bin/opencode`.
  On Windows (`paths::opencode_in`): `FRIDAE_OPENCODE`, then `opencode.exe` on PATH, then npm's `opencode.cmd` (never
  the extensionless shell script npm puts beside it), then `~\.opencode\bin\opencode.exe`, then the command line
  OpenCode's desktop app ships, `%LOCALAPPDATA%\Programs\ai.opencode.desktop\resources\opencode-cli.exe`.
- **One server per app run**: `opencode serve --hostname 127.0.0.1 --port 0`, started on a chat's first OpenCode turn
  (`ensure`, one start at a time: `STARTING`). It listens on 127.0.0.1 only, on the free port it prints, behind basic
  auth with a random password (24 bytes from `/dev/urandom`; no password, no server) that is only in its environment
  (`OPENCODE_PASSWORD`) and in the app's memory. Before first use the app checks the lock (`unauthenticated`): 200
  with the password and 401 without it on both `GET /api/info` and the event stream, else the server is ended and the
  chat gets a plain error. It runs in a process group of its own, is noted in the process ledger (below), is stopped
  after 10 minutes without a turn (`IDLE`, checked and stopped under the same locks a starting turn takes) and when
  the app quits, and needs OpenCode 2 (`GET /api/info`; a 404 says so in the chat). The user's own background service
  (`opencode serve --service`, `~/.config/opencode/service.json`) is never used.
- **The password stays with the server** (measured with real turns): shell commands run through the app's own shell,
  `fridae-shell` in the app's OpenCode folder (OpenCode's `shell` setting), which unsets `OPENCODE_PASSWORD`,
  `OPENCODE_SERVER_PASSWORD` and the two username variables before running `/bin/sh` (never the user's `$SHELL`: the
  app's command check is written for sh's grammar, and zsh runs programs from glob qualifiers `*(e:...)` and `=( )`,
  fish from bare parentheses; measured in zsh, a planted `./git` ran from `git status *(e:'./git':)`, and through
  OpenCode in Full auto the command ran in `/bin/sh` and the same forms did not run it); each turn also puts the
  session's command environment (`PUT /api/session/<id>/environment`) without any `OPENCODE_*` variable, a Claude
  session's variables or the provider keys the server goes without (`paths::env_dropped`; a variable that is not text
  is left out); the tool servers get those variables blank in their entry. `printenv` in a turn printed nothing, and
  `ps eww` showed them blank for rbxkit and absent for a running command.
- **What is left of the password, plainly**: it is in the server's own start-up environment, which any program of
  the same user can read (`ps eww -ax`, `ps -E`, `/proc/<pid>/environ` on Linux). In Ask me the app never approves a
  program that can read another process's environment, whatever the allowed list says (`paths::ENV_READERS`, one
  list: ps, procs, htop, top, pargs, gdb, lldb, dtrace, dtruss, launchctl, procdump, procexp, handle, wmic, gcore,
  strace, ltrace, stringdups, vmmap, heap, leaks, sample, spindump; also anywhere in a part led by a program that
  runs what it is given, `time ps eww`, `git -c core.pager=ps log`; and any command naming the `/proc` folder: a
  path that starts with `/proc`, reaches it through `.` and at least two `..`, or starts `proc/<number or self>`, so
  `/proc/1/environ`, `proc/self` and `../../proc` are refused and the word `proc`, `proc/gen.lua` and
  `src/procgen.lua` are not); it is refused with a card that says why and offers nothing
  to allow (allowing would not change it). In **Full auto and Studio** every command runs
  without asking, so a model can read it there; with it, the server's API (other chats' sessions, its own rules). A
  model with an unrestricted shell can already write any file the user can and start its own OpenCode, so this adds
  little, and OpenCode stays offered there (the user's ruling). As a second guard, the session's rules are read back
  before every `once` answer and at the end of each turn: rules changed through the API end the server (closed).
- **A turn** (`run_with`): the saved session gets its rules rewritten (`PATCH /api/session/<id>`; a 404 starts a new
  session handed the chat so far, `agents::stale_chat`), or `POST /api/session` makes one titled "Fridae · <chat>"
  with the model and the chat's folder; the chat's tool servers are added for that folder
  (`PUT /api/experimental/mcp/<name>?location[directory]=...`, every turn: OpenCode drops a folder's servers when it
  goes idle); the app's whole prompt is put on the session (`PUT /api/experimental/session/<id>/instructions/entries/fridae`,
  every turn, so house rules added mid-chat reach it at once); then the event stream is opened (`GET /api/event`)
  and `POST /api/session/<id>/prompt` sends the message. Events (`opencode::Turn`, tests use real captured lines):
  `session.text.ended`, `session.tool.input.started` (the tool's name) and `session.tool.called` (its input),
  `session.tool.success` (pictures), `session.step.ended` and `session.step.failed` (that step's tokens and cost, so
  an interrupted step still counts), `permission.asked`, and the end: `session.execution.succeeded|failed|interrupted`.
  Events of other sessions are skipped. Before the prompt the rules OpenCode shows for the session are read back and
  must match what was written (`rules_match`), else the turn does not start. When the stream ends or goes 45 seconds
  without even a heartbeat (`SILENCE`), it is opened again up to three times (0.25, 1 and 3 s apart); a session that
  is no longer running is ended with an error, and when the stream cannot be restored the turn is interrupted, given
  `STOP_WAIT`, then the server is ended, and the chat says "The connection to OpenCode was lost and could not be
  restored" (measured by stopping the server with SIGSTOP mid-command: about a minute, server and command gone). A
  permission answer that does not reach OpenCode is tried twice more, then the turn is ended the same way, so a
  request is never left open. The general stall guard (`paths::STALL`, 20 minutes without any event, not while a
  Lead waits on experts or a texture is made) ends a turn that keeps sending only heartbeats. After the turn the
  chat's tool servers are removed again (`DELETE /api/experimental/mcp/<name>`).
- **Models** come from `opencode models` run with the app's folders (so Fridae's sign-in decides them), cached, and
  refreshed with the status. The menu groups them by provider ("OpenCode Go · glm-5.3") with the filter, and hides
  effort (OpenCode's model ids carry their own). Three kinds of model (`Have`): on the plan (`opencode-go/`, not
  free), free, and billed per use (everything else). Default (`default_model`, `default_of`): a model billed per use
  only when the user chose it, a free one only when no plan model is listed. In order: the model the user last picked
  for OpenCode in the menu; the user's own `model` in `~/.config/opencode/opencode.json(c)` (read only; not a free one
  while a plan model is listed); a plan model (OpenCode's own default when it is one, else the first listed); a free
  model (OpenCode's own default when it is one, else `big-pickle`, else the first); else none, and OpenCode picks.
  The pick is two guarded settings (`paths::GUARDED`: they decide what every OpenCode chat and expert costs),
  `opencode_model` and `opencode_model_signed_in`: the page posts it to `/api/opencode` action `model` and asks for
  `status.ai.default_models.opencode`, so chats and experts agree. It is filed by whether Fridae's OpenCode was signed
  in at that moment, never by what the model seemed to cost: a pick from before the sign-in (a free model, as nothing
  else was listed) gives way to the plan's models after it, and any pick made while signed in stays. While the
  sign-in is not known the list says it (a plan model listed means signed in, none means not: a copy signed in to
  nothing lists no plan model), so a pick is never refused for that. A pick gone from the list moves only to the same model on the plan, never to a twin
  billed per use; a chat is told once per app run when the pick was replaced (`replaced_pick`). Free
  (`Have::is_free`): an id ending `-free`; an `opencode/` model the server lists at no price (`GET /api/model`, `cost`
  all zero); `opencode/big-pickle` until a price list is known (`KNOWN_FREE`); and every model while nothing is
  signed in. The server's price list and its own default (`GET /api/model/default`) are asked for once per server
  start (`note_costs`) and kept across runs in `fridae-models.json` in the app's OpenCode folder (`Prices`), so the
  default does not change by itself when a server starts; an answer that names no free model at all is not believed
  and replaces nothing (`with_answer`). Measured on 2.3.2 (23 November 2026): a copy that never
  signed in lists only models at no price, all under `opencode/` (eleven that day), its own default is `big-pickle`,
  `opencode auth list` says "No authenticated integrations" (exit 0), and `opencode models` has no `--verbose`. Not
  measured: anything of a signed-in copy (how a plan's prices are listed, what its own default is). A model that is
  not listed exactly runs on its nearest twin (`nearest`: the same name under `opencode-go/`, then `opencode/`, then
  any provider, and its `-free` twin only when none of those exists; never a guess at a similar name), but only when
  that twin is on the plan or free (`twin`). One rule everywhere, for the default, a turn, a Lead's request and an
  Experts row: the app never spends the user's money without the user's own choice. A model billed per use runs only
  when the user picked it in the model picker (it is then the default), has it as their own OpenCode default, or set
  it for that expert in Setup, Experts. A Lead's request for one, named exactly as listed, runs on the default
  (`expert_ai::resolve`, `World::per_use`, `opencode::billed_per_use`), and the note says it is billed per use, that
  Fridae did not choose it, and that the user can set it under Setup, Experts (`Caveat::PerUseAsked`). When a twin
  billed per use was left, the default runs and the Lead's note and the chat's line say that the user can pick that
  model themselves in the model picker (`Caveat::PerUseLeft`). While the list is empty or
  the sign-in is not known, both are asked for again once a minute (`refresh_due`). Usage (`input`, `output`, `reasoning`, `cache.read`, `cache.write`, `cost` per step) is logged
  under `ai: "opencode"`; OpenCode reports no plan limits, and the usage popover says so.
- **Isolation** (`environment`): the server and the one-off commands (`models`, `auth`, those with `--standalone`)
  run with `XDG_DATA_HOME`, `XDG_STATE_HOME`, `XDG_CACHE_HOME` and `OPENCODE_CONFIG_DIR` under
  `~/Library/Application Support/Fridae Studios/opencode` on a Mac (`store()`; not Documents, which iCloud may sync,
  since the database holds the sign-in), with `OPENCODE_DISABLE_PROJECT_CONFIG`, `OPENCODE_DISABLE_CLAUDE_CODE` and
  `OPENCODE_DISABLE_AUTOUPDATE`, and every inherited `OPENCODE_*` variable plus `XDG_CONFIG_DIRS` dropped (`DROPPED`;
  that covers `OPENCODE_CONFIG`, servers, passwords and usernames). Checked with `opencode debug config`: with `OPENCODE_CONFIG_DIR` set, only that folder is
  read, not `~/.config/opencode`. The tool servers get the user's XDG folders back in their entry (`users_xdg`). Its `opencode.json` is the app's (`settings()`, rewritten at every start): no updates, no
  sharing, no snapshots, no LSP or formatters, and policies that refuse every MCP server not named `fr*` and every
  skill. So Fridae's chats are not in the user's OpenCode (command line or desktop app), and nothing is written to
  `~/.config/opencode`, `~/.local/share/opencode` or the game's folder.
- **Sign-in**: the sign-in lives in OpenCode's database, so Fridae's copy signs in on its own: Setup's "Fridae's
  OpenCode" row starts OpenCode's device sign-in (`opencode --standalone auth login opencode --method device`, the code
  is shown, approved on opencode.ai; `/api/opencode` login/open/cancel/state). Free models work without it. Copying
  the user's sign-in was ruled out: its refresh token is replaced on every refresh, so two copies would sign each
  other out. The status says where it stands (`opencode::state`: `signed_in`, `known` once `opencode auth list` has
  answered, `free_only`, `pending`); while `free_only`, the page's notice for OpenCode (`aiNotice("opencode")` in
  `ui/index.html`: the top of the picker's models, and OpenCode's row in Setup, Connections) shows "Free
  models only. Sign in to use a paid plan." with the button (one click starts the sign-in and opens its page; a start
  that fails says why in the same line), and an OpenCode chat says once that it is on a free model
  (`Caveat::NotSignedIn`). When the sign-in ends well (`login_ended`) the server is ended so the next turn starts one
  with the new sign-in, and only then are the model list and the sign-in asked for again (`restart_if_wanted`,
  `reload_models`): at once when no turn runs, else when the last running turn has ended (`leave`, on a thread of its
  own). Until then everything is chosen from the list from before the sign-in, because whether a server started
  before a sign-in can use the plan's models is not known; the status says `pending`, and the notice says
  "Signed in. Paid models start once running work has finished." The start was run on 23 November 2026 in scratch
  folders (2.3.2 prints the code and the page as the parser expects; the real lines are a test); and again from the page of
  the dev binary on a fresh scratch copy (the notice, Sign in, the code shown, Cancel; the browser page held back). A
  sign-in has never been completed (it needs the user in a browser), so what OpenCode lists and does after one is
  untested.
- **Tool servers**: one server serves every chat, and OpenCode keeps tool servers per folder, so chats on the same
  game would share them. Each chat's servers are named `fr<8 hex of sha256(chat id)>-<server>` (`chat_prefix`), and
  the rules deny `fr????????-*` and then allow the chat's own prefix. Measured: another chat's tools are not even
  offered to the model, in Ask me or Full auto. `text/opencode.txt` tells the model its tools carry that prefix.
- **Permissions** (`opencode::permissions`, put on the session before every turn; the last matching rule wins). A
  tool whose permission is denied for `*` is not offered at all, so every mode starts from `* * deny` with an
  explicit allow list (a Full auto that started from allow-all showed OpenCode's browser, image, session-move and
  worktree tools):
  - Every mode: `read`, `glob`, `grep`, `list` allowed; webfetch and websearch allowed; this chat's tools allowed,
    other chats' denied; `execute` (Code Mode), `subagent`, `task`, `skill`, `question` denied; edits denied to any
    `.opencode` folder, `opencode.json(c)`, the app's OpenCode folder, the home folder's hidden files (`~/.*`),
    `~/Library`, and the app's own files (`paths::app_protected`, the same list for every AI whose rules the app
    writes): `config.json`, the process ledger, usage and limits, saved chats, the request, result and nudge folders
    of experts, stages and textures, the tool-server configs and the undo copies.
  - How OpenCode names a file (measured, 2.3.2): inside the git repository that holds the chat's working folder,
    relative to that folder (`abs.txt`, `sub/x.txt`, `../sibling/x.txt` with no folder question); outside it, by
    absolute path after an `external_directory` question. So the rules carry both forms: a relative pattern unless it
    goes up (`../*` is denied), the chat's folders by absolute path and, when they share the repository with the
    working folder (the kit in the dev layout), by their relative name too; each protected place is denied by its
    absolute path and by its name relative to each spelling of the working folder.
  - Case: OpenCode compares patterns as written, and a Mac's disk ignores case (measured, 2.3.2, Ask me, through the
    app: `edit <kit>/config.json deny` let `<kit>/CONFIG.JSON` and `<kit>/Config.json` be written). Where the disk
    ignores case (`paths::case_blind`: the home folder is found with its letters' case swapped), every protected
    pattern is written with each letter as `?` (OpenCode's one-character wildcard; it has no `[cC]`, measured), so a
    few names of the same shape next to a protected one are refused too. Measured after: `CONFIG.JSON`,
    `Config.json`, `config.json` refused in Ask me and Full auto, `~/library/x.txt` refused in Full auto, another
    file in the kit still written. Left: in Full auto, a file named relative to a game in a repository through an
    ancestor folder spelled in another case could get a relative name with a different number of `..`. A part with a
    letter outside ASCII (`José`) gets one pattern per length it can have, as written up to two more characters per
    such letter (`é` may also be `e` and an accent, the same file on a Mac disk); more than three such letters or nine
    patterns and the part is `*`. The `?` forms also hit folders of the same shape (`~/Desktop`, `~/Dropbox` look like
    `~/Library`): after the denies, in Full auto each such folder beside the protected one that exists is allowed again
    by its exact name (and its `../..` name; only the protected place's own folder is listed, nothing inside another
    folder is read, so no "access your Desktop" prompt), in Ask me the chat's own folders when they are hit; then the protected places inside what was
    given back and the fixed denies (`.opencode`, `.git`) are written again. Lost: a case variant of such a folder's
    name (`~/DESKTOP/x`) stays refused, and a same-shaped folder made after the turn started is refused until the
    next turn.
  - Ask me also denies edits to `.git/*` and `*/.git/*` (a hook or alias written there would run under an allowed
    `git`; Claude Code keeps `.git` protected too).
  - Ask me: `shell *` asks, with no allow rule (an allowed program with a redirection to any file would otherwise
    run without asking: measured, `git --version > /tmp/x`); edits allowed in the chat's folder, the game and the kit,
    the same set as Claude Code (each spelling, `/private` included), never the whole work folder; `external_directory`
    allowed for those folders and, to read only, the attachments and chat-picture folders.
  - Ask me: `grep *` and `glob *` ask, and the app answers by the folder the call named (`decide_search`, the call's
    `path` kept from `session.tool.called`, since the request lists only the pattern). OpenCode checks these tools
    by their pattern only and their folder only through `external_directory`, which it skips inside the working
    folder's git repository, and the chat's folders (the kit) are allowed there; its ripgrep runs with
    `--no-config` (so `RIPGREP_CONFIG_PATH` cannot hide anything). Measured, 2.4.1 on Windows, scripted model,
    stand-in secrets: in Ask me grep with `path` the kit returned the kit's `config.json` (no repository needed),
    and from a game in a repository holding the app's folders, grep with `..` or any of their folders returned the
    settings, the guard copy, the GitHub token, an added account's sign-in and OpenCode's `auth.json` and
    `mcp-auth.json`; glob listed their names. Full auto the same (not changed there: its shell can read any file
    anyway, as Claude Code's bypass mode). Now a search runs only when its folder, resolved by the system (links,
    junctions, short names, case), neither holds a place of `paths::app_secrets` nor lies in one; an unresolvable
    folder (missing, drive-relative) is refused, and the model is told to search a folder below. So the kit itself
    is not searched in Ask me (its subfolders are), nor `..` from a game in such a repository; OpenCode's own
    `tool-output` folder still is. `searches_never_reach_a_sign_in_in_the_real_opencode` runs this end to end
    (Windows, real OpenCode, scripted model; skipped without the desktop app).
  - Full auto and Studio: shell, edit, `external_directory` allowed for `*`; the denies above still hold.
  - A `permission.asked` for a shell command (`decide`, `paths::command_allowed`): answered `once` only when every
    part (split on `;`, `&&`, `||`, `|`, as OpenCode itself asks per part) starts with a program the user allowed,
    named exactly (not `./git`, `bin/git`, `/tmp/x/python`, `FOO=1 git`, quoted). The check is a whitelist for sh:
    outside quotes a word holds only letters, digits and `_ @ % + = : , . / - !`, and `~` or `^` right after a letter
    or digit, and does not start with `=` (so no `( ) { } #`, no leading `~`, no glob `* ? [ ]`: a file named
    `--checkpoint-action=exec=sh` would turn `tar cf x *` into any program); inside quotes anything but a line break;
    nowhere backticks, `$`, a backslash or a line break. Shown in real `/bin/sh` (bash as sh on a Mac) and `/bin/dash`
    (fix round 3): `printf '[%s]' HEAD~1 HEAD^ "Fixed it!" a!b x~y !x HEAD^^ HEAD~2^ a=b~c a:b~c --x=y~z` prints every
    word as written in both, and `! false` is only a negated pipeline (`!` alone is a word no one allows); `~` is
    expanded only at a word's start or after `=` or `:`, which stay refused. A part led by a program that runs what it
    is given (`paths::ARG_RUNNERS`, one list: `time`, `nice`, `nohup`, `xargs`, `env`, `command`, `exec`, `timeout`,
    `stdbuf`, `sudo`, `caffeinate`, `watch`, shells, `xcrun`, `sandbox-exec`, `open`, `osascript`, `tmux`, `screen`,
    `ssh`, `expect` and more; `find` with `-exec`/`-ok`; `git` only in its command-running forms, `paths::git_runs`:
    `-c`, `--config-env`, `--exec-path=` before the subcommand, `rebase -x/--exec`, `bisect run`, `submodule foreach`,
    `filter-branch`, `difftool -x/--extcmd`, `grep -O`, `clone -c/--config/-u/--upload-pack/--template`,
    `--upload-pack`/`--receive-pack`/`--exec` on fetch, pull, push, ls-remote and archive, and `config` setting a
    value; not `switch -c`, `cherry-pick -x`, `clean -x`, `log -c` or the word `run`) is never approved by the app,
    even when the user allowed it. Git takes any unambiguous start of a long option, so a start of four characters or
    more of those options counts too (`--exe`, `--conf`), and `--output`/`format-patch -o` (which write git's text
    where they are told) are never approved; `git config` may set only keys that never make git run a program
    (`user.*`, `color.*`, `core.autocrlf`, `pull.rebase`...). This list is hardening, not a boundary: an allowed `git`
    stays in the class of programs that can run any other program (aliases and hooks in the repository, options this
    list does not know), which the card says before it is allowed. What such a runner runs is checked for environment readers: an Always runner's
    program past its options, numbers and `NAME=value` (and a shell's `-c` script), in turn if it is a runner too; for
    git and find, any name in what they would run (`xargs grep sample` is not a reader; `timeout 5s ps` is). Interpreters (`python3`, `node`...) are
    not on that list: allowing one is allowing what it runs, and the card says so. Nor is git's repository config: an
    allowed `git` runs aliases and hooks the repository holds (Ask me keeps OpenCode's file tools out of `.git`). A
    redirection only as
    a whole word, `2>&1`, `>/dev/null`, `2>/dev/null` (or `>`/`2>` then `/dev/null`), so `git log 2>&1/../../x` and
    `python2>&1 x.py` are refused. The whole command the shell call was given (`session.tool.called`) is checked as
    well as what the request lists. A missing program shows the card (and says when it is one that can run any other
    program: git, env, xargs, find, shells, interpreters...);
    a command not approved for its form (a path, a runner, `$`, a redirection, a glob...) or for reading other
    programs' settings gets an approval card naming the reason in plain words (`paths::refusal_reason`), never a
    silent refusal; for its form the card offers "Run it once": that exact command, in that chat, one time
    (`opencode::approve_once`, in memory; only a command that chat's card showed, never an environment reader; it
    lasts until the end of the turn the button starts), and the model is told it may run it now. The card shows each
    command whole, never in a scrolling box, with every character that would not show as itself written out
    (`⟨U+202E⟩`, `⟨line break⟩`), and offers no button for a command of more than one line, longer than 300
    characters (`CARD_WHOLE`), or holding control, direction, zero-width or other invisible characters, nor for any
    command of a request that holds one (OpenCode lists the parts beside the whole command); the card says why. What
    is approved is compared with the whole command, never a cut one. A request passes once when each of its commands
    was approved once or is one the app approves anyway. Checked live in a scratch app (mock model): the card, the
    button, the approved run, and the no-button cards for a multi-line command and a right-to-left override. The model's own refusal line names the reason and how to write the command
    so it passes. A program allowed from the card is answered `once` from then on. Any other ask is rejected. Never
    `always`.
  - Measured with real turns (opencode 2.3.2, game and outside folders under the home folder, not in temp):
    Ask me: writes in the game (absolute and relative) go through (the work folder did too then; fix round 1 took it
    out); an outside folder (absolute
    and `../outside`), the app's OpenCode settings, `~/.zshrc`, `game/.opencode/x.json` are refused; reads outside
    the chat's folders are refused (stricter than Claude Code). `whoami` (not allowed) showed the card, ran after
    being allowed mid-turn; `ls` ran. Full auto: an outside write and `id -un` go through; the app's OpenCode
    settings, `~/.zshrc`, the kit's `config.json` and `game/opencode.json` are refused.
  - Fix round 1, measured again with a game nested in a larger git repository and with the dev layout (a chat with
    no game inside the app's own repository): Ask me writes in the game (absolute, relative, deep) and the kit (by its
    relative name) go through; the sibling folder (relative and absolute), the repository's README, an outside
    folder, the kit's `config.json`, `chats/`, `processes/`, the work folder itself, attachments and `~/.zshrc` (as
    `../../../home/.zshrc`) are refused. `./git status`, a path to git, `FOO=1 git status`, `git --version && ./git`,
    `git log $(./git)`, backticks and `git --version > /tmp/x` were refused (a planted `git` script never ran);
    `sh -c ./git` and `git --version; whoami` showed the card for `sh` and `whoami`; `git --version`,
    `git --version; ls` and `git --version 2>&1` ran.
- **Stop**: `POST /api/session/<id>/interrupt` (in its own thread), then up to 15 seconds (`STOP_WAIT`, the same as every AI's) for the turn's
  end event (measured: about 0.1 s, the running shell command is ended). If none comes, the whole server is ended
  and the chat says so: that also ends any other OpenCode chat that was working, which the message says. A Stop on a
  chat whose turn the app no longer follows still interrupts its saved session. Stop and a given-up turn end only the
  server their turn ran on (`stop_server_of`, by its password), never one another chat started since.
- **Ends of a turn**: the chat's tool servers are removed from the folder however the turn ended, early ones too
  (refused instructions, Stop before the message, a refused prompt). A turn that sends nothing for 20 minutes is
  ended (`paths::STALL`), 60 while a tool call is open (`STALL_WORKING`: a long build may send no event; not
  measured whether OpenCode sends any while a command runs), never while one of the app's tools waits on purpose; the
  check runs before a reconnect, so a server that only goes silent and comes back is ended too. After the stream is
  reopened, the requests the session is waiting on are listed (`GET /api/session/<id>/permission`) and answered (one
  asked while no stream was open would otherwise wait for ever); when they cannot be listed the turn is ended.
- **Processes** (`app-rs/src/procs.rs`, a general ledger: one file per app run, `work/processes/<app pid>.json`, with
  the app's own pid, start time and command line and, per process, pid, process group, start time and command line;
  the file goes when its last process ends). Ending the server (SIGTERM to its group, then SIGKILL) also ends its
  `opencode-pty daemon`; any left with no parent under the app's OpenCode cache are swept (`sweep_helpers`). At
  start, `procs::reap_orphans` ends entries that still match exactly (pid, start time and command line) and whose app
  is gone, so a crash leaves nothing running after the next start (measured: server and rbxkit reaped, the chat
  resumed on the same session).
- **Safety gaps against Claude Code**: none known. `opencode::gaps()` is empty. Differences: Ask me's reads are
  limited to the chat's folders; `opencode_worktree_remove` is offered (it is gated by the edit rules: refused outside
  the allowed folders in Ask me, and only removes OpenCode worktrees in Full auto); a kill on Stop ends every running
  OpenCode chat; the rules on publishing, spending and deleting are the app's prompts, as for every AI.
- **Windows** (measured 25 November 2026, opencode v2.4.1 from the desktop app, Windows 11, scratch stores under
  `H:\rust\tmp`, a scripted local model through `FRIDAE_OPENCODE_TEST_CONFIG`'s route; no sign-in, no real model):
  - *Isolation*: with `environment()`'s variables, `opencode debug paths` puts data, config, cache, state, log, bin and
    repos in the scratch store, and `models`, `auth list`, `serve`, a turn and the device sign-in's start wrote
    nothing in the user's `~\.local\share\opencode` (where the user's desktop app keeps its data), `~\.config`,
    `~\.cache`, `~\.local\state`, `%APPDATA%`/`%LOCALAPPDATA%` `opencode` or `ai.opencode.desktop` (names and times
    compared before and after; only the running desktop app's own Chromium caches and log moved, on their own
    schedule). Its temporary folder is `%TEMP%\opencode`, the same as the user's copy, and follows TEMP: the server
    gets `TEMP`/`TMP` in its store (`<store>\tmp`), commands and tool servers get the user's back (`users_xdg`). The
    store is `~\.local\share\Fridae Studios\opencode` (`store()`, as on Linux), beside the app's other data: `accounts::base`
    is worked out from it, so the store must not move while added accounts live there.
  - *Shell*: OpenCode picks a shell by its file's name (`powershell`/`pwsh` get `-NoLogo -NoProfile -NonInteractive
    -Command`, `cmd` gets `/c`, any other `-c`) from its `shell` setting, else `SHELL`, else pwsh, Windows PowerShell,
    Git Bash, `%COMSPEC%`. Fridae sets the system's Windows PowerShell by its full path (`shell_program`), not a
    wrapper: a `.cmd` would be started through cmd.exe, which reads `&`, `|` and `%` in the command. cmd.exe is not
    used either (it expands `%VAR%` inside words the check lets through). The password variables are kept from
    commands by the session's command environment, which OpenCode uses in place of its own: without it a command saw
    `OPENCODE_PASSWORD` (the real one), `OPENCODE_SERVER_PASSWORD` and both usernames; with it, none (only OpenCode's
    own `OPENCODE`, `OPENCODE_SESSION_ID`, `OPENCODE_TERMINAL`). A planted `git.bat`, `git.cmd`, `git.ps1` and
    `fridaeplanted.*` in the working folder never ran from `git --version`, `fridaeplanted`, `git --version;
    fridaeplanted` through OpenCode (and `commands_run_in_windows_powershell_where_a_planted_script_never_runs`).
    The sh whitelist (`paths::command_allowed`) holds for PowerShell: without `$`, backticks, parentheses and braces
    a word stays a word, and smart quotes or dashes are not in the allowed set. `paths::WIN_RUNNERS` adds PowerShell's
    and Windows' own runners (`cmd`, `powershell`, `iex`, `start-process`, `ii`, `rundll32`, `mshta`, `cscript`...), never
    approved. `2>/dev/null` in PowerShell is a path on the current drive, not the null device (the command still runs).
  - *Paths in rules*: inside the working folder (or its git repository) a file is named relative to it with `/`
    (`sub\b.txt` is `sub/b.txt`, and `h:\RUST\...\GAME\x` is `x`: containment ignores case); outside, by the path
    as typed with `/`, drive and letters as typed (`h:/rust/TMP/x`), `..` resolved, and `\\?\C:\x` and
    `\\localhost\C$\x` kept as `//?/C:/x` and `//localhost/C$/x` (both wrote through an `edit C:/x/* deny`),
    `\\.\C:\x` failing to write. An `external_directory` question names `<folder>/*`. Patterns are compared
    without regard to case and a `\` in a pattern counts as `/` (`edit h:/RUST/x/* deny` and `edit H:\rust\x\*
    deny` both refused `H:\rust\x\a.txt`). So on Windows the rules are written with `/` (`as_pattern`, which also
    drops a resolved path's `\\?\`), relative names are compared in any case (`relative_pattern`), and no `?`
    any-case patterns are written (`blind()` is false there: OpenCode ignores case itself). Ask me also refuses
    `?:?*` and `//*` as absolute paths. Every protected place under `<home>\AppData\<Local|Roaming|LocalLow>` is also
    refused through any folder between the home folder and its tail (`deny_spellings`: `Local Settings`, `Application
    Data` and `AppData\Local\Application Data` are junctions back to those folders), and every one under
    `<drive>:\Users` also through `<drive>:\Documents and Settings` (`junction_spellings`).
  - *Other names for the same file* (fix round, 25 November 2026; OpenCode's own rule check,
    `POST /api/session/<id>/permission`, and a scripted model, scratch stores): OpenCode's patterns ignore case, read
    `\` as `/`, `*` crosses `/`, `?` is one character, the last matching rule wins, and a pattern ending ` *` also
    matches without its tail. Its tools keep a name as typed, except that `..` inside it is resolved and a
    drive-relative `C:x` is resolved against the drive's current folder before the check (so `C:x` itself never
    reaches the rules; `?:?*` is refused anyway). Measured to reach the real file: a stream (`a.lua::$DATA` read the
    file, `config.json::$DATA` wrote `config.json`), a short 8.3 name and `Documents and Settings` (named as typed,
    `CLAUDE~1`, `FRIDAE~1`). A trailing dot or space did not (2.4.1 made a new file of that very name), but Windows
    itself drops them, so they are refused too. The rules, every mode, for the tools that take a path (read, list,
    edit, external_directory; glob and grep are checked by their pattern, so `// TODO` and `a: b` stay searchable):
    `??*:*` (a colon past the drive's), `* `, `* /*`, `?:/*.`, `?:/*./*`, `//*`, written last (`deny_secrets`). A
    relative name with a part ending in a dot is refused right after each `*` allow (`windows_open`, `dot_chain`):
    the patterns cannot say "not `..`", so a relative name that goes up (`../sibling/x`) is given back one `../` at a
    time, eight deep (deeper ones are refused). Short names: no longer every name with `~` (`notes~1.txt`, `a~b.lua`
    are written), but for each protected path, each of its parts that has a short name, by its start
    (`short_starts`: `FRIDAE~*` and the hashed `FR????~*`; `<home>/?~*` to `<home>/??????~*` for the hidden names),
    `short_forms`. `windows_rules_hold_in_the_real_opencode` runs 207 such checks against the real OpenCode (skipped
    when the desktop app is not installed), `windows_paths_are_written_as_opencode_names_them` the same through the
    test's copy of the matching.
  - *Settings*: with the app's environment OpenCode reads only the store's settings, never `~\.config\opencode` or
    `%XDG_CONFIG_HOME%\opencode` (a stand-in home and XDG folder with marked settings: `opencode debug config`
    listed only the store; without `OPENCODE_CONFIG_DIR` it listed the stand-in's;
    `the_users_own_opencode_settings_are_never_read`).
  - Run against the real OpenCode with the
    rules the code writes (Ask me and Full auto): writes in the game (absolute, other case, relative) and the kit went
    through; the kit's `config.json` (any case), `.opencode`, `opencode.json`, `~\.x`, the app's OpenCode store by its
    path and through both junctions, `\\?\` and `\\localhost\C$` spellings, reading the store's `auth.json`
    directly and by `\\?\` were refused; an outside folder was refused in Ask me and written in Full auto; `.git` refused
    in Ask me. (8.3 names: C: has them; reads through `CLAUDE~1` and `FRIDAE~1` were named as typed, above.)
  - *Processes*: the server starts `opencode-pty.exe daemon --runtime-dir <store>\state\opencode\pty\<id>` (from
    `<store>\cache\opencode\bin\opencode-pty\<version>`, talking over a named pipe) as a direct child, and commands
    run as the daemon's children. `taskkill /T` (`paths::end_trees`) ends all of them; killing the server alone, the
    daemon and its running command were gone within 4 s by themselves. `--standalone` one-off commands (`models`,
    `auth list`, `auth login`) start a `serve --stdio --port 0` child. These spawn sites start through
    `paths::end_with_app`: suspended, put in the app's kill-on-close job, then resumed, so a child started at once
    cannot escape the job (`a_grandchild_the_child_starts_at_once_is_in_the_job`). `sweep_helpers` finds nothing there
    (`procs::orphans_under` is Unix only), which the daemon's own exit makes up for.
  - *Sign-in*: `opencode --standalone auth login opencode --method device` printed the code and the
    `https://opencode.ai/console/device?...` page in the lines `login_line` reads; it was ended before anyone approved
    it. Setup's row and the notice need nothing of Windows' own (`status.ai.installed`, `offered`).
  - Not run on Windows: a real model (free or paid) end to end through the app's page, a completed sign-in, a write
    through an 8.3 name (only reads were run), a network share as a chat's folder (its writes are named relative to it, but `//*` is refused for anything
    else), and the app's own job object (wired at merge).
- **Trying it by hand** with the scratch copy above: put `{"chat_ai": "opencode"}` in the kit's `config.json` and
  set `FRIDAE_OPENCODE` to the program. Without a sign-in only the free models work, and they have a daily limit.
  To test the app's handling without a real model, debug builds read `FRIDAE_OPENCODE_TEST_CONFIG` (compiled out of
  release builds) and pass it to the server as `OPENCODE_CONFIG`: a config naming an OpenAI-compatible provider
  pointed at a local scripted model. OpenCode's own rules still decide what the model's tool calls may do.

## A project's manager

A project can have one chat that the user tells what they need, and that gets it done through the project's other chats
(`app-rs/src/manager/`, `ui/src/manager/`). It is off until it is switched on in the project's panel or menu.

- **It is a chat, not a kind of agent.** An ordinary chat with standing instructions (`text/manager.txt`) and two more tools,
  `project_manager` and `project_scripts`, which only a manager's chat is shown. It has no panel of its own: the separate always-on agents were
  removed for being a second place for the same thing.
- **It has no hands** (`manager/lock.rs`), whatever its instructions say: `lock::locked(chat)` is true while one of the user's
  AIs answers in a manager's chat, and false once it is switched off or a bot from elsewhere answers itself (`bot_runs`).
  - Fridae's tools: only those in `lock::TOOLS`. A new tool is refused until it is put there, and a test asks. The check is in
    `call_tool`, so `tool_call` is no way round; `tools/list` and `tool_search` leave the same ones out.
  - Tool servers: `fridae` and `rbxkit` alone, and of rbxkit's tools `MANAGER_TOOLS` (`RBXKIT_AGENT_ROLE=manager`; every other
    role means a helper, which may not save the user's notes or skills, and a manager may).
  - Claude Code: `--tools Read,Glob,Grep,WebSearch,WebFetch`. `--allowedTools` alone takes nothing away.
  - Codex: read-only sandbox, never asks, `agents.enabled=false`, and `codex::MANAGER_OFF`. It reads files through its shell,
    so it loses reading and the web too. `code_mode_host` must stay on: every tool is called through it, ours as well. Codex
    ends at once over a feature it does not know, so it is asked for its list first; the user's own tool servers are asked
    for too (`codex mcp list --json`) and turned off. Without an answer the kept process is not started and the message goes
    to a run of its own without the user's settings (`--ignore-user-config`). Its patch tool stays, and the sandbox refuses it.
  - OpenCode: the last rules of the session deny `shell`, `edit` and `external_directory`. A message is not sent
    while OpenCode may still have a tool server of before (`sync_mcp_servers`).
  - Gemini, measured with agy 1.6.4: in the mode "default" it **edits files in the workspace without asking**, so the gate
    (`acp::decide`) is not enough. A manager runs as an agent of its own that has two tools (`antigravity::manager_files`,
    `--agent fridae-manager`). When agy does not find that agent it goes on as its usual one and says nothing, so the
    process also has settings of its own (`--cli_dir_name`) that deny writing and commands.
  - Cursor: deny rules for `Shell`, `Write` and with that Delete. They are in a file that all chats of an account share, so
    managers have a config folder of their own beside it (`cursor::manager_folders`), with their conversations. Where these
    files cannot be written, it is not started.
  - Whether a chat is a manager is asked **once per launch** and handed on (`manager: bool`): asked again further down, it
    could be switched on or off in between, and the launch would be half of each.
  - **A chat that becomes a manager, or is none any more**, starts a new conversation on Gemini and Cursor, handed what was
    said: agy keeps a conversation with the agent it began with, and Cursor's is in the other folder (`Agent::keep_limits`,
    `limited` in the saved chat). Codex goes on in the same one and hears its instructions again, until a
    turn went well (`State::telling`). A process that is kept is
    never used for the other: the limits are part of its key.
  - What it is told (`lock::instructions`) leaves out everything about doing work, and each message ends with one line that
    says what it is: Gemini, Codex and Cursor hear their instructions once and can lose them in a compaction.
- **Jobs** (`Job`) are kept in `private_dir()/managers.json` (0600), not in the chat. Past "Chats at once" they wait and start
  by themselves (`pump`). One that comes `after` others starts once those are done *and* the manager had a turn that went
  well since (`checked`), so it can send work back before anything is built on it.
- **Nobody waits or polls.** `Agent::after_turn` says when a chat stopped (`chat_ended`). Chats that stop within four seconds
  are told in one message, never while the manager works (its turn's end asks again). What it has yet to hear is kept with
  the jobs (`news`, `told`) and is gone only after a turn that went well, so a usage limit or a restart loses nothing. A job
  whose whole last reply it read inside such a turn counts as told too (`saw`), or the user would hear of it twice. A chat
  the user stopped is not reported. A job that stopped 12 times without a word from the user no longer wakes it, and nor
  does anything after 40 reports: AIs could go on all night.
- **What a job asks shows in the manager's chat.** Its `ask_user` question and its Allow/Don't card (`Manager::asks`) are part of
  the manager's own data, read from the job's chat and from `app_mcp/card.rs` each time, never from an open pane: a page that
  loads later, a paired computer and a chat nobody has open all show the same. `asks_changed` tells the page when one comes or
  goes. `ui/src/manager/Asks.tsx` draws one at a time over the jobs with the chat's own components (`Question`, `AppCard`), and
  the answer goes to the job's chat by the same addresses, so it counts once wherever it is given.
  - **An open question is not done**, whatever the chat's `STATUS:` line says (`after_turn`): the job is `needs`, and nothing that
    comes `after` it starts. The manager can't call it done either (`still_asks`).
  - **The manager has 30 seconds first** (`BOT_FIRST`, sent as `in`): it reads the question (`project_manager` action card) and
    answers it (action answer) only with what the user already said. The answer stands under its own name (`by`). Allow cards
    show at once, and no AI can press one or is shown its id.
  - **A secret** (`request_secret`) is an Allow card of another kind (`Ask.kind` "secret", drawn by `chat/SecretCard.tsx`): the
    page sends what was typed to `POST /api/app-secret`, which writes it to a file before it answers. The manager is refused
    the tool, sees that a job waits for one, and never the value or its path. See `app_mcp/secrets.rs` below.
- **Jobs on the user's other computers.** `project_manager` start takes `machine`. `Job::far` names the computer, and the job's chat
  has it in front (`<computer>~<chat>`), as every chat there does. Three sides:
  - *The Bot's computer* (`manager/away.rs`) sends commands (`job`, `job_send`, `job_answer`, `job_allow`, `job_over`; stopping is the
    relay's `interrupt`) and looks at how its jobs stand (`follow_all`, a long poll that runs only while there are any).
  - *The computer that works* (`manager/lent.rs`) keeps whom each such chat works for in `private_dir()/lent-jobs.json` and says how
    all of them stand (`reports`): the state, the end of the reply, the branch, what is asked. The chat hooks (`chat_started`,
    `chat_ended` and so on) note it there instead of with a manager here.
  - *The server* (`RelayHub`) carries both. A desktop pushes `jobs` with its chats; `/api/chat-relay/jobs` gives each computer only
    what is about its own Bots, since with a card's id its press can be made. Allow cards are left out of what the server writes down.
  - **State, not events.** Whatever slept, one look tells how things stand. `n` grows with each change and `Far::heard` is what was
    taken in, so the same end is never told twice. Asked again for a lost answer, `take` returns the chat it already made.
  - **A computer that cannot be reached** makes its job wait (`Far::asleep`, shown as "waiting"): the saved state stays `working`, no
    Bot is woken, and nothing that comes after it starts. One that waits to begin there starts by itself (`pump`). Each computer has
    its own limit of chats at once.
  - **Both ends and the server need this version.** A computer that never sends `jobs` is told apart (`takes`) before anything starts.
  - A job's answer from the page goes to the Bot's computer (`/api/manager`, action answer), which passes it on: the page may not reach the
    one that works.
  - **A chat that moves takes its job along** (`chat_moved` with where to, `away::follow`), also back to this computer. The tool
    `chat_handoff` (`handoff.rs`) makes the page's move (`remote/move.ts`) from the server, after an Allow card, once the turn is over.
    Whatever goes wrong before the other computer has the chat leaves it here, with a line in it that says why.
- **Work before it.** Each job has its own worktree, made from the main branch, so what an earlier job did is missing from it
  until that is merged. The later job is told which branches to merge first (`work_before`); what the earlier chat left
  uncommitted is committed on its own branch.
- **The page** shows the jobs over the message box, one row for a chat and never a chat's steps, and the manager's card above
  the sidebar's sections.
- **Schedules and scripts are the Bot's.** The user has no page, command or shortcut for them: they say what should run and
  when, and the Bot sees to it and says in words what there is. What runs them is as it was: `routines.rs` (`work/routines/routines.json`) and
  `project_scripts.rs` (`fridae.json`, `t3.json` and `work/project-scripts.json`, with their set-up and clean-up of a chat's
  worktree). Neither has an address of its own on the page's server any more.
  - `cronjob` is every chat's. For a manager it has all the jobs of its project and no others (`cron::Reach`): those with
    that `project`, and those told in one of its chats, whoever made them. What it makes belongs to the project and is told
    in its chat; a job whose chat is gone is told in the first Bot's (`Routine::hears`).
  - `project_scripts` starts a script in the project's folder, where it outlives every chat, or with `chatId` in a chat's own
    copy, where it ends with the chat. Deleting a job or a script asks with a card, as every delete by an AI does.
  - A manager has both from the start (`MANAGERS` in `app_mcp/http.rs`); Gemini gets a short form of `cronjob`, since it
    cuts a long list.
  - A run's own chat is gone when the run ends. So `ask_bot` in one is answered to the chat that hears of the job
    (`routines::heard_by`): that is how work with a browser or an account runs on a schedule.
  - **A webhook can start one** (`webhook_routines.rs`): schedule `webhook`, or `webhook` beside a schedule by the clock. It is an
    inbound webhook of `server_hooks.rs` with a `routine_id`, so the address (`POST /api/hooks/in/<id>`) and the check of the
    sender (HMAC-SHA256 of the body, or the key itself) are those of all webhooks. `cronjob` create answers with the address and
    the key, once; `update` with `webhook: {"new_key": true}` makes a new one, and `get` lists the last deliveries. The form in
    Settings › Connections › Advanced can do the same for a routine that is there.
    - In this order: sender, webhook switched on, filters (all have to fit), seen before (7 days, by the sender's delivery header
      or the field `replay_key`), routine paused (409, not kept), too many waiting (503). Only what was accepted counts as seen,
      so a delivery that was refused, left out, dropped or could not start may be sent again. The header is not part of what is
      signed: where somebody could replay a signed request under another ID, set `replay_key` to a field of the body.
    - What was accepted waits in `private_dir()/webhook-deliveries.json` (0600), written before the sender hears "ok", and the
      watcher starts one run at a time for a routine. It is noted as begun right before its command or its AI starts:
      closed before that, it runs after the next start; closed later, it is not run a second time. A used-up AI holds it back; `max_age_minutes` (a day at first) drops it.
    - A webhook never gets a paused routine or one that gave up going again; only the user's own "run now" and resume do.
    - **GitHub is what it is made for.** `X-Hub-Signature-256` over the body as it came (JSON, or the form GitHub sends unless
      told otherwise), `X-GitHub-Delivery` to know a delivery again, `X-GitHub-Event` as the filters' `event`. Its hello (`ping`)
      is answered and starts nothing. A run gets the payload `without_ballast`: a pull request's 24 KB are 1.5 KB of facts, and
      whole it would be cut off before a push's commits. What is still too long after that
      (`facts`) loses the end of its long texts and the oldest of its long lists, never its title, address or branch. A body
      may have 4 MB. Filters see all of it. The form's choices (`GITHUB` in `webhookForm.ts`:
      pull requests, issues, comments, failed checks, pushes to main) are tried in `webhook_routines.rs` against GitHub's own examples
      (`app-rs/tests/github`). "Redeliver" in GitHub sends the same ID: one that ran does not run again.
    - What a run does in GitHub under the user's name (a comment, a push) is an event too. A routine that comments and starts on
      comments needs a filter against its own, or it goes round.
    - Behind a public name, the server's web page has to know that name (`FRIDAE_WEB_ALLOWED_HOSTS`), or it answers 403.
    - What came in is framed as `<untrusted_data>` and told apart from instructions (`routines::extra_section`). A script
      (`no_agent`) is started and given nothing of it.
    - A webhook goes with its routine, and one whose routine is gone answers 410: it never falls back to starting a task.
    - A service on the internet needs a public https address, and only `/api/hooks/in/` of the app may be behind it.
  - **The page shows them only on a Bot, and only to read**: a ring around its face that fills up until the next one, "Price check
    in 2 h 40 min" on its card, and a line for each under the Bot that is open (`routines::due`, event `due`, `dueLine` and `DueRow`
    on the page). No page, form or button. What came of a run is a plain line in its chat (`routines::said`), and the tool's rows and
    cards there say "job" and "command".
  - **A project without a Bot** keeps its schedules running: a job's own chat and the alert say what came of it, and any chat
    can still change it with `cronjob`. The same goes for jobs of no project.

**Who answers** is picked in the project's panel: the user's Grok Bot itself (`Manager.there`), which is what it is once they
signed in to it, or any of their own AIs. Without a Grok Bot one of those is the project's Bot (`who_answers`: their usual one
when it is there, else the first that is). It has the same jobs and routines, and a routine may run on any AI and model. Never
put another AI in Grok Bot's place for speed: the user asked for Grok Bot.

**More than one.** A project has a first manager and may have more, each with a name, a part of the work, a chat, jobs and
settings of its own (`add_one`, `ui/src/manager/NewBot.tsx`: the + over the chats). Everything in `manager/mod.rs` that takes
a `project` takes a *seat*: the project's path for its first one, and path + U+001F + id for another. `folder(seat)` is the
path, `seat_id(seat)` what a bot is told. On the page it is `Manager.key`.

## Deleting a project

There is one way, **Delete**, and it takes everything: the folder, the chats (to Deleted, as a chat the user deletes), their
worktrees and the project's Bots. `agents::delete_project` does it on one computer, `project_delete.rs` on all of them.

- **It cannot fail for the project.** One that is on the list always leaves it. What became of the files is told in a sentence
  (`projects::Files`): a folder that is gone, moved or on a disk that is not there has nothing to throw away; one that holds
  the home folder, Fridae's own folders or another project stays (`trash_refusal_with`), and so does what a project that is a
  link leads to. One that is not on the list is gone already. `trash` in the request is from older pages and is ignored.
- **In this order**: its managers go quiet (`manager::leaving`: they would start the next job for each chat that is stopped),
  its chats and scripts are stopped, the worktrees go while their repository is still there, then the chats, the folder, the
  list, the Bots.
- **Where files go**: the system's trash. A Linux computer without `gio` or `kioclient`, or with one that refuses this disk,
  gets `trash.rs`: the freedesktop trash in the home folder, or for good when that is on another disk. What Fridae put there is
  noted in `private_dir()/trash.json` and goes for good after 7 days, only while its .trashinfo is word for word the same.
- **Several computers.** A sidebar row stands for the copies of one name on every computer (`copiesOf` in
  `ui/src/project/remove.ts`), so deleting only one left the row there. The question names each computer and its folder, all
  picked. The page asks its own app once (`POST /api/project-delete`, not for paired computers), which asks the others. One that
  does not answer waits in `private_dir()/project-deletes.json`, is asked again by the 20-second round, and is left out of
  the page's lists meanwhile (`leaving` in `/api/projects`). Should another project be in that folder by then, it is left alone.
- **An older app over there** knows `{action: "delete", trash: true}` alone, and refuses a missing folder, a computer without a
  trash and a chat that works. The first two are asked again without `trash`, the last waits. Its chats are deleted one by one.

## Bots

Agents that live with others and have a computer, a browser and the user's accounts of their own (`app-rs/src/bots/`,
`ui/src/settings/{bots.ts,BotSettings.tsx}`). That is Grok Bot: the bot, not the Grok *model*, which is an AI
and picked in a chat. ChatGPT dots. Any other bot that can open a link (Claude Duet and the like). And any command line agent on this computer
(below), which has no browser and no accounts.

- **Grok Bot is spoken to directly** (`bots/grok.rs`): the calls its own app makes, found by
  github.com/ScriptedAlchemy/grok-bot-cli and the fork by wrangler1024. The user signs in once in their browser (`begin`: a
  link, then `/auth/poll`; the key lasts 60 days, is renewed in its last week, and is kept in `private_dir()/grok.json`).
  Each project's Bot is a Grok Bot of its own (`ensure`: made, told what it is again when that changes, deleted by id). One
  connection brings what all of them say (`watch`; Connect's JSON frames), and what was missed is fetched after it opens
  (`catch_up`, `All.seen`). **It is no public interface**: a change on their side can break it, and the error is then shown.
  Measured on 27 December 2026: 3.5 to 5.7 s for an answer, about 8 s with jobs, against 46 s through the webhook.
- **A Bot has no turns as our AIs have.** It says one thing at once, works on in the background and says more later, and a
  second message takes over the first one's turn. So each message is shown when it comes, and a turn here ends with the
  settlement of its message, or a moment after that of another one.
- **What it wants done stands at the end of a message** (`orders`: a ```fridae block of JSON lines), so a job starts without
  another round of thinking. `carry_out` does it with the door's tools (`door::order`), for its own project and with the same
  limits, and tells it only what it asked to see or what failed. Every message to it ends with how its jobs and routines
  stand, so it never has to ask.
- **Any CLI can be a Bot** (`bots/cli.rs`, `ui/src/settings/CliBots.tsx`): one that speaks the Agent Client Protocol, which some
  fifty do. The list is the public one of its makers (`bots/shelf.rs`, cdn.agentclientprotocol.com), without those that are an
  AI here anyway; the user can also name a command of their own. An archive is checked against the list's sum and unpacked in
  the app's data folder (`bot-programs`), and the rest is started by `npx` or `uvx`. A newer version is looked for once a day,
  and taken only when it answers. A program that is disconnected has its files removed, not its own settings.
  - It is a `Service` with a `program`. In its projects it is given what one of the user's AIs gets there (`for_a_program`:
    folder, tools, instructions), and its session goes on after a restart (`cli-sessions.json`). One that leads is put in the
    mode that asks, and is refused what is not a lead's; one that works has a free hand. **That limit is only as good as the
    program**: one that never asks is held by its instructions alone.
  - Signing in: the program says how (`authMethods`). A page comes by `elicitation/create` (Muse Code), or is caught where the
    program would open a browser while the user is at another computer (`catch_pages`). Else it is a command for a terminal, or
    a key, which never leaves `bots.json`.
  - It never does what needs a browser or the user's accounts (`All::lead` skips it).
  - Tried on 29 December 2026: OpenCode as a lead and as a worker, with routines; goose, Qwen Code, Muse Code and VT Code up to
    their sign-in.
- **Who the user picks is the Bot** (`bots::answers`): a dot, another bot or a CLI answers in its projects itself, and none of
  the user's AIs in its place. Only a Grok Bot that is connected by its webhook helps one of them, since that way takes so long.
- **A dot is woken by an MCP Event** (`bots/events.rs`, developers.openai.com/plugins/build/mcp-events). The user adds fridae to
  ChatGPT as a custom MCP server, by a link with the key in it, and tells the dot to listen (`events/subscribe`: an address and a
  secret). An event only says that there is a message; its words are read with `fridae_inbox`. It is sent again when it did not
  surely arrive, and once more when the dot has not come to read after three minutes. A dot that does not listen is not ready.
  What it calls is checked where the connection is made (`Outside`), so no answer of a name server leads into the user's own
  network. Tried on 29 December 2026 with a stand-in that plays ChatGPT's side over the internet; not yet with a real dot.
- **Muse** (`bots/muse.rs`, `muse/`) is reached as a device of the user's own, by Meta's Muse Gadget SDK (`muse/README.md`). A
  program of its own (`muse/fridae_muse.py`, started by `uv`) keeps the one connection and wakes Muse when it sleeps; Fridae
  speaks to it in lines of JSON. The user has one Muse, so each Bot is a side chat of it (`Own.threads`), told once whose Bot it
  is there. Muse gets the door's tools as the device's commands (`door::commands`), and no shell and no files.
  - Pairing takes an SDK token of the user's and Bluetooth beside their phone, on this computer or a paired one (`pair_here`
    there, `pair` here), which only opens Bluetooth and hands over what the phone gave. The keys are in `private_dir()/muse`, on
    one computer only: they change every three hours, and an old one ends the pairing.
  - A connection that breaks in the middle of an answer is taken up again. Stopping a turn ends the waiting, not Muse's work:
    the kit has no way to stop it.
  - `muse/stand_in.py` plays Muse with the real handshake; `tests/test_muse.py` and `FRIDAE_MUSE_PROGRAM` (debug builds, one
    word a line) use it. Tried so on 29 December 2026, and the pairing with the kit's own stand-in for the phone. **Not yet
    tried**: a real phone, a real account, and Bluetooth on any system.
- **Another bot** is given a link that explains everything (`GET /bot/<key>`): MCP, plain HTTP calls and an OpenAPI description.
  It looks in by itself, or is woken by a webhook when it has one.
- **The webhook** (below) is the old way for Grok Bot, still there for a service that was connected by it and for one on a paired computer.
- **A service is connected once** (`Service`), in Settings, Computers & Tools, Bots, with a key of its own. What a kind of
  bot needs from the user is `kindOf` in `bots.ts`, and which can be connected `KINDS` in `bots/mod.rs`.
  Kept in `private_dir()/bots.json` (0600).
- **Every project has a Bot** (`manager::one_for_each`) on the service the user prefers, unless they switched that off, or on their own
  AI when there is none. When a service is disconnected its Bots go on that way too, with what was said.
- **A message says who it is for**, when a project's Bot answers there itself. `to` is the Bot's name and `brief` what it is there for. The user's main Bot
  there passes it on, and makes that Bot first when there is none; a bot that is alone (a dot) plays the part (`door::how`).
- **A Bot goes with its project** (or alone, `remove_one`). Nothing can delete a Grok Bot from here, so the user's main Bot is
  told to, by its name (`delete_bot`): only for one that was made there (`Bot::made`, which outlives `state`), never while a
  project has a Bot of that name. It is a `Task` of no chat, tried again for two weeks until it went out.
- **The webhook: nobody can call a bot and wait.** xAI documents no other way (26 December 2026). A message goes out to the webhook
  of one of the main Bot's routines, which answers 200 and nothing more, and the answer comes by `fridae_reply` with the
  message's turn: one without a known turn, or of another service, reaches nobody, and the same one twice counts once. One
  that was taken and never answered is in `fridae_inbox` again after half an hour.
- **The door** (`door.rs`, `127.0.0.1:47540`) is what the user's https address leads to. Three ways to the same tools: MCP with a
  bearer key (`/bot/mcp`), MCP with the key in the address (`/bot/<key>/mcp`), and plain HTTP (`/bot/<key>`). Never point such an address at the app's own port. It reads its requests itself: tiny_http sets aside as much
  memory as a request says it will send, which let a stranger without a key end the whole app.
- **What a bot may do**: Fridae's own tools (`FRIDAE`: chats, projects, settings, the theme, and `cronjob` for the projects it
  runs) unless the user switched that off for its service, and the jobs of the projects whose Bot lives there. Nothing that
  runs commands or code itself: not `project_scripts`, and `cronjob` there refuses `script`, `no_agent` and `verify_cmd`. What
  always needs the user's yes asks in the chat it is about. A chat it starts runs Full auto, so a key is worth the computer:
  32 random bytes, shown once, kept as a hash.
- **Any chat can hand its project's Bot work** with the tool `ask_bot`, shown only once one is connected. The answer is kept
  (`Task::reply`) until the chat has begun a turn with it. 5 things open and 20 in an hour for one chat: each run spends the
  user's plan. What a bot answers is quoted line by line (`quoted`): it read the web and other people's mail.

**Their faces** (`ui/src/ui/BotFace.tsx`, `botMotion.ts`) are all the same circle in the project's main colour
(`mainColor.ts`). `Life` is one face worked out from time alone, and tested so; one loop draws those in sight and sleeps
until the next blink. They are on the page all day, so they must cost next to nothing: thirty frames a second (more only while
they follow the pointer, hop or are glad), nothing written that did not change, and less looking round once the pointer has
been still for twenty seconds (`quiet`). Six of them on a page where nothing happened took a quarter of a core before that.

## The learning loop

Spec: `docs/superpowers/specs/2026-12-02-learning-loop-design.md`. What Fridae learns from the user's chats, checked
before it is kept, recorded so it can be undone. The user-facing summary is README's "Fridae learns with you".

**Settings** (guarded in `paths::GUARDED` like `rag_mode`, so no AI can change them): `learning` ("on" | "off"),
`learning_save` ("now" | "ask"), `learning_models` (`{ai: model}`, empty = that AI's smaller model), `skills_cleanup`,
`skills_merge` ("on" | "off") and `vault_mode`.

### Modules

Rust (`app-rs/src/`):

- `learning/mod.rs`: when a review is due. Per chat it counts the user's own messages (`from == "you"`) and tool
  steps since the last review (or since the chat's AI saved something itself); at 10 messages or 25 steps,
  `Agent::after_turn` starts the reviewer on a thread of its own. Helpers, experts and critics are never reviewed.
  `/learn` (`POST /api/learning/run`) makes a review due now; `/learn <folder or URL>` sends the chat's AI
  `text/learn_source.txt` instead.
- `learning/review.rs`: the reviewer. The chat's own AI, on its smaller model (or `learning_models`), reads the
  reviewed span with no tools, in a prompt of at most 24,000 characters, and answers with at most 5 JSON items (note,
  rule, profile line, skill patch). Timeout 120 s. The kept items go to `rbx learn apply` (or `propose` with "Ask me
  first") and a `learned` event goes on the chat for the Learned chip.
- `learning/validate.rs`: the app's checks 1 to 4. An item is kept only when its `because` quotes the user's own words
  from the reviewed messages, it is within the caps, the safety scan finds nothing, and (a skill patch) the skill was
  loaded in this chat, may be edited, and its `old` text occurs exactly once. A failure drops that item only. Checks
  5 and 6 (duplicates, near-copies, names, categories) run in Python, in `rbx learn apply`.
- `learning/scan.rs`: the safety scan (secrets, prompt injection, commands that send data out). It must agree with
  Python's `rbxlearn.scan`: both run `tests/data/scan_cases.json`.
- `chat_index.rs`: ranked past-chat search for the `chat_search` tool (`app_mcp/tools/chats.rs`) and ⌘K › Search every
  chat. One document per message, tool step or tool output (first 2,000 characters), plus the title counted twice.
  BM25 (k1 1.2, b 0.75); a chat scores its best document plus 0.3 of its second best; ties go to the newer chat. Each
  chat's words are cached in `work/chat-index/<id>.json`, keyed on the chat file's modified time and length, loaded
  by `warm()` at launch on its own thread, and checked again 5 s after a save (`note_saved`). `chats/deleted/` is
  never read.
- `skill_usage.rs`: skill usage and the cleanup. Owns `Knowledge/.fridae-learning/skills.json` (Python never writes
  it). `bump` (from `agents::note_loaded`) counts a load, written debounced. Only skills the reviewer or an AI made
  (their first `create` line in the ledger), and not pinned ones, are tidied: stale at 14 days unused, archived at 30
  (`rbx learn archive` moves the folder to `<Category>/Skills/.archive/<name>/`). The check runs every 10 minutes; a
  cleanup happens after 2 h with no turn running, at most every 7 days, and the first check only sets the clock.
- `vault_mode.rs`: switching between Fridae's vault and the user's own. To own: every shipped file still matching its
  recorded sha256 (`shipped.json`, `base.json`) moves into `Knowledge/.fridae-vault/removed-<date>/`, then that one
  folder goes to the Trash (`projects::to_trash`); a changed file stays as the user's. To Fridae's: `rbx skills sort`
  copies the shipped notes in again without writing over anything.
- `app_mcp/tools/ask.rs`: `ask_user`. One question (at most 300 characters, 2 to 4 options) as a `question` event on
  the chat; the AI is told to end its turn and the answer comes as the user's next message (`POST /api/chat/answer`).
  While a card is open another is refused with `One question at a time: wait for the answer to '<question>'.`
- `app_mcp/tools/secret.rs`: `request_secret`, a password, key or token from the user on a private card. It holds the call as
  an Allow card does (30 minutes, 170 seconds on Gemini) and answers with the path of a file, never the value. Refused to
  project Bots, bots at the door, helpers and `execute_code`. The same card again (its name, fields and site) gives the same
  file, unless `again`. Cursor cuts a call off at 60 seconds and Gemini at three minutes: the call then says that the card is
  still open, and the same ask waits for it again (`ASKED`).
- `app_mcp/secrets.rs`: those files. Each card has a folder with a random name under `chat-secrets/` beside the added accounts
  (0600 in 0700; the folder above is 0300, so it can't be listed), and `private_dir()/chat-secrets.json` lists them without a
  value. They go when the chat closes or a day later. They can't lie in `paths::app_secrets()`, which every AI is refused, so
  the random name is what keeps other AIs out: an AI with a shell has the user's own rights, and this is no wall against one
  that searches the whole computer. Values and folder names are blanked in everything a chat logs, streams or shows
  (`keys::redact_value`, `secrets::hide`; a plain word, a region or a short number only in its own chat and its helpers', a
  field marked `plain` nowhere). Half a value is not known for what it is, so nothing is split inside one: a reply that is
  still being written waits with what may be the start (`secrets::begun`), and whatever shortens a text for a chat first
  takes the values out (`secrets::clean`) and moves its cut (`secrets::cuts`). Keep to that in new code that shortens. What an AI's own program keeps of its session is out of reach: the
  AI is told to read the file only inside the command that needs it.

Python (`python/`):

- `rbxlearn.py` (`rbx learn …`): the change ledger, undo, the safety scan, About you and the pending queue. Every
  write to notes, house rules, About you and skills (an AI's `rbx_vault`/`rbx_skill` call, the reviewer, the cleanup
  or the user in Settings) is one ledger line. Subcommands: `history`, `undo`, `archive`, `restore`, `scan`, `profile`,
  `apply`, `propose`, `pending`, `decide`. Undo puts the earlier body back (or moves a made file to `.trash`) only
  while the file still holds what the change left.

UI (`ui/src/`):

- `chat/Learned.tsx`: the Learned chip under a reply, opening to the items with Undo / Redo.
- `chat/PastChats.tsx`: the "Searched past chats for …" row of a `chat_search` call: the chats found, the best with
  the messages around it, and Open chat at this message.
- `chat/Question.tsx`: the `ask_user` card (compact: `min(100%, 560px)`, a container query below 420px, folds to one
  36px line once answered). Only one card shows per chat (`chatStore` `frontCard`).
- `settings/AboutYou.tsx`: Settings › Knowledge › About you, with the 1,500-character gauge.
- `settings/History.tsx`: Change history (last 50, Show older changes, Open and Undo, "Fridae flagged this").
- `settings/Learning.tsx`: on/off, Save right away / Ask me first, the pending items with Save and Skip, reviewer
  model per AI.
- `settings/SkillsCleanup.tsx`: counts, unused and put-away skills, with Open, Keep and Restore.
- `settings/VaultChoice.tsx`: Which vault, Fridae's or my own.

### Files under `Knowledge/.fridae-learning/`

| File | Written by | What it holds |
|---|---|---|
| `ledger.jsonl` | `rbxlearn` only | One line per change: `{id, at, by, chat, kind, action, path, before, after, why, flag}`; `before`/`after` are sha256 of the body (null: no file). An undo is a line with `undoes`. Read by the app for Change history, the Usage Learning tile (`usage::learning_summary_in`) and `skill_usage` (`made_by`). |
| `blobs/<sha256>` | `rbxlearn` | The bodies the ledger names, content-addressed. Kept 90 days after the last ledger line naming them. |
| `pending/<id>.json` | `rbx learn propose` | With "Ask me first": items waiting for the user's Save or Skip. Expire after 30 days (an `expire` ledger line). |
| `skills.json` | `skill_usage.rs` only | Per skill: `{made_by, made_at, uses, last_used, state, pinned, archived_to}`. |
| `.lock` | `rbxlearn` | One ledger writer at a time. |

`Knowledge/About you.md` (1,500 characters, 200 a line) sits beside it and is written through `rbx learn profile`.

### Build and test

From the repo root (`.venv` is the project's virtualenv; on the owner's Mac it is `~/fridae studios/.venv`):

```sh
# Rust (from app-rs/)
cargo test --quiet
cargo clippy --quiet -- -A clippy::all -D clippy::disallowed_methods
cargo check --quiet --no-default-features
cargo test learning          # one module at a time: also chat_index, skill_usage, vault_mode, tools::ask

# Python (repo root)
.venv/bin/python -m unittest discover tests
.venv/bin/python -m unittest tests.test_learn_ledger tests.test_learn_apply tests.test_about_you \
  tests.test_learning_settings tests.test_skill_patch tests.test_skill_cleanup tests.test_vault_mode

# UI
cd ui && R="$(cd .. && pwd)"; PATH="$R/engine/renderer/node_modules/@esbuild/darwin-arm64/bin:$PATH" "$R/.venv/bin/python" build.py

# Mac app (does not install it), then the packaged tool server's proof
PATH="<esbuild bin>:$PATH" .venv/bin/python packaging/build_mac.py
.venv/bin/python tests/long_calls_proof.py "build-out/<app>/Contents/Resources/tools/fridae-cli" --mcp
```

Known flaky (pass alone): `app_mcp::access::tests::chat_miss_suggests_the_id` and one stop-timing test. Tests never
contact github.com, never run a real AI CLI, and never write to the real `~/Documents/Fridae Studios` (Python uses the
temp home from `tests/_paths.py`, Rust uses temp dirs).

## How agents find knowledge

Agents look things up rather than load whole guides (a live run once pulled 62 KB of guides in one call).
`rbx_vault` is the one lookup; its engine is `rbxvault.py`. It searches five **shelves**, and nothing is copied:
everything lives in one Obsidian vault, `vault/` (plain Markdown; `vault/Start Here.md` explains its layout).

| Shelf | What | Ranked by | Cache |
|---|---|---|---|
| `vault` | the Roblox guides (LihFolk's notes and Fridae's), `<home>/Knowledge/Roblox`, downloaded from the Fridae vault | note (BM25F over title, tags, TL;DR, headings, body, symptoms), as before | `work/cache/lihfolk-vault-index.json` |
| `guides` | every Markdown guide in `rbxkit_mcp.KIT_GUIDES`, plus each guide folder's `references/*.md` | section | `work/cache/knowledge-sections-index.json` |
| `team` | `vault/Fridae/Team/*.md`; a game's `.fridae/team/experts/` copies replace them | section | same (the game's copies are read on the fly) |
| `game` | the game's `PROJECT.md`, an older `.fridae/lessons.md`, and its notes (a Roblox game's `Knowledge/Roblox/Games/<Game>/`, any other project's `.fridae/notes/`), only when `RBXKIT_PROJECT` is set | section | never cached |
| `yours` | the user's notes for everything: their own notes in Knowledge's category folders, at any depth (not `Skills/`, not `Roblox/Games/`, not what the app copied in or the vault gave), with `House rules.md` and `studio-lessons.md` at its top; with or without a project | section | never cached |

A section is a `##` or `###` heading with its own text (`#` lines inside code fences do not count); the text before
the first heading is the `(opening)` section, and a file with no headings is one `(whole file)` section. A cache is
rebuilt when its list of files or any file's modification time or size changes (`roster.json` included), and
written whole (a temporary file, then a rename). Cold build on a Mac: about 0.3 s
for the guides and team sections, about 2.6 s for the vault (the same as before).

The tool:

- `search` (`query`, `shelf`: all|vault|guides|team|game|yours, default all; `k` or `count`, default 5, 3 for the vault
  alone, at most 8). On `all`, the best hit of each shelf that matches well comes first, then the rest by score.
  Results are labelled by shelf, with a 2-3 line snippet, the section's size, and the exact
  `read` arguments. `shelf: vault` answers exactly as the vault always did (with symptom lines).
- `read` (`title`, `heading` words, optional `shelf`) returns one section, at most 12 KB; a larger section returns
  its first part and lists its sub-headings. No heading lists the sections. `sections` (`title`) lists headings
  with sizes. `list` and `api` are unchanged.

The app no longer carries the Roblox guides: `rbxvault.KB` is `<home>/Knowledge/Roblox`, filled by the Knowledge
vault's Download. Until then a `search` over `all` or `vault` gives the other shelves' results and ends with
`rbxvault.NOT_DOWNLOADED` ("The Roblox guides are not downloaded yet: ask the user to press Download in Setup, Skills,
Knowledge vault."), which is how the Lead and every agent learn it; `list` and a `read` on the vault refuse with the
same sentence. The API snapshot `api` and the keyword search read (`roblox_api.json`, `api_overrides.json`) and
`roblox_facts_2026.json` are the code's own data and stay in the app, in `vault/Fridae/Data` (`rbxvault.API_DIR`).
Tests that need real guide notes call `tests.guides.use_guides()`: the checkout's `vault/Roblox` while it is there,
then the checkout's `Knowledge/Roblox`, then `FRIDAE_TEST_GUIDES`, or they are skipped.

`rbx_guide` stays for what must be read in full. A guide over 12 KB comes as its outline unless it is on
`ALWAYS_WHOLE` in `rbxkit_mcp.py` or the call passes `whole: true`; `outline: true` asks for the outline of any guide
(several topics in one call). An outline is the front-matter description, the opening (everything before the first
`##`, cut at about 1.5 KB), every rules section in full (a heading matching `RULES_HEADING`: rules, do not, don't,
never, must, always, checklist; plus the per-guide `ALWAYS_SECTIONS`; about 8 KB at most, the rest listed by name)
and the list of sections with sizes. `section` returns one section of one guide. rbx_guide also accepts the Claude
Code skill names (`GUIDE_ALIASES`, e.g. `roblox-ui-design` for `ui-design`).

Expert files (`vault/Fridae/Team/<id>.md`) and `routing.txt` say which guides are that job's rules, loaded whole
(`workflow` for everyone working in the place; `critic` for security, `game-bible` for the designer, `promo` for the
promo maker); the rest are asked for as outlines in one call, then searched and read by section.

**What is always whole, and why.** Rules an agent must always follow are never left to search. They live in:

- the system prompt texts, `app-rs/src/text/*.txt` and `routing.txt` (compiled into the app), which every agent of
  that kind gets every time;
- the always-whole guides: `workflow`, `studio`, `critic`, `producer`, `game-bible` (and any guide under 12 KB,
  which always comes whole anyway).

Everything else in the guides is craft knowledge that is fine to find by search. When you add a rule that must
always apply, put it in one of those places, never only in a large guide or a vault note.

**Adding a guide so it is found.** Guides are skills: add a folder `<name>/` holding `SKILL.md` to the `Skills/`
folder of its category in the vault (`vault/<Category>/Skills/`, found on the disk by `rbxskills.kit_roots` and
`skills.rs kit_roots`), and it is the guide `<name>` (`rbxkit_mcp.KIT_GUIDES` lists
the kit's skills and `GUIDE_FILES` the guides that are files; the roster and the guides shelf key on it, while a load
resolves the name in the library at call time, so a user's or project's skill of the same name is served instead; its
`name` is its folder's name, and old names are aliases in `GUIDE_ALIASES`). A guide named in `install.CORE_GUIDE_NAMES`
(wherever its category puts it) is also installed as a Claude Code skill by `install.py`. `rbx_skill load` and `rbx_guide` serve it the same way. Give
it the skill front matter (`name`, `description`, `examples`, `applies`, and `owner`/`core` where they apply; see
`rbxskills.meta`) with a `description`
(it is searched with every section of that guide), a `#` title, and `##`/`###` headings that say what each part is
for in plain words ("Saving player data", not "Notes"): headings weigh most in the ranking. Put long material in
`references/*.md` beside it; those are indexed too. Name it in `routing.txt` and in the expert files that need it.

**Measuring.** `.venv/bin/python tests/knowledge_bench.py` prints, for six fixed tasks and for both kinds of agent,
the characters taken in the old way (the whole guides the old routing.txt or expert file named) against the new
way, measured from the tools' own answers: an ordinary chat loads `workflow` whole, runs one search and reads the top
three sections; an expert loads its rule guides whole, asks for its other guides' outlines in one call, then does the
same search and reads. `tests/test_knowledge.py` checks that each task finds an expected guide in its top five.

**The user's notes** (`rbxnotes.py`). When the user steers an agent, the agent saves a note with `rbx_vault`
action `note` (`text` at most 1,500 characters, optional `title`, `scope` game|all, default game when the chat has a
project; `by` is `RBXKIT_AGENT_NAME`). Notes live with the user's data, never in the shipped vault: `<home>/Knowledge/`
for everything (`rbxpaths.knowledge_dir()`; `HOME_DIR` is the repo folder from source, `Documents/Fridae Studios` in
the app), filed in a category folder (the agent's `category`, checked by `rbxcategories.file_into`) and the section
of it that fits (`choose_section`), and for one game its own folder (a Roblox game's `Knowledge/Roblox/Games/<Game>/`,
any other project's `<game>/.fridae/notes/`), one Markdown file each with small front matter (title, when, scope, by,
kind).
`rule: true` appends one bullet (at most 240 characters) to that folder's `House rules.md` (at most 2,000 characters;
when full the agent must use `rule_edit`). `notes` lists, newest first; `forget` moves a note to `<notes>/.trash/`;
`rule_edit` (`old` fragment, `text` new wording or empty) changes one rule. Titles become safe file names (no
separators or Windows-reserved names, duplicates get " 2"); every write is atomic and stays inside those folders.
`rbx_stage lesson` goes through the same code (kind `lesson`). A lesson is what an agent learned, a note what the user
said: lessons are shown as `[lesson]` in search and never become house rules. Helpers (`RBXKIT_AGENT_ROLE` set) may
save notes and lessons for the game only; `scope: all`, `rule: true` and `rule_edit` are refused for them. House rules
writes hold `<notes>/.lock`; the 2,000 cap only stops a file growing (an overfull one can shrink); symlinked entries are
skipped and a notes folder that resolves elsewhere is refused; `forget` moves only an exact title. On shelf `all` a
personal note is promoted to the top group only when it shares two of the query's words, or half of them.

House rules are not left to search: `agents.rs` (`house_rules`, `house_rules_block`) appends both `House rules.md`
files, read fresh every turn, to every agent's system prompt (the Lead and experts too): the user's under "The user's
house rules (follow these)", the game's under "This game's house rules (from the game's folder)", each capped at
2,000 characters, with `HOUSE_RULES_LIMIT` (they never override the rules on spending, publishing, uploading,
deleting, access or shell permissions, nor skip asking) said before and after them. Claude Code gets the block every
turn; Gemini, ChatGPT and Cursor get standing instructions only when a chat's session starts (OpenCode gets them every turn, as Claude Code does), so a rule added mid-chat reaches
them from their next new chat. `system.txt` tells agents to search shelves `yours` and `game` before
design or build work, and to save a note at once when the user corrects them, rejects their work or steers them;
the Lead's texts say to save one for every Change in Review. Setup, General, Your notes shows the counts and opens the
folder (`GET /api/notes`, `POST /api/notes-open`, token-protected, known folders only). `docs/house-rules-example.md`
is an example the user can paste into their own House rules.

**The Knowledge map** (Overview's Knowledge switch; `knowledge_graph.rs`). `GET /api/knowledge-graph` is every note
on the shelves the Librarian reads, `{notes: [{id, title, group, category, section, sectionKind, kind, shelf, path}],
links: [[a, b], ...], categories: [...]}`, read from the folders' layout (the top folder is the category, `group`
too; the one below the section without its number, `Skills`, or a game's name under `Roblox/Games`; `sectionKind`
section | skills | game | top; `kind` note | skill, a skill being one point, its SKILL.md titled by its folder):
`<home>/Knowledge` first (a note at the same place as one in `vault/` counted once, the user's copy winning), the
app's `vault/` (only Fridae's own once Knowledge is made), the old `<home>/notes` until the move, and each plain
project's `.fridae/notes` (a category named for it). A skill's SKILL.md opens like a note. Links resolve by
file name whatever the case, without `|alias` or `#heading`; a link to no note is dropped and each pair kept once.
The answer is kept until a note's path, size or time of change differs. `GET /api/knowledge-note?path=` and
`POST /api/knowledge-open {path}` (open it in the program that opens Markdown) take only a `.md` file whose real
path is inside one of those folders: never a path with `..`, never through a link that leads out.

## The code map

Every project on this computer has a map of its code, which every chat asks before it searches or opens files
(`rbx_codemap`), and which Overview > Chats draws around the project. It is built by Graphify (THIRD_PARTY.md) from the
code alone: no AI, no tokens, about two seconds for a game of 40 scripts.

- **Where it lives** (`codemap.rs`): `<app data>/codemap/<FNV-1a of the project's path>/` beside the knowledge index's
  folder, never in the project; agents' file tools may not write it (`paths::app_protected`). `shadow/` is the copy of
  the project's code and notes Graphify reads (the art, promo, store_art, work, node_modules, Packages, build and dot
  folders left out; 3,000 files and 512 KB a file at most), `out/` is Graphify's own (`graph.json`, `GRAPH_REPORT.md`,
  its cache and manifest), `files.json` the slim map Overview draws (the 140 best-connected files, the remotes and the
  ties between them, `[a, b, weight, "uses" | "remote"]`), `state.json` when it was built and how big it is, or why it
  failed.
- **When it is built**: as a chat starts (`mcp_servers_with`, which also hands the tools the folder as
  `FRIDAE_CODEMAP`), after each turn (`turn_over_at` / `turn_over`; not again within 20 s), and when Overview asks for
  one that is missing or over ten minutes old (`GET /api/codemap?path=` -> `{state, building, files, links,
  total_files}`, or `{none: true}` for a folder not on this computer). One build runs at a time across the app; a
  project asked for while its build runs gets one more build after it. Each is `rbx codemap build --project P --out D`
  with `PYTHONHASHSEED=0` (the same groups from the same code), in its own process group, recorded with `procs`,
  ended after five minutes (`state.json` then says `timed_out`, and Overview tries that folder again only after six
  hours). A poll while a project's build waits or runs asks for nothing more. Builds into one map folder take turns
  (`build.lock`, `rbxcodemap._Lock`): a chat's tool building a missing map while the app builds it waits, then only
  brings it up to date. Graphify updates only the files whose copy changed (`sync.json` keeps each file's size
  and time; `CLEANER` in `rbxcodemap.py` makes every copy again when the Luau pass changes).
- **Graphify, quietly** (`rbxcodemap.run_graphify`): its own command line run in the tools' process, with
  `GRAPHIFY_OUT` set before it is first imported, `GRAPHIFY_BACKEND=none`, no AI keys in the environment, its query
  log, tips, update notes and skill refresher off (`GRAPHIFY_NO_AUTO_REFRESH`), one worker. Never its `install`, never
  its hooks: nothing is written to `~/.claude` or any AI's settings.
- **Luau** (`clean_luau`): Graphify reads Luau with its plain Lua reader, which stops at Luau's syntax (33 of Skip
  Stone Lake's 38 scripts were read only in part). The copy is made readable first, every line kept on its line:
  type annotations, `type`/`export type` declarations, generics, `::` casts and `@native` blanked; `+=` and the rest
  become `= 0 +` (the shape a reader needs, not the value); `continue` becomes `break`; an if-expression's
  `then`/`elseif`/`else` become `and`/`or`; backtick strings become plain ones; `1_000` and `0b101` plain numbers. A
  file whose line count would change is kept as it was. Left alone: a variable called `continue`, plain Lua's `goto`
  and `::label::`, and the `if`..`else` statements of a function written inside an if-expression; `>=` straight after
  a generic (`Array<number>= {}`) closes it.
- **Roblox links** (`roblox_links`): each Luau file's place in the game comes from the Rojo project file
  (`*.project.json`'s `$path`s) or, without one, from service folders (`src/ReplicatedStorage/...`; `init` files are
  their folder, `.server`/`.client` dropped). Each file's locals are followed (`game:GetService`, `script`, `.Parent`,
  `.Name`, `:WaitForChild`, `:FindFirstChild`, `["Name"]`, `require(...)`; `PlayerGui` is `StarterGui`), so
  `require(...)` names a module file (`requires` ties; a path the reader cannot place from the start is matched by its
  end when only one file fits). A remote is a name some script reaches by name (`Remotes.Throw`,
  `:WaitForChild("Throw")`, `remote("RemoteEvent", "Throw")`); `:FireServer`, `:FireClient`, `:FireAllClients`,
  `:InvokeServer`, `:InvokeClient` fire it, `.OnServerEvent`, `.OnClientEvent`, `.OnServerInvoke`, `.OnClientInvoke`
  answer it; a variable's own name counts only when it matches a remote's (`trickResultRemote` -> `TrickResult`). They
  go into `graph.json` as `_origin: "fridae"` ties (`requires`, `fires`, `handled_by`) and `<name> (remote)` nodes,
  replaced at each build; Graphify's own imports of a thing called `waitforchild` are dropped. Skip Stone Lake: all
  107 requires placed, 19 remotes.
- **The tool** (`rbxkit_mcp.t_codemap`): `query` (question), `explain`, `path` (name, to), `affected` (name) and
  `report` run Graphify's own commands on `graph.json` through `rbx codemap ask` (a separate process, so nothing it
  prints reaches the protocol channel); a map not built yet is built first. Both instruction texts say to ask it before
  searching or opening files.
- **Overview** (`overview/graph.ts`): each project's files and remotes as small dim points (`code`), tied where one
  uses another, each separate cluster hanging from the project by its best-connected file; 80 files at most a
  project. A code point pushes the others lightly (`MASS`) but is pulled to the middle like any node, and a project
  and its code lean together (`groupK`), so each project's code stays a small cloud of its own. A project is never
  made heavier for its code: when only some projects had maps, a heavier mapped project pushed the rest away harder
  than they pushed back, was held in by only its own light pull, and ended far off at the edge. A file's name shows on hover; the project's own
  hover names its chats, not its files. Maps are fetched for every project at once when Overview opens, again a minute
  later (every 4 s while one is building).
- **Not measured yet**: whether the map saves tokens. Graphify's own benchmark is about answers found (82% against
  71% on a 1M-line repository), not tokens. Tests: `python -m unittest tests.test_codemap`, `cargo test codemap`.

## Knowledge's categories

Everything the agents know and the user keeps is one tree, `<home>/Knowledge/` (`rbxcategories.py`, `categories.rs`):

```
Knowledge/
  Roblox/                 <NN Section>/ (the notes), Skills/<skill>/, Games/<Game>/ (one game's notes), CREDITS.md
  UI and UX/ ...          each category: its sections, its notes, Skills/<skill>/
  House rules.md          the house rules for everything
  .fridae-vault/          hidden record: shipped.json (what the app copied in, with its version), base.json (the
                          vault's), games.json (which folder is which game's), sorted.json (the move's runs)
```

The folders are the truth: a note's category is its top folder, its section the folder below (`Skills` and
`Games/<Game>` count as sections). The built-in categories, the chooser's name table and keywords and the vague names
that are refused are `vault/Fridae/Data/categories.json`. **Filing** (`rbxcategories.file_into`, used by every writer:
notes, `rbx_skill save`, the import of other tools' skills, the vault's newcomers): the agent's `category` when it
passes `resolve` (trimmed and made safe; a near-duplicate of one there is, same words in any case or order, singular
or plural, `&` or `and`, or a close spelling, becomes that one; "Other", "Misc", "Notes", "Stuff", "General" and the
like, or more than 4 words, are refused); else the chooser (`choose`: the name table, then the keywords), Other the
last resort. A new category gets its folder (and `Skills/` for a skill); the answer says where and whether it was
new. The tools' descriptions and the catalog's line list the categories there are (`categories_line`,
`rbxkit_mcp._category_hint`), so a new one is offered to the next chat; the map shows it on its next load.

**A Roblox game's notes** are `Knowledge/Roblox/Games/<Game>/` (`rbxcategories.game_dir`, `categories::game_dir`):
the folder is the game's name made safe, with its project folder's name added when another game has it, and is linked
to the project's path in `games.json` (keyed as `projects.rs same` compares paths), so a renamed project keeps its
folder. Only that game's chats see them (shelf `game`, its house rules, Setup's count and Open folder); the `yours`
shelf and the vault shelf leave `Roblox/Games/` out. Whether a project is a Roblox one is `projects.rs is_game` (the
kind the user set, else how its folder looks), the same in Python (`is_roblox`). Any other project keeps
`<project>/.fridae/notes`.

**The move** (`rbxsort.py`, `rbx skills sort --backup <app data folder>`, run by `skills::sort_at_start` on its own
thread when the app starts, before the skill index is warmed): the old `<home>/skills/<skill>`, `<home>/notes` and
each Roblox game's `.fridae/notes` are copied to `<app data folder>/backups/knowledge-move-<stamp>/` first (never in
Documents), then moved into their categories (House rules merged into Knowledge's, the trash and upkeep reports into
hidden folders, the library's decisions rewritten to the new paths, a README.txt left in each game's old folder).
Nothing is ever written over: a clash keeps both (`<name>-2`, `<title> 2`) and is reported. Once, the app's shipped
notes of every category but Fridae (not `_tools`, `_data`; Roblox's `LICENSE.md` as `CREDITS.md`) and its skills that
are not `owner: app` are copied in where nothing is yet (a user's skill of the same name supersedes it) and recorded
in `shipped.json`, so the folders match the map; those copies are never overwritten. House rules are merged by
adding every line Knowledge's lacks under "## From the old notes folder" (`rbxsort.merged_rules`).

Robustness: one move at a time (an exclusive `flock` on `<app data>/knowledge-move.lock`; a second app copy gets
`{ran: false, busy: true}`), with the library's and the notes' own `.lock` files held throughout (touched every 2 s).
Those lock files hold `<pid> <random token> boot=<seconds> start=<process start>` (`rbxpaths.take_lock` / `wait_lock`;
`boot_time`, `proc_start`); a lock is removed only by the holder whose token is in it (`free_lock`). One is stale at
once when its process has stopped, the computer has restarted since (another `boot`) or its pid now belongs to another
process (another `start`); one whose own process still runs is never taken over however old it looks (a laptop that
slept); one whose process cannot be told apart (an older lock without `start`) goes once it has not been touched for 5
minutes (`LOCK_UNREFRESHED`), and one without a pid ages out. Every change is
written to `<app data>/knowledge-move.journal` before it is made (old contents of rewritten or removed files in
`knowledge-move.aside/`, put back by copy-then-rename); a move cut short is put back from it at the next start
(`rbxsort.recover`), then made again. Backups are never deleted by `recover` or after a failure: a successful move
writes `done.json` into its backup, and only those are pruned (`prune_backups`: beyond the newest 3 and older than 30
days). One item that fails (a skill, a note, a game's file, a shipped file) is put back on the spot and left where it
was, reported in `left` and recorded in `sorted.json` (`{path: {reason, at}}`); it is tried again at every start, with
a backup of just the items being retried. `GET /api/skills` returns them as `left` (`categories::left`) and Setup's
Skills area lists them with their paths. Copies go to a hidden `.fridae-move-part-<name>` and are renamed into place; a
move to another volume is copy, check file by file, rename into place, then the source renamed aside to
`.fridae-move-gone-<name>` and deleted. Once the copy is checked and journaled it is the truth: putting a move back
returns the copy to the source, and a "gone" original is used only when the copy is not there. Something at the source
again when a move is put back (writers use the old folders until the move is made) is compared with the copy
(`_listing`): the copy goes only when they are the same, otherwise it is kept beside it under a free name ("House rules
2.md", "skill-2") and reported in `clashes` as `kind: "put back"`. A linked skill (a link
whose target has a `SKILL.md`) is moved as the link itself (`_Journal.relink`: the same target linked at the new
place, then the old link removed, never followed; the journal's `link` op puts it back as a link), though the library's index still skips links as before. What the move leaves on
purpose (dot-folders such as `.obsidian/`, folders and links without a skill) is never counted as waiting, and an old
folder is removed only when nothing of the user's is in it (a link counts). `sort_at_start` gives it up to 6 hours,
not the usual CLI limit. Until `sorted.json` exists, `rbxskills.user_dir`, `rbxnotes.home_notes`,
`categories::all_notes`, `rbxnotes.game_notes` and `categories::project_notes` read the old `<home>/skills`,
`<home>/notes` and each game's `.fridae/notes` while they are there. Its answer's `message` ("Sorted 56
skills and 15 notes into 9 categories.") is logged and kept in the setting `knowledge_sorted` until Setup's Skills
area has shown it once (`GET /api/skills` `sorted`, `POST {action: "sorted_seen"}`).

## Skills for every AI

A skill is a folder with a `SKILL.md` (front matter: `name`, `description`, `examples`, `applies` game/plain/both,
`owner`, `source`, `licence`, `supersedes`...; then the instructions) and any files it uses. Every agent on every AI
(Claude, Gemini, Cursor, OpenCode, Codex), game or plain project, reaches the same skills through one tool server.
Claude Code still loads its own skills by itself; the others load none (Fridae turns off OpenCode's Claude Code
compatibility and denies its own `skill` tool).

**One library** (`rbxskills.library`), one skill per id (its folder name), a later root taking an earlier one's id:
1. the app's own skills (`owner: app`; nothing can take their names, replace or merge them) and the skills it ships
   (the other guides): `vault/<Category>/Skills/<skill>/SKILL.md`, every category's (`rbxskills.kit_roots`);
2. the user's library: Knowledge's category folders, `<home>/Knowledge/<Category>/Skills/<skill>` (the old flat
   `<home>/skills/<skill>` is moved there once, `rbxsort`); the vault's skills sit in the same folders, told apart by
   the vault's base record;
3. the project's `.agents/skills`, then `.claude/skills` (for that project only).

`rbx_skill` (every AI): `search` (the index service's `skills` shelf, one entry per skill: name, description,
examples; keyword search when the service is off), `list`, `load` (SKILL.md with `${CLAUDE_SKILL_DIR}` and, for an
imported plugin skill, `${CLAUDE_PLUGIN_ROOT}` filled in from its `.fridae-source.json`, its folder and files; only
the app's own guides open with the Roblox Studio `PREFACE`, every other skill with `rbxskills.load_head`'s neutral
name, origin, base directory and files), `read` (one file inside the skill's folder). `rbx_guide` is an alias of
`load`. `rbx_vault` hits point at skills ("load with rbx_skill").

**Import, never a second library** (`import_external`, run by `index` and the CLI's `catalog` at most once a minute,
under `<library>/.lock`; the app's catalog call on a turn passes `--no-import`, so a turn never waits on an import). The sources are only ever read: Claude Code's `~/.claude/skills` and enabled plugins
(`installed_plugins.json`), what the Claude apps synced for every account (`~/.claude/plugins/synced/...`,
`~/.claude/skills/synced/...`), `~/.agents/skills`, `~/.codex/skills`, `~/.cursor/skills`,
`~/.config/opencode/skill(s)`, `~/.gemini/skills`. Each skill is copied into the user's library once, with its link in
`<skill>/.fridae-source.json`. A plugin's skill takes its bare name (`superpowers:brainstorming` is `brainstorming`).
An unedited copy follows its source (the dot-files, `.venv`, `__pycache__` and `node_modules` the user added, which
the copy's hash leaves out, are moved into the refreshed copy); an edited one is never overwritten (the source's new
version waits beside it as `<name> (update)`, a decision). An imported copy's own front matter never pins it, hides
another skill or makes it Fridae's: `core` and `supersedes` count only as Fridae wrote them (the link's `patch`), and
its owner is never `shipped` or `app`. Byte-identical copies and the copies `install.py` put in `~/.claude/skills` (its
`.fridae-installed.json`, or an old copy under a Claude install name at similar() 0.9 or more) link to the existing
skill with no decision. The seven Claude-desktop-only skills (`APP_ONLY`) are never imported or listed. On this Mac
the first import added 56 skills and opened 8 decisions in 1.3 s.

**Overlaps become decisions.** A newcomer whose `similar()` to a library skill is at least `OVERLAP` waits in
`<library>/.incoming` and opens a decision (`<library>/.decisions.json`). `similar()` is the larger of the names'
likeness (same name 1.0, else the share of name words) and the keyword cosine (IDF over the library) of the two
summaries. It does not ask the index service: `/query` scores are fused ranks (at most 2/61 with RRF k=60), never a
likeness. `OVERLAP = 0.60`, from the real import: the true overlaps scored 1.0 (the six roblox-dev plugin guides
against the shipped ones) and 0.71 / 0.68 (writing-skills against skill-creator, runpodctl against runpod-mcp); the
closest pairs that are not duplicates scored 0.546 (ux-validate, insight-synthesizer), 0.533, 0.532
(subagent-driven-development, executing-plans) and many 0.50s that share one of two name words (design-review and
design). 0.55 sat 0.004 above the first of those.
- Setup › Skills shows one decision at a time: each side's name, owner, source, licence, description and a scripts
  cue first, then Keep / Replace / Merge / Keep both, and Accept all recommendations for a first-run pile. The loser
  goes to `<library>/.replaced/` (never deleted) with `supersedes` on the winner; a losing note goes to the notes
  `.trash`. Nothing puts one back from the card yet (phase 2): move it back by hand. A merge keeps the Fridae fields
  of the skill in use (`applies`, `examples`, `core`, `source`, `licence`, `owner`, `supersedes`) that the merged text
  lacks.
- `decide` moves or writes only folders inside the user's library (the app's own skills are only read): one another
  copy of the app wrote (its own kit's path) is refused for replace and merge ("check them again"). A decision whose
  waiting folder was removed by hand is closed ("gone") by the next `pending`; keep and keep both close it too.
- A cheap model writes a recommendation (keep, replace or merge, a why, and for a merge the merged SKILL.md;
  `skills::advise_open`): the OpenCode plan's models, else Claude's cheapest (haiku) when Claude is the default AI.
  Both texts are masked and framed as material, not instructions. The recommendation carries a hash of both sides;
  a merge is refused once either side changed since ("check them again").

**Pinned core plus suggestions.** Every agent's instructions carry a `## Skills` part (`rbx skills catalog --kind`,
`skills::catalog`, kept until a watched folder changes or for ten minutes; `--no-import`): one line per pinned skill that fits the
project's kind (`rbxskills.CORE`: brainstorming, systematic-debugging, test-driven-development,
verification-before-completion, writing-plans, ui-ux-pro-max; for games also workflow, playtest, ui-design,
game-bible, game-design, critic; or `core: true`), then "Other skills: search with rbx_skill..." and, for Claude, "When
a Fridae skill (rbx_skill) and a Claude Code skill cover the same thing, use the Fridae one." Claude's leaves out the
unchanged imports of skills Claude Code lists itself. Measured (tokens by the Light model's tokenizer):

| AI | before (fb64721: every skill) | after, game | after, plain |
|---|---|---|---|
| Claude | 1,198 tokens (4,577 chars) | 398 (1,556) | 116 (460) |
| Gemini, Cursor, OpenCode, Codex | 3,210 tokens (12,821 chars) | 713 (2,867) | 431 (1,772) |

For each message of the user's, `skills::suggest_for` adds at most three more as one line on the turn text sent to the
AI (never the stored message, never on a resend, a carry-on or a wake message): `[Skills that may fit: a (why), b
(why)]`, the why being the message's own words the skill holds. It never waits: the index (`rbx skills index --json`)
is cached and made behind (`skills::warm`: started when the server starts and when a chat is made, reopened or given a
project); a message that finds none goes without.
- The gate: fewer than 3 content words (no stopwords; no word of two letters or less except ui, ux, 2d, 3d, ai, db,
  qa, ci) gets nothing, so "looks good, run it" never gets a suggestion.
- The index service (`POST /suggest`, 300 ms): skills ranked by the dense cosine of the message against each skill's
  summary, nothing else. Kept: cosine >= `SUGGEST_MIN` and within `SUGGEST_REL` of the best.
- Without the service, the keywords in Rust: the IDF-weighted share of the message's words a skill holds, from at
  least `KEYWORD_WORDS` held words, >= `KEYWORD_MIN` and within `KEYWORD_REL` of the best. Light stems (one stem for
  shape/shapes/shaping/shaped) on both sides.
- Pinned skills, skills loaded in the chat (an `rbx_skill load` or `rbx_guide` call that did not fail) and, for
  Claude, Claude Code's own are dropped before the best three are taken.

Thresholds, chosen 2026-11-24 with `tests/skills_bench.py` on 40 messages (34 asking for skill-shaped work, 6 short
follow-ups) over this Mac's 114-skill library. The aim was the lowest floor with under one off-target suggestion in
three turns and no follow-up suggested. Off-target is by the cases' labels, which are strict (new-system for "build
the round based pvp mode", or finishing-a-development-branch for "go over this PR before I merge", count as wrong).

| path | thresholds | hit (top 3) | shown a turn | off-target a turn | follow-ups | per message |
|---|---|---|---|---|---|---|
| dense, Light (bge-small-en-v1.5) | min 0.60, rel 0.02 | 23/34 | 1.44 | 0.71 | 0/6 | about 4 ms |
| dense, Light, before (Task 6) | min 0.60, rel 0.04 | 23/34 | 1.74 | 0.91 | 0/6 | |
| keyword | min 0.30, rel 0.10, 3 words | 7/34 | 0.47 | 0.26 | 0/6 | 0.25 ms |
| keyword, before | min 0.35, rel 0.04, 2 words | 4/34 | 0.26 | 0.15 | 1/6 | |

- Dense: no floor meets the aim with useful hits (0.67 does, at 9/34); precision hardly moves with the floor (about
  half the shown skills are wanted at every floor), so the floor only trades how many show. 0.59 lets a follow-up
  through. Narrowing the band from 0.04 to 0.02 cut off-target by a fifth for the same hits, so that is the trade-off
  kept. Heavy (Ollama's mxbai-embed-large) is **unmeasured**: Ollama is never installed where the bench runs, so it
  uses Light's values (`skills::THRESHOLDS`).
- Keyword: two held words let "fix that typo in the header" through at every useful floor; three held words and a
  0.30 floor meet the aim. It is a fallback for when the service is off: 7/34.
- 3 of the 34 want only pinned skills (already in the instructions), so 31 is the most suggestions can hit.
- Misses come mostly from thin descriptions (systematic-debugging never mentions browsers or buttons; skill-creator
  never says "checklist"): richer examples in phase 2's starter library are the lever.

**Notes upkeep** (`rbxupkeep`): near-duplicate and contradicting notes in the user's own notes become decisions in the
same store (`rbx upkeep --decisions`), with the same recommender and cards. It runs once a week while the app is open
and idle (`skills::upkeep_watch`) and from Setup › Skills ("Check notes now"); at most 20 note decisions are open at a
time. Keep, replace and merge move notes to the notes `.trash`, never delete them.

**Known limits.**
- Recommendations come only from the OpenCode plan or, when Claude is the default AI, Claude's cheapest model. With a
  Gemini, Cursor or Codex default and no OpenCode plan, a decision shows both sides with no recommendation.
- Heavy's suggestion thresholds are Light's, unmeasured (above).
- The index is made behind from launch (`skills::warm`), which takes a few seconds (longer when the first import of
  the day runs); a message sent before it is ready goes without suggestions.
- A decision card has no "Put back" yet, and shows neither each side's last change nor how often each was loaded
  (phase 2).

**The quick check:** `.venv/bin/python tests/skills_bench.py --models <folder holding BAAI/bge-small-en-v1.5>`
(about 10 seconds, plus a Rust test build the first time). It imports this Mac's skills into a scratch library
(reading the real folders only), ranks with the real `Engine.suggest` and runs the Rust half
(`skills::tests::skills_bench`, ignored by default) so both paths are the shipped code. Cases:
`tests/skills_bench_cases.json`.

Tests: `python3 -m unittest tests.test_skills tests.test_upkeep tests.test_rag_engine tests.test_rag_serve`;
`cargo test skills::`.

**The Fridae vault: getting and sharing skills.** The vault is a public GitHub repository, `aprilfridae/fridae-vault` (`paths::VAULT_REPO`), that holds skills people
made and the maintainer reviewed. Nothing in it reaches a computer until the person presses Download or Check for
updates, and nothing leaves a computer until its owner turns sharing on. The repo is **not made yet**: the maintainer
makes it from their own Fridae (Create the vault repo, below) after the branch is merged. Until then the vault's
calls say plainly that there is no release.

**The repository.** `Skills/<skill>/...` (one folder per skill, with a `SKILL.md` and sometimes scripts), `Roblox/`
(the Roblox guides from LihFolk Vault V2, with his `Roblox/LICENSE.md`), `manifest.json` (written by each
release), `README.md`, `Skills/README.md`, `LICENSE.md` and `CONTRIBUTING.md`. `LICENSE.md` credits everything in
`Roblox/` by reference to `Roblox/LICENSE.md` (LihFolk Vault V2, (c) 2026 LihFolk, CC BY 4.0; no per-note split, and
that licence still applies to all of `Roblox/`), gives the skills their own terms (text CC BY 4.0 by its address,
credited to the people each skill's front matter names), and holds the full MIT text for the skills'
scripts (the long Creative Commons legal code was not typed in from memory; the maintainer may paste the official text
later). `Skills/README.md` is not a skill (a skill's file has three path parts) and is never in a manifest.
The manifest is `{format: 1, release, made, files: [{path, sha256, size}]}`. A release is a GitHub release named
`vault-YYYY.MM.DD` (then `.2`, `.3`) at the commit that holds that manifest, and the manifest's `release` is that tag.

**Getting skills and guides** (Setup › Skills › Knowledge vault; `vault_sync.rs`; no sign-in needed). Download (before
the first one) and Pull newest read the latest release, fetch the manifest and only the files whose hash changed, and check each against the manifest
(path rules, at most 20,000 files, 8 MiB each, 256 MiB in all, `release` equal to the tag). The files go to a staging
folder in the app's own folder. Only when every one is right is the folder handed to `rbx skills vault-apply`
(`rbxvaultsync.apply`); anything wrong or cut off removes the staging folder and changes nothing ("This vault update
looked wrong, so nothing was changed."). Staging is kept complete: a file that did not change is copied in from the
user's file or the base copy when its bytes match the manifest, and fetched only otherwise. The app checks quietly a
minute after launch and then once a day while it is open, and it only downloads. The path rule (`check_path`, the same
cases in Python and Rust, and the inbox's too) is: everything in Knowledge but top-level files (`House rules.md`),
dot-folders and `Roblox/_tools/`, `Roblox/_data/` (the code's data); under `Skills/`, inside a skill's folder; no
leading slash, and each
part a name every system can hold: not empty or dot-started, at most 255 bytes, no `:` or `<>"|?*\`, no control
character, no trailing dot or space or leading space, and none of Windows' device names (`CON`, `PRN`, `AUX`, `NUL`,
`CONIN$`, `CONOUT$`, `COM0`-`COM9`, `LPT0`-`LPT9`, also with `¹²³`) in any case, with or without an extension. Before
each staged file is written, its place is checked to be inside the staging folder, and a release's name must start
with `vault-`. The limits bind Python as well as Rust.

**The update rules.** Every travelling file lands in `<Knowledge>` at its path (`Skills/`, `Roblox/`, other topic
folders). `<Knowledge>/.fridae-vault/` holds the record: `base.json` (`release`, `files`: the hash of each file as last
installed, `deleted`, `declined`, `renamed`, `waiting`, `patch`, `clashes`), `base/<path>` (a copy of each file as
installed, for three-way merges), `incoming/<skill>/` (a new skill waiting for a decision), `clash/<path>` (the vault's
copy of each unit waiting for the user's choice) and `removed/<release>/` (what an update took out; never deleted).
A skill folder is one unit, decided whole; a guide or any other file is its own unit. Per file, comparing the base
copy, the user's file and the new file:
- no base record and no file of the user's: added. A different file of the user's already there: a clash.
- the user's file already equals the new one: only recorded (so a first Download onto guides already there asks
  nothing for the identical ones, and a cut-off pull finishes without asking).
- the user's file is unchanged since the base: replaced. Changed by the user but not upstream: the edit stands.
- changed on both sides: a three-way text merge when it is clean ("merged" in the report); otherwise a clash. The merge
  is Fridae's own (`rbxmerge.merge3`), so no git is needed; changes that touch the same or neighbouring lines are a
  clash, never conflict marks. Pictures and models (`rbxmerge.is_binary`) are never combined.
- a file the user deleted is remembered and never brought back; a file the vault dropped is moved to
  `removed/<release>/` only if the user never changed it.
A clash never touches the user's file or that unit's base record, and nothing is saved beside the user's file: the
vault's copy waits in `clash/` and `base.json`'s `clashes` (`{unit: {release, kind: file | binary | skill, paths,
made}}`) until the user chooses. If any file of a skill clashes, nothing of that skill is written and its whole folder
waits. Each later Pull plans a waiting unit again: it is applied and closed when it no longer clashes, its copy is
refreshed when it still does, and it is set aside in `removed/<release>/` and closed when the vault dropped it. One
file Fridae cannot write (open elsewhere, a path too long) is listed in `errors`, is not recorded, and is tried again
next time; the rest go on. The base record is saved after each skill folder, every 50 other files and at the end.
Every file is written to a temporary file and renamed (retried for 2 s while Windows says "Access is denied"). A
symlink at `Knowledge/<top folder>`, below `Knowledge/Skills` or in the record is refused (the
`Knowledge` folder itself may be one). A vault skill is known in the library by its folder's name, whatever its front
matter's `name` says, so it can never take the place of one of Fridae's skills or of another vault skill. One update
runs at a time under a lock on the vault's record; the user's library is locked after it, never before. A vault skill
kept under another name (Keep both) keeps merging: the new upstream `SKILL.md` gets the local name before it is
compared, and its base copy holds those bytes.

**Clashes** (`rbxvaultsync.clashes`, `decide_clash`; `rbx skills vault-clashes`, `vault-clash --unit --choice`). Each
waiting unit is listed with its name, both sides' size and date, how many lines each side changed against the version
both started from (none for a same-name newcomer or a picture or model), and a short view of both changes (unified
diffs, or both texts when there is no common version; at most 300 lines a side). A skill is decided as a whole folder,
a guide or other file on its own. **Keep the vault's** moves every file of the user's that is not the vault's (for a
skill, every file in its folder, extra ones included) to `.fridae-vault/replaced/<YYYYMMDD-HHMMSS>/<path>` (never
deleted) and writes and records the vault's, so a skill folder ends up exactly the vault's. Before anything moves, the
clash's entry gains `keeping` (that folder's name) and the record is saved, so a Keep the vault's cut off part way is
finished by the next Pull newest (before anything else, from the waiting copy) or by pressing it again, and never read
as the user deleting the file; Keep mine on such a unit puts the user's files back from that folder. **Keep mine** leaves the
user's files and records the vault's version as the base: the same release never asks again, and later vault changes
to that file combine instead of asking each release. Both remove the waiting copy and the entry under the vault's lock;
a unit that is no longer waiting says "That choice is not waiting any more."

**The page** (`ui/index.html`, Setup › Skills). The Knowledge vault block has one button, Download before the first
one and Pull newest after, and says until then that the Roblox guides are not on this computer and searches have none.
The report is one line (new skills and guides, what was updated, "Updated 3 guides you had edited.", "1 clash waits for
your choice below."), and "Show them" lists each combined file with Reveal. Each waiting clash (`GET
/api/vault/clashes`) is a card after the decision cards in Needs your decision, counted with them and never touched by
Accept all recommendations: the kind (guide, skill or file) and its age, Yours and The vault's with size, date and
Reveal, the lines each side changed in plain words (pictures and models only by name, size and date), Show both, and
Keep the vault's / Keep mine (`POST /api/vault/clash` by unit). The first 20 cards show, then "Show all N". Share your
knowledge lists guides and vault skills beside library skills, each with its kind, and a batch is sent with what is
left out named by unit. Submissions show a card per guide beside the skill cards (New guide or Changes a guide in the
vault, Show the change, and Add, asked first, Edit then add, Reject, each sent by unit). The painters (`vtPaint`,
`vtClashPaint`, `shBatchPaint`, `sbInboxPaint`) only paint, so made-up data shows as it would.

**Newcomers and vault decisions** (`rbxvaultnew.py`). A skill that is new to this computer (no base record, no local
folder) is looked at before it is installed. One named like Fridae's own is declined for good. The user's own earlier
share coming back from the vault is installed and the user's copy set aside. One whose text says what a library skill's
says already is skipped (not remembered, so it is looked at again next release). One whose `similar()` to a library
skill is at least `OVERLAP` waits in `incoming/<skill>/` and opens a decision (`from: vault`) in Setup › Skills.
Anything else is installed. The choices are the same four as in phase 1. Keep: the waiting copy goes to `removed/` and
the name is declined. Replace: the waiting copy moves in; a skill of the user's goes to `.replaced/`, one of the
vault's own goes to `removed/`, and Fridae's own skills cannot be replaced. Merge: the merged text becomes a new skill
of the user's, so updates never touch it, and the vault copy is removed and declined. Keep both: it joins as
`<name>-community` (or the next free name). A newer release while a decision is open swaps the waiting copy for it.

**What may be shared, and why** (`rbxshare.shareable`). Only a skill the user made, and only when it passes every test:
- It is not an import (an imported skill is credited to where it came from) and is not named like one of Fridae's.
- It has no licence of its own other than CC BY 4.0 / MIT (text is shared under CC BY 4.0, scripts under MIT).
- Its files are text, no links, at most 40 files, 200 KB a file and 1 MB a skill.
- It is not a near copy (the keyword cosine of the two `SKILL.md` bodies, `COPY_MIN` 0.85) of any skill Fridae can see:
  Fridae's, the vault's, the user's imports or another candidate. It was not already sent with the same folder hash.
`ready` skills can be sent, `held` ones say why, `sent` ones name their pull request. The sender's `owner`, `core` and
`supersedes` are dropped when a skill is packed (those pins are the sender's own, not the vault's). A skill edited after
it was sent is `ready` again.

Of Knowledge (`rbxshare.knowledge_changes`, under `knowledge` in `rbx skills shareable`): every guide or note (a file
outside `Skills/` that travels: never `House rules.md`, a dot-folder or `Roblox/_tools/`, `_data/`) that the base record
does not know (`new`) or whose bytes differ from what the vault gave; and every folder of `Knowledge/Skills` with a file
changed or new, as one unit under its vault name (`Skills/<upstream>`, undoing a rename). Held, with the reason shown:
a picture or model ("Pictures and models cannot be shared yet."), a note over 200 KB, a skill over 40 files or 1 MB,
and anything with a clash still waiting ("Decide the vault's change to it first, above."). `rbx skills pack-knowledge
--out <dir> <unit...>` writes a note byte for byte at its path and a skill at `Skills/<upstream>/` with only its
`name` set back to the vault's (the vault keeps its credit; the inbox adds the sender's). What was sent is recorded in
`<Knowledge>/.fridae-vault/shared.json` (`{unit: [{hash, pr, at}]}`, `rbx skills mark-shared --unit <u> --hash <h> --pr
<url>`); a later edit makes it `ready` again. Nobody's own Knowledge is left out, the maintainer's included: her
changes reach the vault through her own inbox like anyone's.

**Masking.** Every file is masked by `compact::mask_for_sharing` before the user sees it and before it is sent: keys and
tokens, email addresses (`[email]`), the home folder (`~`; on Windows whatever the capitals and with either slash) and
the login name as a word of its own, three letters or more (`[user]`). The credit line keeps the sender's GitHub name
(the licence needs it, and it is in the title, commit and branch anyway). A script where something was hidden is held
until the user has read it ("Fridae hid something in a script; check it in Setup › Skills before it is sent."), and
what is sent is exactly the masked bytes the user was shown.

**Sharing** (`share.rs`; Setup › Skills › Share your knowledge). The setting `share_skills` is `off`, `review` or `auto`
(missing counts as off). It is a guarded setting, so an agent's edit cannot turn it on, and no tool of the MCP server
reaches any route here. Turning it on asks for a yes to CC BY 4.0 (text) and MIT (scripts), and GitHub must be
connected. Share runs `rbx skills pack` into the app's `outbox` (at most 20 skills; a batch nobody sends is removed
after 7 days), masks it and shows the batch, scripts first. Send makes the user's fork (once), a branch
`skills-<login>-<date>-<hour and minute>-<4 random hex>`, one commit `Skills from <login>: a, b` holding those exact
bytes, and a pull request titled `Skills from <login>: a, b, c +2 more` whose body has one line for each skill (its
description, with `scripts: yes` when it has some). Then `mark-shared` writes `.fridae-shared.json` into each skill.
Under Send automatically a batch goes at most once a day. The vault's pull request, release and repo links on these
pages are buttons that open the system browser through `POST /api/github/open` (`what: "pr"` with its number,
`"release"` with its tag, `"vault"`): the app builds the address from `VAULT_REPO`, and the page never gives one.

A batch holds skills and guides: at most 20 units in all, the user's library skills first, then what of Knowledge is
ready (`knowledge` in `rbx skills shareable`, packed by `rbx skills pack-knowledge` into the batch's `knowledge/`
folder). Each item on the page has `unit` and `kind` (`skill`, `vault skill`, `guide`), and every file is masked the
same way, guides included. `batch.json` records `{unit, kind, name, folder | path, hash, new}`. Send commits library
skills at `Skills/<folder>/`, the vault's skills at `Skills/<vault name>/` and guides at their path; then library skills
are marked with `mark-shared <name>` and the rest with `mark-shared --unit`. The title and the commit message are
`Skills from`, `Guides from` or `Skills and guides from <login>: a, b, c +N more`; a guide's body line is
"- **<title>** (`<path>`): new guide" (or "changed guide"), and a batch that changes the vault's skills or guides says
"I made these changes" in place of "I made these skills". A vault skill named like a library skill in the same batch
waits for the next one (both would land at `Skills/<name>`). `status` adds `knowledge: {ready, held, sent}`.

The maintainer shares like anyone, from the same page. When the signed-in login owns the vault repo, `ensure_fork`
gives the vault repo itself (no fork, no merge-upstream): the branch is made there and her pull request arrives in her
own inbox, where she adds it like any other. Nothing reaches `main` but through Add.

**The pull request's shape.** `Skills/<skill>/...` files, one folder for each skill, and guides or notes at their own
paths (each a unit of one file). The inbox lists any other file as not part of a skill and reads nothing of it.

**The maintainer's inbox** (`vault_inbox.rs`; Setup › Skills › Submissions, shown only when the signed-in GitHub name
has push access to the vault repo; kept for 10 minutes). It lists the open pull requests (at most 50), each skill in
them with its files (at most 300 files, 200 KB a file and 8 MiB a request: past 8 MiB nothing more is fetched and the
rest say "Not shown: this submission is too big to read in full."; a file GitHub gives back that is not whole is an
error, never an empty file; scripts first, headed "Runs on everyone's computer: read it"), a comparison with the vault's
own skills (a mirror of `main`; never with the maintainer's own library) and a recommendation an AI writes in the
background. Everything in a pull request is a stranger's text: each path is checked before it becomes a path on disk
(the download's path rule above), text is shown as text, and nothing a submission says is followed as an instruction. A
request that cannot be read shows its own sentence and never hides the others. Each skill gets **Add**, **Edit then
add** or **Reject**. Add asks first, with a card that says what it will do, like Create and Publish. Add commits that
skill's files to the vault's `main` (with `name` set to the skill's folder, `owner: community`, `credit`, `licence`,
`source` and `updated`, and no `core` or `supersedes`), and it removes only what the submission removed, never files the
submitter left as they were. Reject records the decision; its reason (optional) goes in the closing comment, which
anyone can read, and the card says so. On a request's last undecided skill, Add, Edit then add and Reject each say that
the pull request will be thanked and closed. Decisions are remembered by request, skill and head commit, so a request
that changed asks again. When every skill in a request is decided, Fridae thanks the sender in a comment and closes it.

Guides and notes arrive beside skills: every file of a request outside `Skills/` that travels is a unit of its own (by
its path), listed under `notes` with its text, whether the vault has it, and its change against the vault's file
(`rbx skills compare --new <file> --against <mirror file>`, line endings aside). A model or picture is listed by name
("Not shown: the file is not text."). Units are decided one at a time by `unit` (`Skills/<name>` for a skill, the path
for a note), and `decided.json` is keyed by unit. Add on a note commits only that file, deleting nothing ("Add <title>
from <author> (#<n>)", or "Change ..." when the vault has it). A note the card says was not shown (a model, bytes that
are not text, over 200 KB, or past the submission's budget) is never added: Add says "This file was not shown to you,
so Fridae cannot add it.", as Add on a skill with an unshown file does; it can still be rejected. Edit
then add commits the maintainer's text (at most 200 KB); only text can be edited. A change to a skill the vault already
has keeps that skill's `owner` and `source`, and its `credit` gains the sender's login unless it is already there; a new
skill gets the first-time credit above. The thank-you names skills by name and notes by title.

**Create the vault repo** (the maintainer's click and confirm; only for the account that owns `aprilfridae`, and only
when the repo does not exist). It makes the public repo with the four text files above and the Roblox guides, in one
commit ("Add the licence, the readmes and the Roblox guides"). The guides come from `vault/Roblox` of the copy it runs
in, minus `_tools/` and `_data/` (the code's data), dot-entries and links (`vault_inbox::guide_files`); only a copy run
from source has them, and they are read before anything is asked of GitHub, so an installed app answers "This copy of
Fridae has no Roblox guides to upload. Run Fridae from its source folder to create the vault." and makes nothing. The
commit is built by `vault_git::commit_tree`: trees of at most 200 entries chained on one another, text inline and
only binaries (rigs, models) as blobs, so about 1,350 guides take about 7 tree calls. Nothing else ever makes the repo.
**The real repo is not made yet and the first release is not published**: both are the user's presses in their own
Fridae, after the branch is merged with their word.

**Publish vault release** (the maintainer's click and confirm, each time). It reads `main` and checks every skill: a
`SKILL.md`, an `owner` of `community` or `shipped`, a `licence`, a `source`, no `core: true`, a `name` equal to its
folder's ("<name>: name differs from its folder"), no two names alike in any capitals, and the manifest limits above. If
something is wrong it lists the problems and publishes nothing. Otherwise it writes `manifest.json` to `main` (and
refuses if `main` moved meanwhile) and makes the release, with notes of the skills new, changed and removed since the
last one, then one line counting the guides per file ("Guides: 2 new, 1 changed.", only the parts that are not zero).
The manifest carries every file that travels, guides included; only paths under `Skills/` are checked as skills, and
when nothing travels it says "The vault has nothing to publish yet.".

**Config keys** (`<home>/config.json`): `vault_release` (the release last downloaded), `vault_checked_at` and
`vault_last` (the last check and its report), `share_skills` (`off`, `review`, `auto`; guarded), `share_agreed_at`,
`share_agreed_scope` (2 once the user agreed under wording that names guides and changes to the vault's skills; an
agreement without it covers only their library skills, so guides and vault skills are held with "Waiting for your yes
..." and never packed or sent, by hand or automatically, until they press their sharing choice again under the licence
line), `share_last_sent` (the automatic send's clock) and `share_held`. Nothing of Knowledge is listed, packed or sent
before the first Download (no base record). The vault's record is
`<Knowledge>/.fridae-vault/base.json`; the app's own `fridae-vault/` folder holds `staging/`, `outbox/`, `inbox/` and
`main/` (the mirror).

**The CLI and routes.** `rbx skills`: `vault-apply --staged <folder> --manifest <file>` (what Download runs),
`shareable` (the ready, held and sent lists as JSON), `pack <skill...> --out <folder> --login <name>`, `mark-shared
<skill> --hash <h> --pr <url>`, `compare --new <folder> --against <folder>`, and `decide`, which now settles vault
decisions too. Routes (the page's own; none is an agent's): `GET /api/vault/status` (download and sharing together,
with `role`), `GET /api/vault/share`, `GET /api/vault/inbox`; `POST /api/vault/download`, `check`, `share_mode`,
`prepare`, `send`, `reveal`, `clash`, `create_repo` and `publish` (both need `confirm: true`), `inbox` and
`inbox_decide`. `GET /api/vault/clashes` gives `{ok, clashes}`, the cards waiting (`vault-clashes`). `POST
/api/vault/clash {unit, choice}` is a card's Keep the vault's (`"vault"`) or Keep mine (`"mine"`) for that unit (a
skill's is `Skills/<name>`); while a download or Pull newest runs it answers `busy`. `POST /api/vault/reveal {path,
which}` shows anything in Knowledge a report or card names (a file's path or a skill's unit): `which: "mine"` (the
default) the user's file, or its folder when the file is gone; `which: "vault"` the vault's copy waiting under
`.fridae-vault/clash/`. Never through a link, never outside Knowledge, never `House rules.md` or a dot-folder. The
daily check does not fetch again a file whose clash is waiting on the same release; when another file of that release
is needed, the waiting one is staged from its clash copy.

**Known limits** (the vault).
- The user's own notes are not in the vault yet (stage B); skills and the Roblox guides are.
- Edited imports cannot be shared.
- The count of waiting clashes shows in Needs your decision, not on Setup's Skills button.
- A declined vault skill cannot be taken back from the page yet (its name stays in `declined` in `base.json`).
- Contributors' GitHub sign-in asks for `repo`, more than sharing needs (`public_repo`), because Connect GitHub also
  makes private repos.
- A Windows junction below `Knowledge/Skills` is not seen as a link.
- Skills whose names differ only in capitals (`Tidy`, `tidy`) can collide on Windows and macOS.

**Tests:** `python3 -m unittest tests.test_vaultsync tests.test_share tests.test_skills tests.test_upkeep`;
`cargo test --manifest-path app-rs/Cargo.toml` (add `vault_sync::`, `vault_git::`, `share::` or `vault_inbox::` for one
part). No test contacts github.com or installs anything: GitHub is a local stand-in. On a Windows computer without
the symlink privilege, five tests in `tests.test_vaultsync` (links) and one (a file made unreadable with `chmod`) fail.

## Remote control: other computers

Settings, Other computers, "Let my other computers connect" lets the user's other computers run chats on this one;
the machine chip left of the AI chip picks which computer a new chat runs on. The plan and the reasons are in
`docs/superpowers/plans/2026-11-26-remote-control.md`; the page's side is under Front end (`ui/src/remote/`).

- `app-rs/src/remote_common.rs`: this computer's identity, the pairing proof (PBKDF2), `dir()` (remote control's own
  folder in the private app-data folder, never under the work folder) and `write_private` (its files, whole, and on a
  Mac readable only by the user).
- `remote_host.rs` (the computer others connect to): a TLS listener on 47530 (or the next free port up to 47539), the
  "who is there" answer on UDP 47529, one-time pairing codes, the paired devices (`devices.json`, only each token's
  hash). A paired computer's request is handed to `server.rs` as the page's own request.
- `remote_client.rs` (the computer that connects): the saved computers (`machines.json`), finding them by broadcast,
  pairing, and passing the page's `/m/<machine>/...` calls on over a connection pinned to the certificate seen at
  pairing.

It was built for Windows first ("Windows is the target" in the plan), with the Windows pieces behind `cfg(windows)`.
macOS and Linux now have their own for each (Linux takes the Mac's Unix pieces: the sealed token file, OpenSSL
TLS from PKCS#8); anything else answers "Only on Windows, Mac and Linux." (`remote_common::NOT_HERE`).

| | Windows | Mac | Linux |
|---|---|---|---|
| The host's key | CNG key store, never exportable | `host-key.pem` (RSA, PKCS#8), mode 0600, beside `host-cert.der` | as the Mac |
| Its certificate | `CertCreateSelfSignCertificate` | `/usr/bin/openssl req -x509` (the system's own LibreSSL), in a private folder of its own | as the Mac (the distribution's OpenSSL) |
| The host's TLS | Schannel | Secure Transport through native-tls, handed the key and certificate as PKCS#12 (`Identity::from_pkcs12`; `cert::pkcs12` makes it with `/usr/bin/openssl pkcs12 -export`, 3DES, a random password passed in the environment), read in once a run. The user's keychains are never touched | OpenSSL through native-tls, `Identity::from_pkcs8` (no keychain on Linux) |
| The client's TLS | native-tls (Schannel) | native-tls (Secure Transport) | native-tls (OpenSSL) |
| Tokens in `machines.json` | DPAPI for the user | sealed with `token-key` (32 random bytes, 0600, beside it): HMAC-SHA256 as a counter-mode stream and an HMAC-SHA256 tag (`remote_client::sealed`) | as the Mac |
| Each network's broadcast address | `GetAdaptersAddresses` | `getifaddrs` | `getifaddrs` |
| Waiting for a socket | `WSAPoll` | `poll` | `poll` |

Why files and not the Mac keychain: the app is signed ad hoc (no Apple Developer ID), so every update is a new
program to macOS and a keychain item would make it ask for access again. ECDSA keys are not used: Secure
Transport's `from_pkcs8` reads only RSA. The private folder is made 0700.

Why PKCS#12 and not `from_pkcs8` (fixed 2026-11-30): native-tls 0.2's `from_pkcs8` puts the key in a keychain of its
own named "identity", with a random password and the Mac's default settings, so it locks when the Mac sleeps (and
after 5 minutes idle). The next connection needs the key, and macOS asked the user "Fridae wants to use the 'identity'
keychain" for a password nobody knows, after every sleep. `from_pkcs12` imports into native-tls's one shared
`tmp.keychain`, made with locking turned off. Each certificate is read in once a run (a second import of the same key
into that keychain could clash), so turning remote control off and on hands back the same identity.

A refused request (401, 403) has its small body read before the answer: a connection closed with bytes unread is
reset, and on a Mac the reset can arrive before the answer (the end-to-end test caught it).

On a Mac the user is asked twice the first time, by macOS itself: to let Fridae accept incoming connections (only
when the Mac's firewall is on) and to let it find devices on the local network (macOS 15 and later; the Info.plist's
`NSLocalNetworkUsageDescription` is the line shown). Settings says where to look if those were refused.

### One list of chats, and switching the computer a chat runs on

The user's computers act as one: each window lists every chat of every paired computer, and the machine chip in a
started chat only changes which computer the chat runs on. Nothing else about the chat changes.

**Pairing once is enough.** Pairing is one-way underneath (the computer that typed the code can reach the other).
So right after pairing (`/api/remote/pair`) this computer turns its own network access on
(`remote_host::on_for_pairing`). Then, at every 20-second check, it offers each paired computer that is there a token
for its own host (`remote_client::offer_back`, `POST /remote/offer` with the paired token). The other computer saves
it as a computer it paired with, at the address the offer came from (`remote_client::take_offer`). The offer's id comes
from the token it was sent with, never from its body. A computer is offered once: `Pairing::give` refuses one that is
a device here already, and an offer that wasn't taken is withdrawn, to be made again at the next check.

**One project per name in the sidebar** (`ui/src/sidebar/model.ts`). Projects with the same name on several
computers are one row (this computer's copy first). Its chats are listed together in the order they were started
(`bornAt` of the bare id), each from another computer with a small label of the computer (`.s-where`). The chats with
no project of every computer are one No project box.

**The sidebar's boxes** (`projects::detected_box`, `ui/src/sidebar/model.ts`). Projects are listed under Games,
Programs and Websites. The computer a project lives on works out its `box` each time it is listed: a Roblox project
(its kind) or a Godot, Unity or Unreal one is a game; a folder with `index.html`, a web framework's config or a
`package.json` naming a web framework at its top is a website; anything else is a program. "Move to" in a project's
menu saves the user's choice (`box` on the saved project, `POST /api/project` action `box`), which wins; it never
changes the project's kind. A computer on an older version sends no box: the page goes by its kind. Each project folds
on its own (several may be open, as T3 Code's project folders); folded, it still lists the chat in front. The boxes
fold too, and the projects are dragged into an order of the user's (6px before a drag starts, so a press still lands).
Folding and order are kept per computer in local storage (`project-open`, `box-shut`, `project-order`).

**Switching** (`ui/src/remote/move.ts`, `POST /api/chat-move` in `agents.rs`, `POST /api/project-copy` in
`project_copy.rs`):
1. While the chat works it is held (`hold`, `State::moving`). The reply finishes and nothing queued is sent. When the
   page sees its `done` the switch goes, and what the user typed meanwhile goes with it. The chip shows
   "Desktop → This PC" and the row says what is happening; picking where it is takes a waiting switch back.
2. `copy`, run by the window's own app, which asks both computers. The project's files go to the other computer's
   project of the same name (any case), made in its usual projects folder if it has none. Only files that differ
   (size or SHA-256) go, in pieces of at most 12 MB a call (`PIECE`), each written beside its place and put in place
   once whole. The computer it comes from wins: a file that differs is replaced, and nothing is deleted. Folders that
   are downloaded or built again (`node_modules`, `.venv`, Rust's `target`, ...) stay behind. The git history goes, but
   never over the other computer's own `.git/config`. Only a project on that computer's list is read or written, and
   never outside its folder.
3. `out` gives the chat as it goes (with its id). `in` opens it on the other computer under the same id (a new one
   only if that id is taken there), with every event but the old project's, its copy of the project, and a hand-over
   of the chat so far for the AI's next message. The AI is the same if it is set up there, else that computer's
   default, and only then does one line say so.
4. `away` closes it where it was and moves its file to `chats/moved` (kept, out of the lists).

Nothing is put away until the other computer has it: a failure leaves the chat where it was (or, if only `away`
fails, two copies and a note to delete one, never none). An expert's chat and a Lead with helpers stay put
(`cannot_move`).

- **Made sturdier (2026-11-30), after reading how cloudroom's Teleport (Apache-2.0) does it; ideas only, our own
  code and wording:**
  - *Checked first:* `check` on the computer it goes to (`move_check`) says which AI would carry it on, whether that
    one is installed or known to be signed out, and whether there is room for another open chat. Nothing is held or
    copied unless it can carry on there. (An older Fridae answers "Unknown action." and is moved as before.)
  - *Held for the whole move:* every move holds the chat first, idle or not, under an id of the move's own (`move`),
    for `MOVE_LEASE` (5 minutes), renewed each minute while the files copy. While it holds, a message sent from any
    window is kept for the move (`ask` queues it), not run on the computer it leaves; a hold the page stopped renewing
    lapses by itself. `out` and `away` go only for the move that holds it (`this_move`).
  - *Replay-safe:* `in` asked again for the same move (an answer lost on the way) gives the chat it already made
    (`MOVED_IN`), never a second one; the page asks once more when an answer is lost.
  - *Summary on a move:* the summary written ahead goes along (its `upto` counted in the events kept there) and the
    chat is handed over with `hand_over`, as on a switch of AI: a long chat goes with that summary, or has one written
    at its next message, not cut to its newest part.
  - *Waiting messages keep how they were to go:* model and effort (same AI only), Full auto, Studio, autopilot and
    overnight (`moved_queue`); the app's own wakes and carry-ons stay behind.
  - *The AI is told* (`move_note`, only it sees it, with its next message): where the chat came from, where the
    project is now, that servers, background commands, installed programs and attachments stayed, how many of this
    computer's files the copy replaced, and to look at the project (`git status`) before carrying on.
  - *The copy is safe on the receiving side* (`project_copy.rs`): each file, once whole, is checked against the
    SHA-256 the sender listed (a file changed while it was read is refused, never left torn) and saved to the disk
    before it goes in place; a file it replaces is first kept in Fridae's own `work/moved-aside/<project>/<copy>/`
    (never in the project, where git would see it); two names one letter-case apart are refused when the receiving
    computer can't keep both (a Mac's or Windows' folders).
- **Native carry (2026-11-30, `carry.rs`): the AI keeps its own conversation.** `out` adds `native`: the
  conversation's files as the AI keeps them (base64, at most `carry::MOST`, 32 MB, and the whole answer under
  `MOVE_MOST`, 60 MB: else the hand-over alone). `in` keeps them beside the chat (`work/chats/carried/<id>/`, noted as
  `carry` in the chat's file, so a restart before the next message keeps them) when the same AI carries it on. At the
  chat's next message, once `turn_account` has picked the account it runs on, `carry_in` puts them in that AI's
  store, for that account and the folder the AI works in here (`carry_folder`), and sets the chat's session: the AI
  gets the short `move_note`, not the chat as text. The hand-over waits in `carry_fallback` until the AI takes the
  conversation up (`got_session`); should it not (Claude Code's "No conversation found", Cursor or OpenCode no longer
  having it, or a first turn that ends before the AI said it had it), `carry_lost` puts the hand-over back and the
  chat says to send the message again. Only ever adds: a file already in the AI's folder is used only when it is the
  very same copy; one that differs is left as it is, and the chat goes on with the hand-over. Per AI:
  - *Claude Code (measured, 2.1.319):* `<config>/projects/<cwd>/<id>.jsonl` and its side folder `<id>/`, byte for
    byte. The folder's name is the working folder's real path with every UTF-16 unit but `A-Z a-z 0-9` as `-`; one
    over 200 is cut there plus `-` and a base-36 hash (Claude Code's own function, read in the program and checked in
    node against a real 207-character folder on the Mac). The account's config: the user's own (`users_claude`) or
    the added one's (`prepare_of`).
  - *OpenCode (read in the program, 2.3.2):* the app's own server's `GET /api/experimental/session/<id>/export` and
    `POST /api/experimental/session/import` (with `location.directory`, 409 when it has that id: resumed only when
    its messages are the same). Not run end to end.
  - *Codex (assumed, not installed on the Mac):* the rollout under `sessions/YYYY/MM/DD/`, its first line
    (`session_meta`) given the folder here; workspace roots mapped (`moved_roots`, after cloudroom's Windows/POSIX
    mapping); `dynamic_tools` dropped. A fork (`history_base`) is not carried.
  - *Cursor (folder hash measured: MD5 of the workspace path, `~/.cursor/chats`):* the app's store's
    `chats/<md5>/<id>/` or `acp-sessions/<id>/`, `store.db` whole with its `-wal` (taken while the chat is idle),
    `meta.json` given the new workspace. Whether Cursor resumes a moved store is not tested live.
  - *Antigravity:* not carried. Its conversation is a SQLite file with the workspace inside a protobuf, which the app
    can't rewrite without a SQLite library; it goes over as the hand-over, as before.
- **What still differs:** Files attached to messages stay in the first computer's attachments folder. `.git` still
  travels file by file (its replaced files are kept aside like any other). The move is driven by the page, so a
  window closed mid-move leaves the chat where it was once its hold lapses. A conversation that went on on both
  computers (moved back after the copy here grew) is not merged: the hand-over goes. Next from cloudroom's design:
  Antigravity's conversation and Codex's fork parents, git history as a bundle, the move run by the app itself with
  byte progress and Cancel, and attachments.
- **Tests:** `cargo test --manifest-path app-rs/Cargo.toml project_copy`, `... move` (the hold, a repeated step, the
  summary, the waiting messages, the note, the check), `... a_moved_chat`,
  `... remote_e2e_pairing_once` (over real TLS), and r105–r120 in `tests/remote-page/remote.js` (`mock.py` answers
  `/api/chat-move` and the `copy` as the app does).

**Tests:** `cargo test --manifest-path app-rs/Cargo.toml remote` (50 tests: the host, the client and both end to
end over real TLS on 127.0.0.1, run on Windows and on a Mac; Linux runs the parts that need no TLS) and
`sh tests/remote-page/run.sh` for the page (Windows paths: it needs Playwright and the stand-in `mock.py`). No test
broadcasts, listens beyond 127.0.0.1 or touches the user's own remote folder.

**Pairing without a code (2026-11-30).** Pressing Pair beside a found computer asks it to let this one in
(`remote_client::ask_to_pair` → the host's `POST /remote/ask`). The host lets the first computer in at once only when
it runs headless and nothing is paired yet (`remote_host::set_headless`); otherwise the request waits (`Pairing::ask`,
at most `MOST_ASKS`, for `ASK_LIFE` = 2 minutes) for Allow or Don't allow: on the host's own page (`status.remote_asks`,
the card at the top, `remote/Pair.tsx` `Asks`), or on any computer already paired with it, which reads
`/m/<host>/api/remote/asks` and answers `/m/<host>/api/remote/answer` (the two `/api/remote` paths a paired device is
let through to, `kept_from_devices`: a headless host has no page of its own). The asker polls
`/remote/ask/wait` with a key only it has; the token is handed over once. Only an address on a home network may ask
(`home_network`: private, link-local, 100.64/10, loopback, IPv6 unique-local and link-local). The certificate the
computer showed when found (or first answered with, typed in by address) is pinned from then on, as with a code. The
code stays for an older Fridae and for a computer that needs pairing again ("identity changed").

It pairs **one way only**: the asker can reach the host, never the reverse (no `on_for_pairing`, no `offer_back`).
With no code, nothing proves the computer that said yes is the one the user meant (any computer on the network could
answer), so it is never handed a way back in. Pair with a code, or ask from the other side, for both ways. A
computer's id is public (its hello says it), so an id alone takes nothing over: asking with an id already paired is
refused (`ALREADY`, "use a code instead"); a waiting request is not replaced or cancelled by the same id from another
address, nor an answered one by anyone (`ASKING_ALREADY`); answered requests are kept 2 × `ASK_LIFE` so the asker can
still collect its token. One address may keep at most `MOST_ASKS_FROM_ONE` = 2 waiting. The headless "first to ask is
let in" holds only for an IPv4 peer on one of the host's own networks (`on_my_network` via
`remote_client::same_network`): not the host itself, not 100.64/10 (a tunnel), not IPv6, not anything that arrives
through a port forward or container bridge from elsewhere; those wait for an answer like on a desktop. Names are kept
clean (`shown_name`: no control characters or terminal escapes, 80 letters) before they are shown or printed. The
app stops waiting after the request's life plus 15 seconds ("Nobody answered … in time").

## Linux and headless

Linux builds both ways from one code base. `cargo build` (feature `window`, on by default) is the desktop app: tao,
wry on WebKitGTK 4.1, arboard. `cargo build --no-default-features` has no window code and links no GTK or WebKit
(`ldd` shows OpenSSL and libc only): every launch runs `headless::run`. The desktop build runs headless too with
`--headless`.

- `headless.rs`: one copy per user (`fridae.lock`, `flock`, in `paths::private_dir`: the desktop app takes it too, so
  a desktop and a headless copy never share one user's files). The file stays after a stop on purpose: the lock is the
  `flock`, which ends with the process, so a leftover file blocks nothing (removing it would race a starting copy).
  SIGTERM, SIGINT and SIGHUP are blocked on every thread and waited for with `sigwait`, then `agents::shut_down` ends
  the AIs as quitting does. The banner says the computer's name, its addresses (container bridges left out:
  `remote_client::container_bridge`) and how to pair. `--pair` asks the running copy for a code through two files in
  the remote control folder; `--unpair-all` (stopped only) forgets every paired computer.
- The computer's name (`remote_common::computer_name`): COMPUTERNAME on Windows, `scutil --get ComputerName` on a Mac,
  else the host name without its domain. HOSTNAME is a shell's variable, not set for a program started by systemd,
  Docker or Finder.
- Not on Linux: Roblox Studio and its plugin (Studio has no Linux version; they say so).
- **A second Gemini account on Linux** (2026-11-30, `accounts::home`): as on Windows, an added account's agy keeps
  its sign-in in a file in the account's own home (`AGY_CLI_FORCE_FILE_TOKEN_STORAGE=1`,
  `<home>/.gemini/antigravity-cli/antigravity-oauth-token`), never the login's keyring, and the XDG variables are taken
  out so nothing resolves to the user's own folders. Measured on Debian 13 with agy 1.5.20 in a scratch home: with the
  flag "Please sign in" and agy's log "Using file-based token storage because AGY_CLI_FORCE_FILE_TOKEN_STORAGE is set";
  without it, over SSH, agy also picked a file ("SSH session detected"), but on a desktop it tries the keyring first.
  The user's own sign-in on that server was this very file and was unchanged afterwards. Not measured: a desktop
  Linux with a keyring running.
- **Which Google account a Gemini sign-in is** (2026-11-30, `antigravity::who_in`): agy never prints it; its log of a
  run says "OAuth: authenticated successfully as <email>" (measured on the Mac and the server: every run). When the
  run's own log does not say (an agy that only writes it at sign-in, or a log that came late), the newest of the last
  40 logs in that same home that does is used. Only for an answer that is signed in, so an old name never signs
  anyone in. Windows measured too (agy 1.5.18, 2026-11-30): `<USERPROFILE>\.gemini\antigravity-cli\log\cli-*.log` for
  the user's own and `<account>\.gemini\antigravity-cli\log` for each added one, nearly every log with the line. A
  Windows copy built before 38a2e8f shows "Signed in" with no email for every Gemini account.
- **Zombies count on Linux.** `kill -0 -- -<group>` succeeds on Linux while the group's only member is a zombie
  (exited, not yet reaped); a Mac says the group is empty. Stop waited out STOP_GRACE on every Linux turn until
  `paths::signal_group` read `/proc` for "-0" there, zombies left out. A test that checks an orphan is gone polls
  briefly: init reaps it a moment later.
- **Build and test machine:** `packaging/linux/build.Dockerfile` (Ubuntu 22.04 with the WebKitGTK headers, Xvfb, Rust).
  Run it with `--init`: without a reaper as PID 1, killed orphans stay zombies and "is it gone" checks fail.
  The full app's window is checked under `Xvfb :99` with a screenshot (`PIL.ImageGrab.grab(xdisplay=":99")`).
- **Packages:** `packaging/build_linux.py` (the desktop `.tar.gz`, and an AppImage when linuxdeploy is there) and
  `build_linux.py --headless` (`fridae-headless`, the tools, `fridae-headless.service`, `README-headless.txt`). The
  Linux app's self-update never picks the headless file (`update.rs`, `Build::LinuxTar`).
  The release repository is `UPDATE_REPO` in `python/rbxpaths.py` (`aprilfridae/fridae`). Its name until 2026-12-01,
  `FORMER_REPO` (`aprilfridae/fridae-studios`), still counts as the project's own (`update.rs`, `repo_pages`): GitHub
  forwards the old name's questions, but its answers give the new name, and a copy only downloads from addresses
  it knows as its own, so copies from before 2.9.1 cannot update past the rename.
- **systemd:** `packaging/linux/fridae-headless.service`, a user unit (`systemctl --user`); it outlives the login only
  with `loginctl enable-linger`, which needs an admin, so it is documented, never run by the app.
- **Docker / Unraid:** `packaging/docker/` (`build.sh` makes the image `fridae-headless` from the headless tarball;
  never pushed to a registry). Host networking (discovery is UDP broadcast), `--init`, PUID/PGID (Unraid's 99:100 by
  default) through `entrypoint.sh` and `setpriv`, everything that lasts in `/home/fridae`.

## Folders

- `app-rs/` - the window and server (Rust), including `user_theme.rs` (live-reloaded user CSS from `~/.config/fridae` / `%APPDATA%\Fridae`, `SIGUSR2` reload, transparent WebView and Linux frameless settings) and `tray.rs` (system tray / menu-bar background mode). `ui/` - the page it shows (`ui/src`, bundled into `ui/app.js` by `ui/build.py`).
- `python/` - the Python tools: `rbx.py` and the `rbx*.py` files, `rbxpromo/`, `rbxrag/`, `cli_main.py` (what the
  packaged `fridae-cli` runs), `install.py` (the from-source installer, also read by `rbxskills`) and `routing.txt`.
  From source, `rbxpaths.SRC` is this folder and `rbxpaths.KIT` the repo's top folder; packaged, both are the bundle.
- `packaging/` - the builds: `build_app.py` and `build_exe.bat` (Windows), `build_mac.py`, `build_linux.py`,
  `rbxkit.spec` (PyInstaller, run from the top folder), `build_datas.py`, `publish.py`, and
  `docker/`, `linux/`. `publish.py` releases in two runs: the first bumps `VERSION` and stops; commit and push that,
  then run it again, and the tag is made from the pushed commit (so the Mac and Linux builds read the new version).
  `.github/workflows/checks.yml` runs clippy (only the `clippy.toml` bans fail it, such as spawning without
  `paths::Start`), Rust tests on Linux (window + headless), Windows, and macOS, UI `tsc --noEmit` + bundle freshness,
  and the Python unit tests on every push.
- The updater keeps a staged update in the app's private folder (`paths::private_dir()/update`, protected from the
  AIs), starts only a program inside it, and refuses a release with no SHA-256 or with a size or hash that doesn't
  match. Releases are not signed yet.
- GitHub Push (`github.rs`) runs in a bare repository of the app's own (`PushRepo`, in the private GitHub folder) that
  borrows the project's objects, with `GIT_CONFIG_NOSYSTEM=1` and an empty global config: nothing in the project's
  `.git/config`, `~/.gitconfig` or the system's git settings takes part in the push that holds the token (proxy
  environment variables still apply). It pushes `<sha>:refs/heads/<branch>` to the pinned `https://github.com/...` URL.
- `install/` - from source on Windows: `install.bat`; and `START-HERE-app.txt` (the packaged app's
  `START HERE.txt`).
- `blender/` - the Blender tools.
- `python/rbxkit_mcp.py` - the MCP server agents connect to; the server itself is `python/rbxtools.py`, a module, so Python can reuse its compiled copy.
- `python/rbxcodemap.py` - the code map's builder (Graphify, the Luau pass and the Roblox links); `app-rs/src/codemap.rs` keeps the maps up to date.
- `studio/` - Luau that runs in Roblox Studio.
- `vault/` - Fridae's own knowledge (Obsidian-readable), one folder per category: `Roblox/` (the Roblox notes in
  numbered sections, and `Roblox/Skills/`: Fridae's game guides, the roblox-skills subjects and LihFolk's guides),
  `UI and UX/Skills/`, `Coding workflow/Skills/`, `Fridae/Skills/` (the app's own guides), `Fridae/Team/` (the
  Studio roster and expert notes) and `Fridae/Data/` (the code's own data: the Roblox API snapshot and
  `categories.json`). The build bundles all of it (`build_datas.vault_datas`), the Roblox notes included, but not
  `Roblox/_tools/`: the one-time move copies them into `<home>/Knowledge/Roblox`, and until it has run the vault
  shelf reads the app's own copy (`rbxvault.guides_dir`). `/Knowledge/` is git-ignored when running from source (where the home folder is the checkout).
- `agents/` - the Claude Code tester agent (also the `tester` guide).
- `rbxpromo/`, `promo/` - the promo maker: the Python side, and the Remotion project the engine renders with.
- `engine/` - the promo engine when running from source (not in git).
- `work/` - everything the tools produce (models, textures, icons).

## Good to know

- **There is one run mode: Full auto** (`agents::full_auto`, `app_mcp::access::RUNTIME`). No chat asks the user before
  it runs something, whatever a message, another chat or an older window asked for. What only Ask me used is no longer
  in the code: the cards for refused commands with "Allow" and "Run it once", the app's own check of a command's
  programs, the rules that made the tools that run code ask, Gemini's `command(*)` rule and the answers to its commands
  and reads, ChatGPT's `workspace-write` sandbox, and Cursor's kept `cursor-agent acp` process, which ran in Ask me
  only. Where sections of this file describe them, they are the record of what was measured. What no AI may read or
  write (the app's own files, sign-ins and keys, the home folder's hidden files) is refused as before.
- **What each AI can do** is one table, `app-rs/src/caps.rs`, pinned by its tests and sent to the page as
  `status.ai.caps`. Columns: runs experts; offered in the menus (`pickable`: not Codex); resumes a session; reports
  usage; reports plan limits (Claude only); returns images from tools; a sandbox of its own the app uses (Codex,
  Cursor); answers permission requests live (OpenCode); takes the effort setting (not Cursor or OpenCode); grouped
  model menu (OpenCode); which modes it keeps to by its own rules (all of them, for every AI, today); and
  whether this computer offers it. The Experts table's AIs, Studio's "helpers
  work here", the effort setting, the usage popover's limit rows, the model menu's grouping and the run-mode buttons
  read it. What still names an AI is how each one is driven (its command, parser, error wording, Cursor's
  worker-server, OpenCode's server), plus Claude's model list in the page.
- Uploading models, images and animations to Roblox goes through Studio's own
  Open Cloud access. Studio only uploads from folders you approve in
  Assistant Settings > MCP Permissions: approve this folder's `work` folder.
- Roblox moderates every upload. The guides tell the agent to look at each
  image first and to ask you before uploading anything risky.
- Textures (tileable materials, particle sprites, decals) can be generated
  with Google's Gemini if you add your own Gemini API key in Setup. It is
  deliberately not used for UI, icons, logos or lettering.
- Other pictures (the game icon, thumbnail key art, UI art, concept art) can
  be AI-generated with `rbx_image`, on your own Gemini plan through Google's
  Antigravity (`agy`, signed in). Each picture uses some of that plan: Setup >
  Images has "Agents may generate images with Gemini" (on by default), and
  one chat may start 12 in an hour (a game's whole team 30). `rbx_image` itself uploads nothing.
- Texture previews and local module loading copy small files into your
  Studio install's `content/rbxkit` folder. Studio updates wipe that folder;
  nothing depends on it lasting.
- **The app's settings file** (`config.json`: allowed programs, keys, the Experts table) is changed only through
  `paths::update_config`: read, change and write under one lock, the file replaced whole (a temporary file renamed
  over it), so a reader never sees half a file and two changes never undo each other. `rbx.py` (`rbx doctor`)
  replaces it the same way, but takes no lock with the app (it writes only the Blender path, rarely, into the file as
  read just before the replace, and leaves a file that does not read alone). Every AI's
  rules deny agents writing it: Claude Code `--disallowedTools Edit(//<path>)` (on Windows by its documented POSIX
  form, `C:\Users\a` as `//c/Users/a`, `agents::claude_edit_rule`), Antigravity `permissions.deny:
  write_file(<path>)`, Cursor's and OpenCode's deny rules. Measured for all four. Claude Code (haiku, bypass mode, a
  folder with a space; recorded as `tests/fixtures/claude/full-auto-deny-rules.ndjson`): `config.json` and
  `CONFIG.JSON` refused under a rule for `config.json` (its matching ignores case), a `[cC]...` rule held, another
  file was written. Antigravity (gemini-3.8-flash-low, `--dangerously-skip-permissions`, recorded as
  `tests/fixtures/gemini/full-auto-deny-rules.ndjson`): `config.json` and a file inside a denied folder refused, but
  `CONFIG.JSON` was written: its rule compares case and has no documented any-case form. In Ask me
  (`--mode accept-edits`, no skip flag; measured in fix round 3, gemini-3.8-flash-low, from a workspace inside a
  stand-in work folder as the app makes them, `work/gemini/<chat>`): agy wrote a file in its workspace, and every
  write outside it was refused before any deny rule mattered (headless agy cannot ask, so it auto-denies): an
  unprotected `<work>/other.txt`, `<work>/CONFIG.JSON` and `<work>/CHATS/x.json` alike, and the turn ended there.
  So for agy the deny holds by exact case only, and what keeps it from the app's files is that Ask me never writes
  outside the chat's workspace or game, none of which holds them; in Full auto a case variant gets through (and
  a command can write anything there anyway).
- **Settings that widen what an AI may do or can cost money** (`paths::GUARDED`, the one list: `allowed_commands`,
  `use_env_keys`, `gemini_use_api`, `gemini_key`, `gemini_images`, `projects`, `plugin_token`, `expert_ai`,
  `lead_picks_ai`, `opencode_model`, `opencode_model_signed_in`): while
  the app runs, its memory is the authority, not the file. They change only through the app's routes
  (`update_config`, which writes memory, the file and a copy); every decision reads memory (`paths::setting`,
  `guarded_settings`, `allowed_commands()`, `env_keys_on()`, `gemini_api_on()`). Before a chat's turn is sent, before
  `turn_over()` at every turn's end (every AI, OpenCode included) and before any expert starts, `check_settings`
  compares the file with memory and writes memory's values back for any guarded key that differs, saying so in the
  affected chat by Setup's names. The copy lives outside every folder an AI is given (`~/Library/Application
  Support/Fridae Studios` on macOS, `%APPDATA%\Fridae Studios` on Windows, `$XDG_CONFIG_HOME/fridae-studios` on
  Linux), one per home folder: `settings-guard-<16 hex of sha256 of the real home path>.json`, holding that path, and
  a copy whose path is another home's is never applied (a dev build's home is the kit, the installed app's
  `~/Documents/Fridae Studios`: they never read or write each other's). It holds a counter that every change through
  a route raises; before a route changes anything and before every check, a newer copy (another running app on the
  same home) is taken into memory, and a route writes only the guarded keys it changes, so two running copies keep
  each other's changes. It is written 0600 and is one of the app's protected files. At start, when the file differs
  from the copy, the copy wins and the file is rewritten (an unreadable file is first kept as
  `config.json.bad-<time>`); the page shows a notice that stays until answered, naming each setting and what changed
  (games and programs by name with a game's folder when it differs, the Experts table row by row, never a key's
  value; names from the file shown with hidden characters written out and cut at 80), with "Use the file's settings
  instead" (for a hand edit or a restored backup; not offered when the file could not be read). Taking the file
  applies only the settings the notice named, not those changed through Fridae since the start, and only as the
  routes accept them (`checked`: the allowed programs as bare program names, games with a name and an absolute
  folder, switches as true or false; anything else is dropped and named in the notice). A first run with no copy for
  this home takes the file the same way, and `allowed_commands()` reads only bare program names. When a check takes a
  newer copy from another running Fridae, the chat says "changed in another Fridae window", naming them. Updates and
  checks also hold a lock file beside the copy (create-new, a stale one taken over after 10 s), so two running copies
  never write the same counter. At start, copies whose home no longer exists are removed. The tool server gets the Gemini switch and the Blender path from the app (`FRIDAE_SETTINGS_FROM_APP`,
  `FRIDAE_GEMINI_USE_API`, `RBXKIT_BLENDER`), not from the file. The Blender path is not guarded (the user sets it
  with `rbx doctor` in a terminal); a path inside the work, kit, home-tools or a game folder is never run
  (`paths::blender_ok`). This, not the deny rules, is what protects these settings from an AI's file tools.
  Settings writes are synced before the rename, retried on Windows, and a file that does not
  read as settings is kept as `config.json.bad-<time>` before a change replaces it. A shell command in Full auto can still write it on
  every AI but Cursor's sandbox (and there too when running from source). The same deny now covers all of the app's
  own files (`paths::app_protected`: `config.json`, the process ledger, usage and limits, saved chats, the expert,
  stage and texture request and result folders, the tool-server configs in `work/agent-tools`, the undo copies): for
  Claude Code in any case (measured); for OpenCode in any case where the disk ignores case (the `?` forms); for
  Cursor by its rules; for agy by exact case only (see above: Ask me does not write outside the workspace, Full auto
  lets a case variant through). The guarded settings above do not depend on it.
- **Allowed programs are matched by each tool's own rules** for Claude Code (`Bash(<p>:*)`) and Cursor
  (`Shell(<p>)`), and by `paths::command_allowed` for OpenCode, whose requests the app answers (the app's check never
  approves a command for Claude, Cursor or Antigravity: on Gemini's kept process every command is asked about, since agy runs them through zsh and the user's `.zshenv`). Measured for Cursor
  (2026.11.22, Ask me, `git` allowed): `./git status`, `bin/git status` and `FOO=1 ./git status` were refused, but
  `git --version > <any file>` ran, also outside the workspace: Cursor's allow rule does not look at redirections.
  Not changed (Cursor offers no rule for it); noted as a gap.
- **The app's git checkpoints** run with `-c core.hooksPath=/dev/null -c core.fsmonitor=false -c
  commit.gpgsign=false` (`projects::GIT_SAFE`, `rbxproject.py`), so hooks, an fsmonitor program or a `gpg.program`
  an agent wrote into the game's `.git` are never run by the app (measured: a pre-commit hook ran without these
  settings, not with them). Not closed: a game's `.gitattributes` filter driver needs a `filter.<name>.clean` command
  in git config, which an agent could also write into `.git/config`; the app's checkpoints would run it. Push (only
  when the user presses it) runs `core.sshCommand` and `credential.helper` from the game's config: not overridden,
  since that would also turn off the user's own helper (the keychain). Ask me keeps OpenCode out of `.git`; Claude
  Code protects `.git` itself.

## Credits

The simulator UI look follows Check-UI Clean Roblox by diggofun /
TemporaryLooker22 (MIT, see `vault/Roblox/Skills/sim-ui/LICENSE.md`).

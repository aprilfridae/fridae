# Promos, the Settings way — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Promos becomes a sidebar list plus a page, like Settings and Usage. The buttons that open those three pages
stay visible and close them again.

**Architecture:**
- Settings and Usage stay full-window overlays (`.modal`). Their list stops above the sidebar's foot, and the
  overlay lets clicks through there, so the real foot (and only the foot) stays live.
- Promos stays a view inside `.stage`, under the same top bar. The sidebar renders a second layer, `PromoNav`,
  which slides in over the chat list while `nav.view === "promos"`.
- What is picked lives in a cell, `promoPick`, in `ui/src/promos/lib.ts`.

**Tech Stack:** Preact + TypeScript in `ui/src`, built by `ui/build.py` (esbuild). The old page's script lives in
`ui/index.html`. The demo server is `tests/remote-page/mock.py` with `MOCK_DEMO=1`.

**Spec:** `docs/superpowers/specs/2026-11-29-promos-sidebar-design.md`

## Global Constraints

- One accent colour only (`var(--accent)`); a check that found problems uses `var(--warn)` and says so in words.
- Plain labelled buttons; no back button at the top of the sidebar (an empty 48px `data-drag` row, as `.mark`).
- No ✕ in Settings' or Usage's top bars; their foot buttons, Escape (and for Promos, the Chat tab) close them.
- List rows, group headings and sizes are Settings' own (`st-menu`, `st-group`).
- On Windows (`/Windows/.test(navigator.userAgent)`) the words "or drop them here" are left out.
- No change to how promos are made: the engine, the check, the files and `/api/promo*` stay as they are.
- There is no UI test runner: each task is checked in the demo (`MOCK_DEMO=1 python3 tests/remote-page/mock.py
  8819`, the Browser pane at `http://localhost:8819`) with the JS checks written in its steps.
- Build: from `ui/`, `PATH="$R/engine/renderer/node_modules/@esbuild/darwin-arm64/bin:$HOME/.cargo/bin:$PATH"
  "$R/.venv/bin/python" build.py`, where `R="/Users/angela/fridae studios"`. It must print no errors.

## Review Focus

- A game with no promos and no promo chats: Promos opens on New promo, and the list shows New promo alone.
- The foot's update button appears while Settings is open (the foot grows): the list above must not hide under it.
  This is pinned by measuring `--foot-h` with a ResizeObserver (Task 1).
- A promo chat that is already closed (not in `chats`): its row and page say "closed", with no spinner and no
  Open chat.
- A promo picked in the list is deleted, or belongs to another game after a project switch: the pick falls back
  to the newest promo, or to New promo.
- Escape while typing in the brief must not throw away the form. Escape leaves Promos and the form keeps its text
  (the `form` cell outlives the view).

---

### Task 1: Settings and Usage — the foot stays visible, live and toggling

**Files:**
- Modify: `ui/index.html` (`.modal` CSS near line 776; `panelOpened`/`panelClosed` near line 1437)
- Modify: `ui/src/sidebar/Foot.tsx`, `ui/src/windows.ts`, `ui/src/store.ts`
- Modify: `ui/src/settings/Settings.tsx` (SideHead at :138, `#b-close` at :173), `ui/src/usage/UsageWindow.tsx`
  (SideHead at :60, `#us-close` at :76)
- Delete: `ui/src/ui/SideHead.tsx`; keep the `.side-head` CSS as the empty 48px row

**Interfaces:**
- Produces: `store.setupOpen: boolean`, set by `openSetup` and `closeSetup`. CSS var `--foot-h` on
  `document.documentElement`, which is the `.side-foot` height in px.

- [ ] **Step 1: store and windows.** Add `setupOpen: boolean` (default `false`) to the store. `openSetup` sets it
  true and `closeSetup` sets it false. `openUsage` passes `document.querySelector("#us-list button.on")` to
  `panelOpened`, because `#us-close` goes.
- [ ] **Step 2: Foot.tsx.**
  - `#b-setup` calls `setupOpen ? closeSetup() : openSetup()`.
  - `#b-setup` and `#b-use` get `class="icon on"` and `aria-pressed="true"` while theirs is open.
  - Add a `useEffect` with a `ResizeObserver` on the `.side-foot` element, writing
    `--foot-h: <offsetHeight>px` to `document.documentElement.style`.
  - Add CSS: `.foot-row .icon.on { background: var(--side-on); color: var(--side-ink); }`.
- [ ] **Step 3: index.html CSS.**
  - While open, `body.setup #sd, body.usage #ud` get `pointer-events: none`, and `#sd > *, #ud > *` get
    `pointer-events: auto`.
  - `.modal > .st-nav` gets `margin-bottom: var(--foot-h, 52px)` and `border-right` only, so the real foot shows
    through and takes clicks.
  - `body.setup .side-list, body.usage .side-list` keep sliding out. The foot does not slide.
- [ ] **Step 4: index.html script.** `panelOpened` inerts `.stage` and every `#side > :not(.side-foot)`, unless
  `body.pd-open` is set, in which case it inerts all of `.app` as now. `panelClosed` clears `inert` on `.app`,
  `.stage` and `#side > *`.
- [ ] **Step 5: Settings.tsx and UsageWindow.tsx.**
  - Replace `<SideHead …/>` with `<div class="side-head" data-drag></div>`.
  - Remove `#b-close` and `#us-close`.
  - Delete `SideHead.tsx` and its imports.
- [ ] **Step 6: Build and check in the demo.** Run the build, start the demo, and run in the pane:

```js
document.querySelector('#b-setup').click();
const a = [document.body.classList.contains('setup'), document.querySelector('#b-setup').getAttribute('aria-pressed')];
document.querySelector('#b-use').click();   // switches straight across
const b = [document.body.classList.contains('setup'), document.body.classList.contains('usage')];
document.querySelector('#b-use').click();   // closes
const c = document.body.classList.contains('usage');
JSON.stringify({a, b, c, close: !!document.querySelector('#b-close, #us-close'), back: !!document.querySelector('.side-back')})
```

  Expected: `{"a":[true,"true"],"b":[false,true],"c":false,"close":false,"back":false}`. Then take a screenshot
  with Settings open: the foot's buttons show under Settings' list, with Settings pressed.
- [ ] **Step 7: Commit.** Message: "Settings and Usage: their buttons stay in sight and close them again; no back
  row, no ✕".

### Task 2: Demo promos

**Files:**
- Modify: `tests/remote-page/demo.py`, `tests/remote-page/mock.py`

**Interfaces:**
- Produces:
  - `demo.promos(now) -> list[dict]`, cards shaped as `lib.ts` `Card`. Five cards for Skyline Obby's chats
    (`agent` "a1"/"a2", whose project is G1), spread over today, yesterday and 6 days ago. One card has
    `check: {"passed": False, "problems": ["The shop sign sits under TikTok's buttons for 2 seconds."]}`. The rest
    have `check: {"passed": True}`. Durations are 15, 30 or 60.
  - Under `MOCK_DEMO`, the mock answers:
    - `/api/promos` with `{"cards": demo.promos(now)}`
    - `/api/promo-engine` with `{"engine": {"ready": True, "short": "The promo engine is ready."}}`
    - `/api/promo-styles` with `{"ok": True, "styles": []}`
    - GET `/media/promo/<id>/cover` with a 9:16 grey-gradient SVG (`image/svg+xml`)
    - `/media/promo/<id>/video` with 404

- [ ] **Step 1:** Add `promos(now)` to `demo.py` and the routes above to `mock.py`, each guarded by `MOCK_DEMO`.
- [ ] **Step 2: Check.**
  `curl -s -X POST localhost:8819/api/promos -d '{}' | python3 -c "import sys,json;print(len(json.load(sys.stdin)['cards']))"`
  prints `5`.
- [ ] **Step 3: Commit.** Message: "Demo: promos for Skyline Obby".

### Task 3: The sidebar's promos list

**Files:**
- Modify: `ui/src/promos/lib.ts`
- Create: `ui/src/promos/PromoNav.tsx`, `ui/src/promos/promos.css`
- Modify: `ui/src/sidebar/Sidebar.tsx`, `ui/index.html` (CSS for the slide)

**Interfaces:**
- Produces, in `lib.ts`:
  - `promoPick = cell<string>("")`. The value is `""` (not chosen yet), `"new"`, a card id, or `"chat:" + agent`.
  - `herePromos(): Card[]`: the library filtered by `promoHere(c.agent).show`, newest first, using the sort now in
    `Library`.
  - `dayGroups(cards: Card[], now: number): [string, Card[]][]`: the labels now in `Library`.
  - `makingNow(): PromoChat[]`: today's Progress filter, newest first. That is `prChats` minus chats whose card has
    arrived, filtered by `promoHere`.
  - `chatState(p?: Chat): string`: moved from `Promos.tsx` as is.
  - `pickNow(): string`: `promoPick` if it still names something present, else the newest card's id, else `"new"`.
  - `coverSrc(c: Card): string`: `"/media/promo/" + id + "/cover?t=" + TOKEN + "&v=" + (mtime || created)`, the
    same as `PromoCard`'s `src("cover")`.
- Consumes: `store.nav.view`, `store.chats`.

- [ ] **Step 1: lib.ts.** Add the functions above. Move `chatState` and the grouping and sorting code from
  `Promos.tsx` into them. `Promos.tsx` keeps working through them.
- [ ] **Step 2: PromoNav.tsx.**
  - `export function PromoNav()` renders `<nav class="st-nav-in pr-nav" aria-label="Promos">`. Inside:
    - a `ul.st-menu` with the "New promo" row (a plus icon)
    - then, if `makingNow()` is not empty, a `.st-group` with `<h3>Making now</h3>`. Each row has a 14px spinner
      `.pr-spin` while `p.busy`, otherwise a dot, then the chat's name, then a `small` with the state word:
      `chatState` cut at " · ".
    - then a `.st-group` for each `dayGroups` label. Each row has a 12×20px `<img class="pr-thumb" src={coverSrc(c)}
      alt="">`, the name (`baseName(c.folder)` or the id), and `<small>{promoLen(c.duration)}</small>`. If
      `!c.check?.passed`, it shows `<small class="pr-warn">Check</small>` instead.
  - Rows are `button`s with `class="on"` and `aria-current="page"` when `pickNow()` names them. A click sets
    `promoPick`.
- [ ] **Step 3: Sidebar.tsx.**
  - Render `<PromoNav />` after `<List />` inside `<div class="pr-side">`, only when `nav.view === "promos"`.
  - Toggle `body.promos-side` with a `useEffect` on `nav.view`.
  - CSS in `ui/index.html`:
    - `.pr-side { position: absolute; top: 48px; left: 0; right: 0; bottom: var(--foot-h, 52px); overflow-y: auto; }`
    - `body.promos-side .side-list` slides out with Settings' rule (`opacity: 0; transform: translateX(-18px)`).
    - `.pr-side` enters from `translateX(18px)` with the `st-nav-in` timing.
  - Put the CSS for the rows in `promos.css`, imported by `PromoNav.tsx`.
- [ ] **Step 4: Build and check.** In the demo, run `select('a1'); setView('promos')` in the pane, then:

```js
JSON.stringify({ rows: document.querySelectorAll('.pr-nav button').length, on: document.querySelector('.pr-nav button.on')?.textContent,
  groups: [...document.querySelectorAll('.pr-nav h3')].map(h => h.textContent), chatsHidden: getComputedStyle(document.querySelector('.side-list')).opacity })
```

  Expected: `rows` 6 (New promo plus 5), `on` the newest promo's name, `groups` beginning `["Today", …]`, and
  `chatsHidden` "0". Then run `setView('chat')`: `.pr-side` is gone and `.side-list` has opacity 1.
- [ ] **Step 5: Commit.** Message: "Promos: the sidebar turns into its list".

### Task 4: The promo pages, the clip box, the breadcrumb and Escape

**Files:**
- Modify: `ui/src/promos/Promos.tsx`, `ui/src/promos/promos.css`, `ui/index.html` (old `.pr-*` page CSS at lines
  ~660–716; the Escape handler at ~2137)
- Modify: `ui/src/chat/Head.tsx` (the name at :26)

**Interfaces:**
- Consumes: Task 3's `promoPick`, `pickNow`, `herePromos`, `makingNow`, `chatState` and `coverSrc`.

- [ ] **Step 1: `Promos()`.** It renders `<div class="pr-page" key={pick}>` with one of three pages, by
  `pickNow()`:
  - `"new"` gives `NewPromo`.
  - `"chat:…"` gives `MakingPage`.
  - A card id gives `PromoPage`.
  - Delete `.pr-cols`, `Library` and `Progress`.
  - `promos.show(id)` sets `promoPick` to the id instead of scrolling to a card.
- [ ] **Step 2: `PromoPage({ c })`.**
  - Today's `PromoCard` content laid out in two columns: the video in `.pr-player` (height
    `min(600px, calc(100vh - 160px))`, 9:16, radius 16px), then `.pr-info` with:
    - `h2`: the name
    - the meta line
    - "Caption" with the textarea (autosave unchanged)
    - the check: `ck.passed` gives "Checked: it fits the phone screen, it grabs attention early, and the sound is
      at the right level.". Otherwise it gives "Needs a look: " + the problems joined with " ", in `.bad`
      (`--warn`), with the notes after them.
    - Download, Show in folder, Open chat, and the extras box
  - Under 900px wide, the video goes above the info.
- [ ] **Step 3: `MakingPage({ x })`.**
  - `h2` is the chat name or `x.title`.
  - The state is `chatState(p)` in full.
  - Then the chat's latest line, `p.now`, if any.
  - Buttons: Open chat (hidden unless `chatKnown`) and "Remove from this list". Removing sets `promoPick` to `""`.
- [ ] **Step 4: `NewPromo()`.** `h2` "New promo", then `EngineRow` while the engine is not ready, then the form:
  - `div#pr-form.pr-compose` holds:
    - `.pr-atts`: a chip per clip, each with a film icon, `baseName(path)` and a ✕ that removes it.
    - The brief textarea, `#pr-brief`, rows 3, with today's placeholder.
    - `.pr-cbar`: a paperclip `button#pr-add-clips` "Attach clips" (today's picker), then `span#pr-clips-n`. It
      reads "1 clip attached" or "N clips attached", or before any, "Attach the gameplay videos to make it from, or
      drop them here." (on Windows, without ", or drop them here").
    - `.pr-dropover`, saying "Drop to attach these clips".
  - The existing page-level drag code adds `.drop` to `#pr-form`. CSS shows `.pr-dropover` (dashed
    `var(--accent)` border, `opacity: 1`) under `#pr-form.drop`.
  - After the box come Style, Length, More options, the Project select and Make promo, as today.
  - After a successful `/api/promo-start`, set `promoPick` to `"chat:" + r.agent`.
- [ ] **Step 5: Head.tsx.**
  - While `view === "promos"`, the name is followed by `<span class="crumb-sep">›</span>Promos<span
    class="crumb-sep">›</span><b>{promoTitle()}</b>`.
  - `promoTitle()` (in `lib.ts`) gives "New promo", the chat's name, or the card's name.
  - The Chat/Promos tabs stay as they are.
- [ ] **Step 6: Escape.** In `ui/index.html`'s Escape handler: if no settings, usage or project panel is open,
  `view === "promos"`, and the focus is not in a `textarea`, `input` or `select`, call `setView("chat")`.
- [ ] **Step 7: Remove the old page CSS** (`.pr-cols`, `.pr-make`, `.pr-lib`, `.pr-grid`, `.pr-day` and the
  `#promos` 1000px block) and move what is still used into `promos.css`.
- [ ] **Step 8: Build and check.** In the demo, on Skyline Obby's Promos:

```js
const r = {};
document.querySelector('.pr-nav button').click();                       // New promo
r.newPage = !!document.querySelector('#pr-form.pr-compose #pr-brief') && !!document.querySelector('#pr-add-clips');
fridae.promos.addPaths(['/x/lava-run.mp4', '/x/a.txt']);                 // one clip, one left out
await new Promise(q => setTimeout(q, 50));
r.chips = document.querySelectorAll('.pr-atts .pr-chip').length; r.count = document.querySelector('#pr-clips-n').textContent;
document.querySelectorAll('.pr-nav button')[1].click();                  // the newest promo
await new Promise(q => setTimeout(q, 50));
r.video = !!document.querySelector('.pr-player video'); r.crumb = document.querySelector('#top').textContent.includes('Promos');
JSON.stringify(r)
```

  Expected: `{"newPage":true,"chips":1,"count":"1 clip attached","video":true,"crumb":true}`.

  Then:
  - Pick the card whose check failed: `.check.bad` is shown, containing "Needs a look".
  - Press Escape with the focus on the page: the view becomes chat.
  - Take screenshots of all three pages at 1400×900 and at 800×700.
- [ ] **Step 9:** Update `DEVELOPING.md`'s promos/ and windows.ts notes. Commit with the message "Promos: a page
  for what is picked, and the clips attach inside the brief".

# Project boxes Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Sort the sidebar's projects into automatic Games / Programs / Websites boxes, let each project fold on its own, and let projects be dragged into a new order.

**Architecture:** Rust works out each project's box where the project lives (`projects::describe` adds `box`, and the saved `box` the user chose wins); a new `/api/project` action `box` saves it. The page groups rows by box in `sidebar/model.ts`; folding and order are per computer in local storage (`sidebar/fold.ts`, new `sidebar/order.ts`); dragging is a small pointer handler (`sidebar/drag.ts`).

**Tech Stack:** Rust (app-rs), Preact + TypeScript (ui/src), esbuild via ui/build.py.

**Spec:** docs/superpowers/specs/2026-11-29-project-boxes-design.md

## Global Constraints

- Box words, exactly: `game`, `program`, `website`; headings "Games", "Programs", "Websites", in that order.
- Drag starts after 6px of pointer travel; a click below that still lands.
- "Move to" sets only `box`, never `kind`.
- Local storage keys: `project-open`, `box-shut`, `project-order`; every read and write in try/catch.
- No real AI CLI in tests; tests never touch the real ~/Documents/Fridae Studios.
- Plain words in the UI; buttons say what they do.

## Review Focus

- A project on two computers (same name) is one row: its box comes from this computer's copy, else the first.
- A computer still on the old version sends no `box`: the page falls back to `kind` ("game" → Games, else Programs).
- A drag that ends on the same place, or is cancelled (Escape, blur, pointercancel), changes nothing and fires no click.
- Folding the project in front must keep its chat in front listed.
- Moving the last project out of a box removes the heading.

---

### Task 1: The box, in Rust

**Files:** Modify `app-rs/src/projects.rs`, `app-rs/src/server.rs`.

- [ ] Test `boxes_are_worked_out_from_the_folder_and_the_users_choice_wins` in projects.rs: temp folders with
  `default.project.json` → game; `project.godot` → game; `index.html` → website; `package.json` with `"react"` →
  website; `package.json` with only `"lodash"` → program; empty → program; a saved entry with `"box": "website"` on the
  Roblox folder → website; `describe` returns `box` and `box_set`.
- [ ] Run it: fails (no `detected_box`).
- [ ] Add `box_word(Option<&str>) -> Option<&'static str>`, `detected_box(dir, kind) -> &'static str`,
  `set_box(path, box) -> Result<Value, String>` (anything else clears it), `box` and `box_set` in `describe`.
- [ ] `server.rs`: action `"box" => done(projects::set_box(&path, &text_of("box")))`.
- [ ] Run the test: passes; run the full suite.

### Task 2: Boxes and folding in the sidebar

**Files:** Modify `ui/src/store.ts` (Project gets `box?`, `box_set?`), `ui/src/sidebar/fold.ts`,
`ui/src/sidebar/model.ts`, `ui/src/sidebar/List.tsx`, `ui/src/sidebar/rows.tsx`, `ui/src/sidebar/sidebar.css`,
`ui/src/sidebar/ProjectMenu.tsx`; `tests/remote-page/demo.py` gets a website and a program project.

- [ ] fold.ts: `projOpen(key)`, `setProjOpen(key, on)` (`project-open`), `boxShut(box)`, `setBoxShut` (`box-shut`).
- [ ] model.ts: a `cat` row per box with projects (`{t:"cat", key:"cat:"+box, box, label, shut, n}`), then that box's
  project boxes unless shut. A project's chats show when it is open; a folded one shows only the chat in front.
- [ ] rows.tsx: `CatRow` (a heading button with the fold arrow and `aria-expanded`); the project's arrow becomes a
  button that folds without bringing it to the front; the row click brings it to the front and opens it, or folds it
  when it is already in front.
- [ ] ProjectMenu: "Move to Games / Programs / Websites" (the two others), calling `/api/project` action `box`, then
  reloading the projects.
- [ ] Check in the demo: three headings, folding a heading and a project, Move to.

### Task 3: Reordering

**Files:** Create `ui/src/sidebar/order.ts`, `ui/src/sidebar/drag.ts`; modify `model.ts`, `List.tsx`, `sidebar.css`.

- [ ] order.ts: `orderKey(project)` (name, lower-cased), `ordered(keys)` (unknown first, in list order, then the saved
  order), `moveTo(box, keys, from, to)` saving `project-order`.
- [ ] drag.ts: pointerdown on a project row in a box; past 6px the box lifts and follows, siblings slide, the list
  scrolls near its edges, Escape/blur/pointercancel put it back; drop saves the order and swallows the click.
- [ ] Alt+↑/↓ on a project row moves it one place.
- [ ] Check in the demo: drag, cancel, a plain click still opens, keyboard move.

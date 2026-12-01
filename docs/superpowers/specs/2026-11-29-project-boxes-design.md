# Project boxes, folding and reordering — design

Date: 2026-11-29. Size: a small change (short design). Approved by the user ("Yes, build it").

## Why

The sidebar's projects can't be folded: only the project in front shows its chats, and its arrow does nothing. The
user also wants to rearrange projects, and to have them sorted into categories. They don't want to make categories by
hand: "make some sort of auto categorization feature that reads what you're doing and then puts it in a box... game,
program, website. and that's it".

## Approaches

- **Categories the user makes and names (rejected by the user).** Too much to look after.
- **Three automatic boxes, a menu to correct a wrong guess (chosen).**
- T3 Code (read 2026-11-29) has neither categories nor project dragging. It has per-project folding: several open
  at once, kept in local storage, a folded folder still lists the open thread. It also has a 6px drag start so clicks
  still land, and rows that slide. Fridae copies those.

## The design

**Boxes.** Under Overview and New project come up to three headings, in this order: **Games**, **Programs**,
**Websites**. A heading shows only when it has projects. A heading folds and unfolds its box, and that is remembered.
No project stays at the bottom, outside the boxes.

**Which box (automatic).** Each project's box is worked out by the computer it lives on:
- Game: a Roblox project (the app's existing `looks_roblox`, or the user's "Roblox game" setting), a Godot project
  (`project.godot`), a Unity project (`ProjectSettings/ProjectVersion.txt`) or an Unreal one (`*.uproject`).
- Website: at the top of the folder, an `index.html`, a web framework's config (`vite.config.*`, `next.config.*`,
  `astro.config.*`, `svelte.config.*`, `nuxt.config.*`, `gatsby-config.*`, `angular.json`), or a `package.json` whose
  dependencies name a web framework (react, vue, svelte, next, nuxt, astro, vite, preact, solid-js, gatsby, @remix-run/*,
  @angular/core, @sveltejs/kit).
- Program: anything else.
- It is worked out each time the list loads, so a project moves as its files change.
- The project menu (right-click or …) gets "Move to Games / Programs / Websites" (the other two). The choice is saved
  on the project (`box`) and wins from then on. It only moves the row: whether a project is a Roblox game (its
  instructions, its Promos tab) is still its own setting.

**Folding (T3's way).** Each project folds on its own; several can be open. Clicking the arrow folds or unfolds it
without bringing it to the front. Clicking the row of a project not in front brings it to the front and unfolds it;
clicking the row of the project in front folds or unfolds it. A folded project still lists the chat in front. Each
project's state is kept per computer (local storage).

**Rearranging.** A project is dragged up or down within its box. The drag starts after the pointer moves 6px, so a
click still lands; the row follows the pointer, the others slide out of its way, the list scrolls near its edges, and
Escape puts it back. Alt+↑ and Alt+↓ move the project the keyboard is on. The order is kept per computer (local
storage), by project name (a project on two computers is one row). A project not yet in the order goes first, as new
ones do today. Dragging into another box isn't offered: the menu does that.

## My calls (for you to check)

- "Move to" changes only the box, never whether the project is a Roblox game.
- Order, folding and the boxes' folding are kept per computer, like T3's.
- Keyboard moving (Alt+↑/↓) is an addition; T3 has none.

## Not changing

How projects are made, opened, renamed or deleted; chats and experts under a project; the Remote page's pairing.

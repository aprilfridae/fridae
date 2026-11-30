# Handoff: Promos the Settings way, and the foot switch (2026-11-29, from the Mac)

GitHub `main` has this work (it was fast-forwarded from `feature/remote-switch`). Pull `main` first.

## What changed (commits fb3c7d0..437d0e2)

1. **The sidebar's bottom row is one switch: Chat / Settings / Usage** (`ui/src/sidebar/Foot.tsx`).
   - The icons sit in a pill, drawn like the Chat/Promos switch.
   - The lit one is where you are, and pressing another goes there. Pressing the lit one again goes back to Chat.
   - The switch stays visible and clickable while Settings or Usage is open:
     - Their list stops above it. The CSS var `--foot-h` is measured by a ResizeObserver in `Foot.tsx`.
     - The `.modal` lets the pointer through there (CSS in `ui/index.html`).
     - `panelOpened()` in `ui/index.html` makes only `.stage` and the rest of `#side` inert, not `.side-foot`.
       The project panel (`pd-open`) still makes all of `.app` inert.
2. **Settings and Usage lose their way back and close button.**
   - The "‹ Settings" / "‹ Usage" row at the top of their list is now an empty 48px drag row (`.side-head`).
   - The X in their top bars is gone.
   - `ui/src/ui/SideHead.tsx` was deleted.
3. **Promos works like Settings.**
   - Pressing Promos (the top-right Chat/Promos switch, which stays visible) turns the sidebar into a promos list
     (`ui/src/promos/PromoNav.tsx`). In order:
     - New promo
     - "Making now": promo chats still working
     - the finished promos by day, each with a tiny cover, and "Check" in the warning colour if its check failed
   - The page shows what is picked (`ui/src/promos/Promos.tsx`):
     - a promo: the big video, the caption (autosaved), the check in words, then Download, Show in folder and
       Open chat
     - one being made: its chat's state, in words
     - New promo
   - The pick is the `promoPick` cell in `ui/src/promos/lib.ts`.
     - Opening Promos picks the newest promo.
     - "Open in Promos" from a chat keeps its pick.
   - Escape (unless you are typing) or the Chat tab leaves Promos.
   - The top bar reads "Game › Promos › name" (`ui/src/chat/Head.tsx`).
4. **New promo: the clips attach inside the "What should it show?" box**, like email attachments.
   - Each clip is a chip: a film icon, the file name and X.
   - There is a paperclip "Attach clips" button.
   - `#pr-form` is now that box. The page's drag code marks it `.drop`, and it shows "Drop to attach these clips".
   - Dropped files (`addPaths`), or a drag while Promos is in front, bring New promo to the front.
   - On Windows the words "or drop them here" are hidden, because there is no drop there.
5. **Demo data.**
   - `tests/remote-page/demo.py` has `promos(now)` and `cover()`.
   - With `MOCK_DEMO=1`, `mock.py` serves `/api/promos`, `/api/promo-engine`, `/api/promo-styles` and
     `/media/promo/<id>/cover`.

- Design: `docs/superpowers/specs/2026-11-29-promos-sidebar-design.md`
- Plan: `docs/superpowers/plans/2026-11-29-promos-sidebar.md`
- `DEVELOPING.md` is updated (windows.ts, promos/, Foot.tsx).

## How it was checked

- **Demo server:** checked by hand (there is no UI test runner).
- **Review:** a fresh reviewer read the whole change. Its important findings were fixed in 437d0e2.
- **Mac app:** built, installed and opened.
- **Windows:** nothing has been checked yet.

## Worth checking on Windows

- **Window frame (`body.framed`, `.win-ctl` at the top right):**
  - Settings' and Usage's top bars lost their X. Their header keeps `padding-right: 146px`, which should still
    leave room for the window buttons.
  - Promos' top bar: does the breadcrumb plus Chat/Promos fit beside the window buttons?
- **Foot switch with the update button showing:** the foot grows, and the Settings/Usage list must stop above it.
- **New promo:** "Attach clips" opens the file picker. The drop wording is hidden.
- **Build the Windows app and install it** only while the user is at the PC.

## Left for later (minor, from the review)

- Promos of no known game show in every game's list, with nothing marking them as belonging to no game. The old
  "no game" tag is gone.
- A chat that is closed but saved shows Open chat on its Making page.
- Focus falls to the page after Escape from Promos, and after "Remove from this list".
- Screen readers:
  - The foot's Chat icon reads "Chat, pressed" while on Promos.
  - The switch is a `nav`; it should be `role=group`.
  - The list rows' `aria-label` hides the length.
  - The list has no arrow-key movement.
- Comments in `Settings.tsx` and `UsageWindow.tsx` still mention "a way back at its top". The `#pr-empty` CSS is
  no longer used.
- The native file picker's title in `app-rs/src/promo.rs` still says "Add clips".

## Still open from earlier

- The event BUS in `agents.rs` grows without limit.

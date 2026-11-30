# Promos, the Settings way — design

Date: 2026-11-29. Size: a small change (short design).

## Why

The Promos page was two columns of its own design (the maker on the left, the library on the right). Settings
and Usage now teach one move: the sidebar turns into a list, and the page shows what you pick. Promos should make
the same move, so people understand it at first glance. The user also wants one more rule everywhere: **the button
that opens a full page stays visible, and pressing it again closes that page.**

## Approaches

- **Videos first, cards that grow into a big view (rejected).** The promos as a grid of tall cards; New promo and
  each card grew into a sheet over the page. The user said it "doesn't feel the same as everything else": a second,
  different way of opening things.
- **The sidebar turns into the promos list (chosen).** The same move as Settings and Usage. Mockup:
  `mockups/promos-sidebar.html` (not committed).

## The design

**Opening and closing.**
- Promos opens from the Chat/Promos switch at the top right, as today. That switch stays visible the whole time.
  Promos lights up while it's open, and Chat takes you back.
- Escape also takes you back. There is no back button at the top of the sidebar: the button that opened the page
  closes it. That top row stays an empty 48px strip, for the window's buttons and for dragging the window, as the
  chat list's top row is now.
- Promos keeps using the chat's area under the same top bar, as it does today. Only the sidebar's list changes, with
  the same slide as Settings: the chats slide out to the left as the promos list slides in.

**The sidebar list.**
- **New promo** comes first.
- **Making now** comes next: each promo still being made, with a small spinner and its state ("Working",
  "Needs attention", "Stopped"). These are today's "In progress" chats. They have no step counts, so none are shown.
- Then the finished promos, grouped by day (Today, Yesterday, a date). Each row has a tiny cover, the promo's name
  and its length. If its check found something, the row says "Check" in the warning colour instead of the length.
- Opening Promos picks the newest finished promo. If there are none, it picks New promo.

**The page shows what is picked.**
- **A finished promo:**
  - its video, big
  - its caption, saved as you type, as today
  - the check, in words, with problems in the warning colour
  - Download, with the "include extras" box, Show in folder and Open chat, as today
- **One being made:** its name, its state, and the chat's latest line. It has Open chat and "Remove from this list",
  as today.
- **New promo:** today's form as one column, starting with **one box for the brief and its clips**, the way an email
  holds its attachments.
  - The box is titled "What should it show?". Attached clips sit at the top inside the box as chips: a tiny cover,
    the file name, the length, and ✕ to remove that clip.
  - The box's bottom bar has a paperclip **Attach clips** button, which opens today's file picker
    (`/api/pick-files`). Beside it, a line says how many clips are attached, or, before any, "Attach the gameplay
    videos to make it from, or drop them here."
  - Dragging videos over the box shows "Drop to attach these clips" over it, with a dashed accent border. Dropped
    files arrive the way they do today: the app hands their paths to `promos.addPaths`.
  - On Windows, where dropping isn't supported today, the "or drop them here" words are left out, as they are now.
  - After the box come style and length, then More options folded away. That fold keeps the project choice, music,
    mute, TikTok reference and voiceover.
  - If the promo engine isn't installed, an "Install the promo engine" row sits at the top of this page, as today.
  - **Make promo** adds the new promo to Making now and picks it.
- The top bar's breadcrumb reads "Game › Promos › name".

**The sidebar's foot is one switch (changed during the build, at the user's word).** Three icons in one pill, Chat,
Settings and Usage, drawn like the Chat/Promos switch: the one in front is lit, and pressing another goes to it.
Chat (or the lit icon pressed again) closes Settings or Usage, back to where you were.

**Settings and Usage get the same rule.**
- The sidebar's bottom row (Settings, Usage, the not-connected dot and the update button) stays visible above their
  pages. Their list stops just above that row.
- Settings now toggles: pressing it while Settings is open closes it, as Usage already does.
- Whichever of the two is open, its button is shown pressed.
- Pressing the other one switches straight across, without going back to the chat first.

**Looks.** Only the accent colour is used, and the buttons are plain and labelled. Sizes, list rows and group
headings are Settings' own (`st-menu`, `st-group`), so the three pages look like one family.

## My calls (for you to check)

- The "‹ Settings" and "‹ Usage" back buttons at the top of the sidebar go too, as Promos's did, so all three
  match. Their own buttons and Escape close them.
- The ✕ in Settings' and Usage's top bars goes as well, for the same reason. Promos has none.
- There are no step counts ("3 of 6") for promos being made, because the app doesn't know them.
- On a narrow window, the promo page puts the video above the caption rather than beside it.

## Not changing

- How promos are made: the promo engine, the check, the files and `/api/promo*`.
- The promos list stays per game, as today.

# Settings with clearer levels (short design)

**Why:** in Settings, page names, section names and row names were nearly the same size, so nothing showed what
belonged to what. On Other computers, "Add by address" sat between the list of computers found and the list of
computers paired, as a box with its own heading. The user asked for that to be fixed and for the whole of Settings to
get an obvious hierarchy, in the style already set by Connections (layout C: cards with rows, pill buttons, dashed
"+ Add" buttons, things growing out of what opens them).

**Approaches** (mocked in `mockups/settings-hierarchy.html`, not in git):

- **A. Quiet labels (chosen by the user):** a big page title with one line on what the page is for, section names as
  small grey capitals above their cards, rows in the cards. The calmest of the three, and the closest to macOS Settings.
- B. Headed cards: each section a card with a header strip (name, line, its own action).
- C. Icon rows: A plus a coloured tile on every page and row.

**Design (A):**

1. **Three levels on every page.** The page: title (22px, semibold) and its one line, at the top of the page itself.
   Sections: small grey capitals above the card. Rows: as now. Static introductions that pages wrote themselves
   (Experts, Skills, Guide) become the page's line.
2. **The list of pages**, regrouped: App (General, Appearance, Chats), AIs (Connections, Experts, Permissions, Images),
   Computers and tools (Other computers, Tools), Knowledge (Skills, Knowledge), Help (Guide, About).
3. **A new Tools page** takes GitHub, Roblox Studio with its plugin and Blender (one "Roblox" section), the promo
   engine, and Check everything off Connections, which keeps only the AIs and their accounts. Links that meant GitHub
   or Studio and Blender open Tools; the dot at the bottom left opens Tools when only Studio or Blender is missing.
4. **Other computers:** one **Your computers** card: the computers paired (a dot for online, Forget), then the ones
   found on this network and not paired yet (Pair), then a dashed **+ Add by name or address** row that grows into the
   field (Pair, Cancel, a line that a Tailscale name works too). Pairing with one computer (asking, or its code) still
   happens inside that card. **This computer** stays its own section below.

**Not changing:** what any setting does, the ids tests and the old page use, the window's header with its
breadcrumb, or Connections' own layout.

**Left to the builder:** spacing within the levels, page lines' wording, which icon Tools gets.

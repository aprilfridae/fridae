# Start Here

This folder is Fridae' knowledge vault: everything the app's AI agents know about making Roblox games, in
plain Markdown. Open the whole `vault` folder in Obsidian (or any Markdown editor) to read it. The agents never load
it all at once: they search it with the `rbx_vault` tool and read only the section they need.

## What is in it

The vault is sorted by category: each top folder is one (Roblox, UI and UX, Coding workflow, Fridae...), and inside a
category its notes sit in numbered section folders and its skills in `Skills/`, one folder per skill with its
`SKILL.md` and any reference files beside it. The Knowledge map in the app draws the same folders: one cluster per
category, one smaller cluster per section.

- **Roblox/**: about 1,300 notes on Roblox development, a trimmed copy of
  [LihFolk Vault V2](https://github.com/lihfolk-cy/v2-vault) by LihFolk (CC BY 4.0, see `Roblox/LICENSE.md`).
  Its own front page is [[00 Start Here]]. The numbered folders are its sections: scripting, data, UI, building,
  effects, animation, game design, monetisation, performance, publishing and more.
  - `Roblox/Skills/`: every Roblox skill: Fridae's own game guides (workflow helpers, playtesting, UI, effects, game
    design, economy...), the subject guides from roblox-skills (MIT, see `Skills/LICENSE-roblox-skills.txt`) and
    LihFolk's guides with their ready-made Luau modules and scripts (CC BY 4.0, see `Skills/LICENSE-LihFolk.txt`).
- **UI and UX/Skills/**: the design guides adapted from open-design and unslop.
- **Coding workflow/Skills/**: rea-games, the browser-game checker.
- **Fridae/Skills/**: the app's own guides (workflow, Studio mode, critic, producer, promo). Claude Code users also get
  the core guides as skills.
- **Fridae/Team/**: the Studio team. One note per expert (`coder.md`, `ui.md`, ...) says how that expert works;
  `roster.json` lists them. A game can replace an expert with its own `.fridae/team/experts/<id>.md` and the team
  with its own `.fridae/team/roster.json`, in the game's project folder.
- **Fridae/Data/**: the code's own data (the Roblox API snapshot, and `categories.json`, how skills and notes are
  sorted into categories).

## Your notes and house rules

Fridae keeps notes when you steer it: when you correct an agent, turn down something it made or point it at a
better way, the agent saves a short note of what it was doing and what you want instead. Next time, agents search
those notes before they start, so they reach your answer sooner. Your notes are not in this folder (it is replaced on
every update). Notes for everything stay on this computer, with your own data. What an agent learned by itself is kept apart
as a lesson (shown as `[lesson]` in search) and never becomes a house rule; experts may only save lessons for the game.

- **For everything**: the `Knowledge` folder in Fridae's home folder (`Documents/Fridae Studios/Knowledge` in the
  app), in the category folder that fits each note (an agent names the category; a new one is made when none fits).
  The app copies the vault's notes and skills there once too, so Knowledge holds everything in one tree; your own
  skills are in each category's `Skills/` folder. Search shelf `yours`; it works in any chat, with or without a game.
- **For one Roblox game**: `Knowledge/Roblox/Games/<Game>/`, seen only by that game's chats. Search shelf `game`,
  beside `PROJECT.md` (the game bible and its decision log). Any other project keeps its notes in its own
  `.fridae/notes/` folder.
- **House rules**: `House rules.md` at the top of `Knowledge` (for everything) or in a game's notes folder, one bullet per standing preference ("always...", "never...").
  The app gives them to every agent, the Lead and the experts included, at the start of every turn, so they are
  followed, not looked up. Together they hold about 4,000 characters at most.

Each note is a plain Markdown file: open the folder (Setup, General, Your notes, Open notes folder) to read, edit or
delete them. An agent asked to forget a note moves it to the folder's `.trash` instead of deleting it.

## Rules that are always read in full

The guides `workflow`, `studio`, `critic`, `producer` and `game-bible` always come whole when loaded, and the app's
own instructions and your house rules are always given to the agents in full. Everything else is looked up when
needed: an agent asks for a guide's outline (its opening, its rules sections in full and its list of sections) and
reads the sections it needs.

## Credits

Every borrowed part keeps its licence and credit beside it and in `THIRD_PARTY.md` at the top of the project.

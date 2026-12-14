<div align="center">

<img src="ui/fridae-icon.png" width="96" alt="Fridae" />

# Fridae

**Every AI that codes for you, in one place.**

Claude Code, Gemini, Cursor, Codex and OpenCode in one place: projects, chats, a team of helpers working at
the same time, your notes and skills, and a map of everything you know. You say what you want in plain words,
and it shows you what it did.

A clean-room Rust + Preact fork of [T3 Code](https://github.com/pingdotgg/t3code) (not affiliated with T3 Tools Inc.; see [`THIRD_PARTY.md`](THIRD_PARTY.md)).

[![Latest release](https://img.shields.io/github/v/release/aprilfridae/fridae?style=flat-square&label=release&color=111112)](../../releases/latest)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-111112?style=flat-square)
![macOS](https://img.shields.io/badge/macOS-Apple%20Silicon-111112?style=flat-square)
![Linux](https://img.shields.io/badge/Linux-x86__64-111112?style=flat-square)
![Made with Rust](https://img.shields.io/badge/made%20with-Rust-111112?style=flat-square)

[**Download**](../../releases/latest) · [What it does](#what-it-does) · [Fridae learns with you](#fridae-learns-with-you) · [Studio mode](#studio-mode) · [Build from source](DEVELOPING.md)

<br />

<img src="docs/screenshots/chat.png" alt="A chat in Fridae: asking for a lava stage and seeing what changed, with syntax-highlighted code" width="100%" />

<sub>Say what you want in plain words. The steps tick by as it works, then the reply says what changed.</sub>

</div>

<br />

## A look around

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/overview.jpg" alt="Overview: every project and its chats as a 3D star map" /></td>
    <td width="50%"><img src="docs/screenshots/palette.png" alt="Command+K palette floating over a chat" /></td>
  </tr>
  <tr>
    <td><b>Overview.</b> Every project and its chats on one 3D star map, from this computer and the ones you've paired. Drag to turn, scroll to zoom, press a star to jump to it.</td>
    <td><b>Everything is a keystroke away.</b> <kbd>⌘</kbd> <kbd>K</kbd> goes to any chat, project, setting or action.</td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screenshots/settings.png" alt="Settings: twelve colour themes, light or dark, text size and sidebar width" /></td>
    <td width="50%"><img src="docs/screenshots/chat-light.png" alt="A chat in the light theme" /></td>
  </tr>
  <tr>
    <td><b>Settings.</b> Twelve colour themes, light or dark, text size, sidebar width, and every AI's account on each of your computers in one place.</td>
    <td><b>Light or dark,</b> with the text size you like.</td>
  </tr>
</table>

<p align="center">
  <img src="docs/screenshots/knowledge.jpg" alt="The Knowledge map: every note and skill drawn as stars, each category a nebula" width="100%" />
  <br />
  <sub><b>Knowledge.</b> Every note and skill is a star, each category a nebula, and the links between notes are the lines.</sub>
</p>

## What it does

- **Any AI, chat by chat.** Pick Claude, Gemini, Cursor or OpenCode in the message box (chats saved on ChatGPT
  still open, in Ask me only). Switch in the middle of a
  chat and the other AI is handed the conversation so far and carries on.
- **A team, not one chat.** A Lead can start experts (designer, coder, playtester...) that work at the same time,
  each in its own chat under the Lead's in the sidebar.
- **It remembers.** Your notes, skills and the lessons each project teaches it live in one Knowledge folder.
  Agents look things up there instead of reading whole manuals, and only read the part they need. A short
  **About you** profile (`Knowledge/About you.md`, capped at 1,500 characters and editable in Settings › Knowledge)
  keeps facts you told Fridae about yourself in every AI's instructions.
- **It learns from your chats.** Every 10 of your messages or 25 steps, a smaller model reads what you said and
  saves the corrections worth keeping as notes, rules or skill fixes, each quoting your own words. A quiet
  **Learned** chip appears under that reply; open it to see what was saved and **Undo** (or Redo) any of it.
  Type `/learn` to review the chat now, or `/learn <folder or link>` to turn docs or code into one skill.
  Settings › Knowledge › **Learning** turns it off, picks **Save right away** or **Ask me first** (then what waits
  for your OK is listed there with Save and Skip), and sets the reviewer model for each AI (its smaller one by default).
  More in [Fridae learns with you](#fridae-learns-with-you).
- **Your other computers too.** Pair another computer on your network and its projects and chats show up here;
  start new projects on it, and move a chat from one to the other, with its files and the AI's own memory of it.
  Picking a computer leaves its menu open; when that computer can't be reached, a move can't happen, or a message
  can't reach the computer a chat is on, the reason morphs in on top of the menu's list and stays until you press
  outside the box or another of its buttons.
- **Pictures in replies.** When an AI shows a picture on your computer in its reply (`![what](/path/to/it.png)`),
  the chat shows the picture itself, not a link to it; press it to see it large.
- **Fold any project.** Its arrow, or pressing the project you are in, folds its chats away and opens them again.
- **Chats sort themselves.** The sidebar lists them under **Pinned**, **Active**, **Working**, **Snoozed** and
  **Settled**; each heading folds, and empty ones are not drawn. A busy chat steps aside into Working and comes back
  to Active when it finishes or needs you. A chat that finished while you were elsewhere has a dot and a heavier
  title until you open it. Chats a chat starts, and its forks, sit together under the first chat's name; **Add to
  group…** makes a group of your own.
- **Dictate a draft.** Click the microphone in an empty composer. Words appear as you speak. Click the
  checkmark or press Enter to keep the draft, then edit and send it when ready. Escape discards it.
- **Interactive HTML in chat.** Preview a self-contained HTML file or a completed HTML code block in a reply.
  Expand it, try the controls, or switch to the source and copy it. External resources are blocked.
- **Settle and snooze.** Hover a chat for **Snooze** and **Settle**. Settle closes it (it stays saved, under
  Settled, and **Undo** takes it back for five seconds); press Settle and drag over the rows below to settle a run
  of them. Snooze hides a chat until a time you pick: it keeps working, and wakes early if it needs you.
- **Right-click anything in the sidebar.** Projects, chats and experts each have a menu: rename, pin, mark unread,
  settle, snooze, group, move, delete, or archive a finished chat out of the list (Settings, Chats, **Archived
  chats**, or find it with <kbd>⌘</kbd> <kbd>K</kbd>). A deleted chat can be put back.
- **Move a chat to another project.** Drag its row onto another project (or **No project**), or use **Move to** in
  its right-click menu. A chat already started carries on in the new project's folder with everything said so far.
- **Windows, macOS and Linux.** A Linux server with no screen can run Fridae too, driven from your other computers.
- **Nothing happens behind your back.** Fridae never publishes, spends money or deletes your work without asking.
- **Light on your computer.** Its background checks slow down while no AI is working and pause while the window
  is hidden.

### Roblox, built in

Mark a project as a Roblox game (or let Fridae spot a place file, a Rojo project or Luau scripts in it) and its
agents also work in your open Roblox Studio place and in Blender:

- Model props in Blender, check them for gaps and floating parts, and render them before calling them done.
- Build visual effects and capture them frame by frame in slow motion.
- Draw particle textures, render item icons, animate rigs, and run real playtests with simulated clicks and keys.
- Cut your gameplay clips into a vertical promo video ([Promo maker](#promo-maker)).

The agents look things up instead of reading whole manuals: one search covers your Knowledge folder, Fridae's own
how-to guides, the Studio team's notes and your game's own notes (PROJECT.md and the lessons a run keeps), and the
agent reads only the part it needs. The rules every agent must follow are always given in full.

Your knowledge is your own: a new install's **Knowledge** folder starts empty and fills only with what you and your
AIs save. The app ships no notes of its own beyond its guides. The Roblox notes in this repository's `vault/Roblox`
(a trimmed copy of [LihFolk Vault V2](https://github.com/lihfolk-cy/v2-vault), CC BY 4.0) and the design and coding
guides beside them are the maintainer's vault: copy any folder you want into your Knowledge folder and the app reads
it like your own notes.

`fridae-cli --mcp` (`fridae-cli.exe` on Windows) is a standard MCP tool server, so the same tools work
in Cursor, Codex, Gemini CLI and other agents.

## Download

The latest version is **3.0.19**. Pick the download for your computer from the [latest release](../../releases/latest):

| Your computer | Download | Status |
|---|---|---|
| **Windows** 10 or 11 | `Fridae-Setup.exe`, or `Fridae.zip` to run it without installing | Supported, updates itself |
| **macOS** 12+ on Apple Silicon (M1 or newer) | `Fridae-macOS.dmg` | New, no self-update yet |
| **Linux** (x86_64) | `Fridae-linux-x86_64.AppImage` or `Fridae-linux-x86_64.tar.gz` | Supported, updates itself. Everything but the Roblox Studio parts (Studio has no Linux version) |
| **Linux server**, no screen | `Fridae-linux-x86_64-headless.tar.gz` | Supported. Driven from Fridae on your other computers |

**On 2.9.0 or older?** Download the latest version by hand once. The project moved to a new address on GitHub, and copies from
before 2.9.1 can't follow it to update themselves. From 2.9.1 on, Windows updates itself again.

<details>
<summary><b>Installing on Windows, macOS and Linux</b></summary>

#### Windows

Run `Fridae-Setup.exe`. It installs Fridae for your Windows account, with no administrator
prompt, puts it in the Start menu and opens it. After that it updates itself. To remove it, use
Settings → Apps; your chats, projects and settings stay.

Rather not install? Unzip `Fridae.zip` anywhere and run `Fridae.exe`. It updates itself the same way.

Either way, it installs an update only when the download matches the release's
checksum and size exactly.

Windows may warn the first time because the program is not signed: choose
"More info", then "Run anyway".

#### macOS

Open `Fridae-macOS.dmg` and drag **Fridae** into Applications.

The app is not signed with an Apple Developer ID, so the first time you open it
macOS will refuse. Open **System Settings > Privacy & Security**, scroll down,
and click **Open Anyway** next to Fridae. (Or run
`xattr -dr com.apple.quarantine "/Applications/Fridae.app"` once in
Terminal.)

On a Mac:
- Updates are not automatic yet: download the new `.dmg` when a release comes out.
- Texture previews and local module loading in Studio are off, because Studio's
  content folder is inside its signed app.
- Intel Macs are not built yet.

#### Linux

- **AppImage:** Make `Fridae-linux-x86_64.AppImage` executable (`chmod +x Fridae-linux-x86_64.AppImage`) and run it. It bundles GTK and WebKitGTK so it runs on most distributions without extra packages.
- **Plain folder (`.tar.gz`):** Unpack `Fridae-linux-x86_64.tar.gz` anywhere and run `Fridae/Fridae`. `Fridae/install-launcher.sh` adds it to your app menu. It needs WebKitGTK 4.1 (Debian and Ubuntu: `libwebkit2gtk-4.1-0`; Fedora: `webkit2gtk4.1`).

Linux desktop builds check for updates and update themselves automatically (verified by SHA-256 and size).

</details>

## Custom themes & desktop ricing

Fridae ships with 12 built-in light and dark themes (**Settings › Appearance**), plus a live-reloaded custom theming layer for desktop ricers:

- **Config folder:** `~/.config/fridae/` on Linux and macOS (`$XDG_CONFIG_HOME/fridae` if set), `%APPDATA%\Fridae` on Windows, or override with `FRIDAE_CONFIG_DIR`.
- **Stylesheets:** Drop overrides into `theme.css`, `custom.css`, or named presets in `themes/*.css`. Built-in theme variables live in `#fridae-base-theme` before user stylesheets, so plain `:root { --bg: ...; --accent: ...; }` overrides work with zero `!important`.
- **Instant reload:** Changes reload automatically while Fridae is running. On Linux/macOS you can also trigger an immediate reload from theme switchers (e.g. `wallust`, `pywal`, `matugen`) with `pkill -i -USR2 fridae`.
- **Window transparency:** Opt-in transparent WebView via **Settings › Appearance › Custom & Desktop** (`appearance.json` `"transparent": true`) or `FRIDAE_TRANSPARENT=1` for compositor blur (Hyprland, niri, Sway, picom, macOS vibrancy).
- **Frameless Linux mode:** Hide client-side decorations for tiling window managers via **Settings › Appearance › Custom & Desktop** (`"frameless_linux": true`) or `FRIDAE_NO_CSD=1`.

<details>
<summary><b>Run it on a Linux server (headless)</b></summary>

A server with no screen runs Fridae headless: the same Fridae, with no window, that your other computers use over
your home network. Your chats and projects live on the server; you work from the window on your laptop or desktop.

1. Unpack `Fridae-linux-x86_64-headless.tar.gz` to `~/.local/opt/fridae` and run
   `~/.local/opt/fridae/fridae-headless`. It says its name and address.
2. On your laptop or desktop, open Fridae, go to **Settings › Other computers** and press **Pair** beside the server.
   While nothing is paired yet, the server prints a one-time code when it starts: type it in to pair. After that, a
   new computer asks, and you press **Allow** on one that is already paired.
3. To keep it running after you log out, use the systemd unit that comes with it: copy `fridae-headless.service` to
   `~/.config/systemd/user/`, then run `systemctl --user enable --now fridae-headless` (and once, as an admin,
   `loginctl enable-linger <you>`).

Only computers on your home network can ask to pair. `fridae-headless --pair` prints a one-time code instead, for a
computer you add by typing its address; `fridae-headless --unpair-all` (while Fridae is stopped) forgets every paired
computer. A computer you paired by asking, without a code, can be driven from this one but is never given a way
back in; pair with the code to drive each from the other (computers paired before 2.9.3 need the code again for
that). The systemd unit runs Fridae locked down, so the AIs it starts can't use `sudo`.

**Docker and Unraid:** `packaging/docker/build.sh` builds the image `fridae-headless` from the headless download, and
`packaging/docker/unraid-template.xml` adds it to Unraid. It uses the host's network (so your computers can find it)
and keeps everything in one folder (`/mnt/user/appdata/fridae` on Unraid). It won't run as root (`PUID=0`).

</details>

## You need

1. **Claude Code**, signed in with your own account. Fridae has no AI
   of its own; it drives Claude Code for you. It can drive Gemini (Google's
   Antigravity tool, `agy`) or **Cursor** instead, chat by chat: for Cursor,
   install the Cursor Agent command-line tool from [cursor.com/cli](https://cursor.com/cli)
   and run `cursor-agent login` once in a terminal. For **OpenCode**, install it from
   [opencode.ai](https://opencode.ai); Fridae keeps its OpenCode chats apart from yours and signs in on its own,
   once, from Setup (free models work without signing in). Cursor and OpenCode are not offered on Windows yet.
2. **Blender** (any recent version).
3. **Roblox Studio** with its MCP server turned on (Assistant settings).

An amber dot at the bottom left of the window shows while one of them is missing: press it and Setup
(the cog beside it) says which, and how to fix it.

## Finding your way

The left side lists your projects, with **Overview** and **New project** at the top. **Overview** is one page for
every project, drawn as a night sky (a project on more than one of your computers is one star, with every
computer's chats round it): the chats and the experts each Lead started (press one to open it, drag to
turn, scroll to zoom, double-click to fit), and around each project its **code map**: its files, tied where one
uses another, and in a Roblox game which script requires which module and who fires and answers each remote. The
map is built from the code alone (no AI, no tokens) by [Graphify](https://github.com/Graphify-Labs/graphify), kept in
Fridae's own folder and brought up to date after every turn, and every chat asks it before searching your files. Its
**Knowledge** switch shows the map of your notes and skills instead. Pick a project and it has its tabs:

- **Chat**: the project's conversation. In the message box, the button that names the AI and model
  ("Claude · Opus") switches between **Claude**, **Gemini**, **Cursor** and **OpenCode** at any time. Effort sits
  beside the models; Gemini's orchestrators pick their own, so they show none. The message box's buttons (add,
  computer, AI and model, Ask me or Full auto) sit along its top, over where you type, and each one's menu grows
  straight up out of the middle of the box as quickly as the chat bar's drawers, settling without a bounce, and
  reshapes as you move from one to the next. The whole app is set in one font, code included.
  While the AI works, a little 3D atom of stars, each trailing light, spins beside what it is doing now (every few
  seconds it melts into three bobbing dots, a turning cube or a double helix and back), with how long it has been at it; each
  step fades into the next, and the line fades away when its message comes. Hover
  the context meter for this chat's tokens and an estimated cost. Code in replies is coloured, and replies can quote,
  use italics and strike words out. Under the pointer, a reply offers **Retry** (the newest) and **Fork chat from
  here**, and your own messages **Edit and resend**; the chat's menu and <kbd>⌘</kbd> <kbd>K</kbd> can **Export as
  Markdown** to your Downloads. Experts a
  Lead starts are chats of their own, listed under the Lead's chat in the sidebar; press one to read that
  expert's work, or stop it. Stop on an ordinary chat stops the helpers it started too (a Studio Lead's experts
  finish their work). The helpers Claude and Gemini start on their own show there too, each as a chat under the
  one that started it (to read only: they take no messages, and don't count toward the chats open at once).
  Finished helpers fold away;
  the arrow beside the chat brings them back, and if you are reading one when it finishes you go back to the chat
  that started it. When the AI ends by saying what it is waiting for or needs from you, that shows as a quiet line
  under its reply.
  Type <kbd>/</kbd> for the commands and your installed skills, which grow up out of the message box, and
  <kbd>@</kbd> to pick a file of the project or a Knowledge note. **/btw** asks a side question while
  the AI works: it answers in a card above the box, with no tools, and the question never joins the chat
  or stops the work (one at a time in a chat; Stop or <kbd>Esc</kbd> ends it; not on ChatGPT chats, whose AI can't
  run without its shell). A message you queue while the AI is busy has **Send now** under it (**Steer now** on Claude
  and Gemini), which hands it over at once. While a chat works, a **Steer** button beside Send gives it your message
  at its next step (other AIs stop and take it first); <kbd>Cmd</kbd>+<kbd>Enter</kbd> does the same,
  <kbd>Cmd</kbd>+<kbd>Shift</kbd>+<kbd>Enter</kbd> steers the oldest queued message and <kbd>Option</kbd>+<kbd>↑</kbd> takes the newest
  back into the box to edit. Settings, General, **When sending while a chat works** makes Steer the default
  (then the button queues instead); a queued message you typed is still there if you close the chat and open it again. If a message can't be sent, its words and files come back. A chat compacts itself once it holds about
  400,000 tokens; change that, or leave it to the AI, in Settings, Chats, **Compact after**. To compact it now, use
  **Compact** in the chat's bar (its tab at the top), not the message box. A chat that moved to
  another of your accounts when one ran out goes back to the first once its usage resets. When a Gemini account's
  weekly or session allowance is used up, Google quietly offers it Gemini 4 Hydrogen alone: new Gemini chats then
  start on another of your Gemini accounts that has room, and each chat's model menu lists what its own account is
  offered, updated when the allowance runs out or comes back.
  When Claude leaves a job running in the background (a long build, a test run, the checks on a push) and says it
  will report back, it does: when the job ends, the chat starts working again by itself, under a line saying a
  background task finished, and that turn can be stopped like any other.
  Turn on Settings, General, **Keep running in the tray when closed** and closing the window hides Fridae to
  the tray or menu bar, so working chats and Studio stay connected.
  The usage page names each account by the email signed in to it, and shows the last 7, 14 or 30 days: new
  tokens, turns, cache reads and the API-price estimate, a daily chart by AI (or by turns, total tokens or cost)
  with its average, the token mix, each AI's share and the projects that used the most. The percent beside each AI is
  what it has left on average over its accounts (each counted by its tightest limit), so one used-up account doesn't
  read as 0%. A reply that failed keeps **Retry** and
  **Fork chat from here** in sight under it, with room so nothing below covers them.
  When a turn changes files, **See changes?** peeks out of the chat's top bar for a few seconds; press it and it
  grows into the changes, file by file, coloured as code. Each file has **Ask about this change**, **Show in
  Finder** and **Revert this file** (which asks first, and can be put back). Press anywhere outside the changes or the small arrow tab under it to put
  it away; Find stays open while you click or select in the chat. Links in a chat open: web pages in your browser,
  files in Finder or Explorer (files on this computer, in your home folder, a project or Fridae's own folders).
- **Promos**: promo videos from your clips (Roblox games).

A project's own panel (its name at the top) shows its git branch, where you can switch branches or start a new one,
how far it is ahead of or behind its online copy beside Push and Pull, **Write a commit message** (an AI reads what
changed and fills the box; nothing is committed until you press Commit), and buttons to open the folder in VS Code,
Cursor or a terminal when they're installed.

**New project** makes a project folder (or adds one you have) and, for a game, finds ideas from Roblox's live
charts. Chats made without a project sit under **No project**. <kbd>⌘</kbd> <kbd>K</kbd> (<kbd>Ctrl</kbd> <kbd>K</kbd>
on Windows) opens the palette, and <kbd>⌘</kbd> <kbd>/</kbd> lists every shortcut. Its **Search every chat**
(<kbd>⌘</kbd> <kbd>⇧</kbd> <kbd>F</kbd>) ranks your chats by how well their words match, best first (words in quotes are found
exactly as written). The AIs search past chats the same way before asking you to repeat something: their
**Searched past chats for "…"** line opens to the chats found, each with its project, date and the matched words,
the best one with the messages around it, and **Open chat at this message**. On a Mac the menu bar has Edit (copy, paste,
undo), View (zoom in and out), Window (minimize, zoom) and Quit (<kbd>⌘</kbd> <kbd>Q</kbd>). Fridae opens where you
left it, at the same size. The first time you open it, a welcome card walks you through
signing in to an AI, checking Studio and Blender, and making your first project. If something goes wrong, Settings, About, **Copy
diagnostic report** copies what to send (versions and recent errors, with keys, emails and your home folder taken
out).

When an AI needs something from you, it asks one question at a time, as a small card in the chat: a few choices with
its pick first, **Or say it your way…**, and **Not right now** (it then carries on with its best guess and says what it
assumed). Your answer goes as your own message and the card folds to one line; a skipped one has **Answer now**. Only
one card shows in a chat at a time, and a chat with a question waiting says **Needs you** in the sidebar. The buttons on what
waits for you (**Approve**, **Ask for changes**, **Done**, **Not right now**, **Do later**) also tell the AI, so an idle
chat carries on by itself.

## Fridae learns with you

Tell Fridae something once and it should not need telling again. Everything it learns is a plain file in your
Knowledge folder, quotes your own words, and can be undone.

- **About you.** A short profile in `Knowledge/About you.md` (1,500 characters, 200 a line) that every AI reads
  before it starts: your role, your tools, how you like replies. AIs add a line when you tell them something about
  yourself; Settings › Knowledge › **About you** edits it, with a gauge of what is left.
- **The learning reviewer.** Every 10 of your messages or 25 steps, after a reply, the chat's own AI on its smaller
  model reads what you said and picks out at most five things worth keeping: a note, a house rule, a line for About
  you or a fix to a skill. Fridae keeps one only when it quotes your own words, fits the caps and passes a safety scan
  (no keys, no hidden instructions, no commands that send your data out). Helpers and experts are not reviewed.
- **The Learned chip and Undo.** What a review saved shows as a quiet **Learned** chip under that reply. Open it to
  see each item, why it was kept, and **Undo** (or **Redo**) any of it.
- **`/learn`.** Type `/learn` to review the chat now instead of waiting for the tenth message. `/learn <folder or
  URL>` reads docs or code and turns them into one skill.
- **Save right away or Ask me first.** Settings › Knowledge › **Learning** turns learning off or on, picks **Save
  right away** or **Ask me first**, and sets the reviewer model for each AI (its smaller one by default). With Ask me
  first, what the reviewer found waits in that page with **Save** and **Skip**; anything left 30 days goes away.
- **Change history.** Settings › Knowledge › **Change history** lists the last 50 changes to your notes, rules, About
  you and skills: what changed, who changed it (Fridae's reviewer, the AI in a named chat, or you) and when, each with
  **Open** and **Undo**, and **Show older changes** for the rest. A change the safety scan worried about says **Fridae
  flagged this** and why. Undo never writes over a file you changed since.
- **Skills that get better.** When an AI finds a better way to do something a skill covers, it fixes that skill in
  place (`rbx_skill patch`) instead of saving a near-copy. Skills an AI made that go unused are tidied: after 14 days
  they are marked unused and suggested last, after 30 they are put away in their Skills folder's `.archive`. Your own
  skills and the vault's are never touched, and nothing is deleted. Settings › Knowledge › **Skills cleanup** shows the
  counts and the unused and put-away skills, with **Open**, **Keep** (never tidy it) and **Restore**.
- **On the Knowledge map.** Notes and skills Fridae made wear a small ring, skills nobody has used lately are drawn at
  half brightness, and put-away ones are left off. The **Learned by Fridae** chip beside the map's **?** fades
  everything else back.
- **On the Usage page.** The **Learning** tile counts the notes, rules and skills learned in the days shown, the
  reviews run and the reviewer's tokens.
- **Your own vault from day one.** Knowledge starts empty and holds only what you and your AIs save; nothing of
  Fridae's is copied in. See [Roblox, built in](#roblox-built-in) for the maintainer's notes you can copy by hand.
- **It looks before it asks.** Before asking you to repeat something, an AI searches your past chats (`chat_search`):
  one ranked search over every chat's words, best match first, with words in quotes found exactly. Its **Searched
  past chats for "…"** line opens to the chats found and **Open chat at this message**. The same search is yours in
  <kbd>⌘</kbd> <kbd>K</kbd> › **Search every chat** (<kbd>⌘</kbd> <kbd>⇧</kbd> <kbd>F</kbd>).
- **One question at a time.** When an AI needs you, it asks one question as a compact card: a few choices with its
  pick first, **Or say it your way…**, and **Not right now** (it carries on with its best guess and says what it
  assumed). Your answer goes as your own message and the card folds to one line. Only one card shows in a chat at a
  time, and a chat with a question waiting says **Needs you** in the sidebar.

Your notes stay on this computer, and nothing is erased: an undone or tidied file goes to a `.trash` or `.archive`
folder, and the history of every change sits in `Knowledge/.fridae-learning/`.

## Studio mode

A whole team of AI helpers builds one game, stage by stage, while you get on with other things.

<details>
<summary><b>How Studio mode works</b></summary>

<br />

Studio mode lets a whole team of AI helpers work on one game while you get on
with other things. You talk to one **Lead**. It moves the game through six
stages (idea, design, build, test, launch, promote) and hands each part to an
expert with a plain job name: Scout, Designer, Coder, UI builder, World
builder, Effects and sound, Playtester, Device tester, Security reviewer,
Economy and shop, Icon and thumbnails, Promo maker. You sign off on what they
make now and then, and the run keeps going.

**Before the first run.**
- Sign in to the AI first: run `claude auth login` in a terminal once. Setup
  can show Claude Code as ready while it is signed out, and a signed-out run
  stops after three failed turns.
- Keep Roblox Studio open on the game, with the Fridae plugin connected (Setup,
  Connections says whether it is), for as long as the run builds.
- Update the plugin to 2.9.4: in Setup, Connections, press **Update plugin**,
  then restart Studio. An older plugin now blocks the Studio part of undo, for Overnight's
  Undo the night as well as for Undo this run (the files can still go back).

**Starting a run.** Open a chat for a game (a chat needs a game folder; in a
chat without one a message sent with Studio chosen goes as Ask me), pick
**Studio** with the mode button in the message box, and send your idea in one line,
for example "A small obby with three checkpoints and a coin shop". Or press
**Start a studio run** on one of the ideas on the New project page. Whatever is chosen
in the menu, what you send in the Lead's own chat goes to the run.

**Experts on another AI.** Each expert runs on the Lead's AI and model unless
you pick another for it in Setup → Experts (for example the World builder on
Cursor with a model of your choice). Your choice always wins; the Lead may
also ask for another AI now and then, for work it is clearly better at. Only
AIs installed on this computer are offered, and the expert's row in the sidebar
and in Right now says what it runs on when that differs from the Lead.

**When it stops for you.** By default only twice: to approve the **design
plan**, and at **ready to publish**, which is a checklist of what you do
yourself (publish, make it public, set prices live). Fridae never publishes,
spends money or Robux, or deletes your work. You can change where it stops in
the run's menu: the three dots at the top of a chat of the project.

**Review.** Opened from the left under Overview; its number is everything that
needs you. There is a tab for each project with something waiting, and each
thing is its pictures or clip (press a picture to see it large), its title,
and two buttons. Press **Approve**, or press **Ask for changes** and write a
short note: a fresh expert of the same kind redoes the work with your note,
and the new version replaces the old one. A to-do only you can do has
**Done**. A chat asking you something, or a reply that failed, is not a to-do: the chat itself asks, or
shows the error with Retry. A chat puts its own card on the project's board only during a Studio or
overnight run, so the board shows which chat is on what; an ordinary chat makes none. To tell the run
something, write to the Lead in its chat.

**Pause and Resume.** Pause stops the Lead handing out new work; experts
already working finish. While a run is paused, your messages to the Lead wait
until you press Resume. If you quit the app, the run comes back as Paused. A run
that pauses on a usage limit with a known reset time resumes by itself once the
limit resets (while the app stays open); Stop, Resume or End this run cancels that.

**End this run.** In the run's menu, End this run stops the run for
good: the Lead starts nothing new, and the game's files, review items and
checkpoints stay. You can then start a new run for the game.

**Undo this run.** The run takes a checkpoint when it starts and after each
finished stage. Undo this run (in the run's menu, at the top of the
Lead's chat) goes back to the checkpoint you pick and leaves the run paused.
- Your project's files can always go back, as long as the game's folder is a
  git repository (a new game folder made in the app is one; git must be
  installed). What they were just before the undo is saved in the game's git
  history first, so nothing is lost.
- Scripts in Roblox Studio can go back only if Studio has stayed open since
  that checkpoint and the Fridae plugin is 2.8.0 or newer. The copies
  live in Studio's memory, and it keeps the newest 24. Before putting them
  back, the scripts as they are now are saved under `.fridae/before-undo/` in
  the game's folder.
- If Studio is closed or was restarted since then, undo offers to put back the
  files only.

**It runs on your own AI plan**, and a team uses more of it than one chat.
In Run settings, **Experts at once** is 2 by default (1 to 4); set it to 1 to
use less, or Pause the run. Only one expert changes the game in Studio at a
time, and at most eight chats and helpers are open at once in the whole app
(an expert that has finished stays open to read but no longer counts).

**Experts ask before running programs.** Experts are not in Full auto: before
one runs a shell program you have not allowed, it asks, and the question waits
in its chat (allow the program there, or in Setup). In Ask me, the two toolbox
tools that run Python the AI writes (`rbx_texture`, `rbx_blender`) ask the same
way, and allowing one keeps it allowed like a program. Pictures the toolbox
reads to generate from must be in the project or Fridae's own folders.

**Make the team your own.** The team list and each expert's instructions are
plain files in the app's vault: `vault/Fridae/Team/roster.json` and
`vault/Fridae/Team/<name>.md`. To change them for one game, put a file with the
same name in that game's `.fridae/team/` folder (for example
`.fridae/team/experts/designer.md`).

**It learns.** At the end of each stage the Lead writes down one short lesson,
and whenever you correct an agent or ask for a change, it saves a short note
of what you want instead, so the next agent gets there sooner. Notes and house
rules stay on this computer, in one Knowledge folder sorted by category
(Roblox, UI and UX, Coding workflow, Writing...), the same folders the
Knowledge map in Overview draws. Your skills sit there too, in each category's
Skills folder, and an agent that learns something new files it in the category
it belongs in (or starts a new one). A Roblox game's own notes are in
Knowledge → Roblox → Games, under the game's name, and only that game's chats
see them. Setup → General → Your notes opens the folder; edit or delete them
whenever you like.

Skill fixes, the skills cleanup, the change history and what the Knowledge map and
Usage page show of it are in [Fridae learns with you](#fridae-learns-with-you).

Review pictures and clips stay out of the game's git history (the run writes
`.fridae/.gitignore`), so the repository stays small enough to push.

Not included yet: live player numbers after launch, a phone remote, and a
built-in asset library.

</details>

## Promo maker

<details>
<summary><b>Turn gameplay clips into a vertical promo video</b></summary>

<br />

Promos (the last button of the switch at the bottom left, while a game is open) cuts your gameplay clips into a vertical 1080x1920 video for
TikTok, YouTube Shorts and Instagram Reels: hook title, word-by-word captions,
an optional spoken voice-over, a cover image and a post caption. Fill in the
New promo form (clips, optional music, an optional saved TikTok to copy the
pacing of, style, length, voice-over script, what it should show, project) and
press Make promo; an agent makes it in a chat of its own (you can also just ask
any chat for a promo). With no music the game sound stays; tick "Mute game
sound" to add a TikTok sound later. The agent checks its own render (captions
clear of the platforms' buttons, a hook in the first seconds, readable text,
sensible loudness), and the finished video lands in the tab's library with its
check result, the post caption, Download and Show in folder. Nothing is posted
or uploaded; your clips are read where they are and never copied.

- **It downloads its engine on first use** (about 730 MB: a portable Node.js,
  the Remotion renderer with its headless browser, a speech recognition model
  and a voice model). Install it from Setup (Connections, Promo engine) or from
  Promos. It goes in your own app data folder (macOS:
  `~/Library/Application Support/Fridae Studios/engine`; Windows:
  `%LOCALAPPDATA%\Fridae Studios\engine`), not in Documents, so iCloud or
  OneDrive do not sync it; an engine an earlier version put in
  `Documents/Fridae Studios/engine` is moved there. Nothing is installed
  system-wide. An interrupted install continues where it stopped, and only one
  install runs at a time.
- **Licence:** rendering uses [Remotion](https://www.remotion.dev/docs/license),
  which is free for individuals, non-profits and for-profit teams of up to 3
  people; larger companies need a Remotion company licence to use the promo
  maker.
- **Music is your responsibility.** Use your own track or one that is
  free-licensed, or leave music out (and mute the game sound) and add a sound
  inside TikTok.
- **Reference TikToks must be saved video files** (the agent can study a saved
  video's shots, words and beats); links are not downloaded.

</details>

## Credits

Bundled guides and fonts keep their own licences; see [`THIRD_PARTY.md`](THIRD_PARTY.md) and the
[`licenses`](licenses) folder.

## Source

Everything the program is made of is in this repository: the window (Rust, in `app-rs`), the page it shows
(`ui/`), the tool server and tools (Python, in `python/`), the agent guides (`vault`,
`python/routing.txt`), the builds (`packaging/`) and the Studio plugin (`studio/`). See [DEVELOPING.md](DEVELOPING.md) for how it fits together and
how to build it.

<sub>The screenshots show made-up demo projects (`tests/remote-page/demo.py`).</sub>

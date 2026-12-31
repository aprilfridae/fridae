# A Bot's computer

On a headless Linux server each CLI Bot (Claude, ChatGPT, Gemini or OpenCode) has a computer of its own: a screen with a real
browser, in a container that stays. Its chat and the jobs it hands out use the same one, one chat at a time. The user sees it
live beside the chat, can take the mouse and the keyboard, and hands them back. No screen of the user's own is involved, and
fridae on a computer with a person at it has none.

## What it needs

Docker on the server, with fridae's user in the `docker` group. The image is built by fridae itself (`app-rs/src/computer/image`),
once for each version, ahead of the first use. Somebody who cleans up unused images costs one rebuild and nothing else.
A computer takes up to 2 GB of memory while it is on. After 30 minutes without use it turns off and keeps its home. One runs
for every 4 GB the server has, at least two; `FRIDAE_BOT_COMPUTERS` says another number. When another one starts past that, the
one idle longest turns off first. None that a Bot used in the last 90 seconds, or that the user watches, is taken away.

## How it is put together

| Part | What it does |
|---|---|
| `machine.rs` | One container and one volume for each Bot. Read-only, no rights, no host folder, no port, no way to other Bots. |
| `link.rs` | DevTools over a WebSocket over `docker exec`. |
| `browser.rs`, `page.js` | Reads the page in front as lines with refs, across frames. Presses, fills in, signs in. |
| `screen.rs` | The live picture (only while somebody looks, only when it changes), and the mouse and keyboard. |
| `work.rs` | One step of the Bot's, and what it is told afterwards. |
| `files.rs` | What the browser downloaded, and what a page is given. |
| `sign_in.rs` | Which login fits, how it is typed, and the card that asks the user. |
| `vaults.rs` | 1Password and Bitwarden, read with their makers' own programs. |
| `mail.rs` | The code a site mails, taken from the user's mailbox. |
| `mod.rs` | Whose computer it is, one operator at a time, turning off. |

The right to use it belongs to a turn (`agents/computer.rs`) and is checked before each step.

## Sign-ins

- A login saved in Agents, Connections, Website Logins is typed by the server, on that site only and over https (or on the
  home network). Codes of an authenticator app are made from the saved setup key. The Bot learns which boxes were filled in.
- 1Password (a service account's token) and Bitwarden (the personal API key and the master password, any server) are linked in the
  same place. The server fetches their official command-line programs, one version by its hash. It keeps the key to them in a file
  only fridae's user can read. The names of the logins are kept in memory, a password is read when it is typed and not kept.
  Every Bot may use what is linked: give the service account one vault meant for Bots, or the Bots a Bitwarden account of their own.
- When a site mails a code, the server reads it from the linked mailbox over IMAP, or from the connected Gmail, and types it in.
  The inbox is only looked at. The mail has to come from the site's own domain or name it in full, so no other page gets a code.
- Without a login, or for a passkey, a CAPTCHA or an approval, the Bot asks with a card. The user does it on the Bot's screen, or
  saves a login on the card, which is then for that Bot alone.
- A page that shows a password as plain text shows it on the picture too. Save logins only for sites the Bot may act on.

## Compared with OpenMausBot

Read at `e1db4f9` (Apache-2.0). Nothing was copied. The seccomp profile is Playwright's.

| OpenMausBot | fridae |
|---|---|
| A browser of each Bot's own, kept between tasks | Yes, shared with the Bot's jobs |
| Reads pages and acts by refs, also in frames, tabs and dialogs | Yes |
| Mouse, keyboard and screenshots for the rest of the screen | Yes |
| Live view, Take control, Hand back | Yes, on the desktop app, the web page and the phone |
| The Bot waits while the user has control, and looks again after | Yes |
| Sign-in needed card, Save a login on it | Yes |
| Saved logins with second-factor codes, never shown to the Bot | Yes, with fridae's Website Logins |
| Undated sign-ins survive a crash and a restart | Yes |
| Turns off when idle, comes back by itself | Yes |
| The Bot can show its screen in the chat | Yes |
| Files in and out of the browser, up to 30 MB | Yes. Only the chat's own files, and none that by its name holds a secret |
| A list of signed-in sites with Sign out, restart, start over | Yes, in the Bot's panel |
| Codes read from the user's mailbox, 1Password, Bitwarden | Yes |
| A file from the user's own device for a page, in the live view | Yes: choose it or drop it when the page asks |
| Several Bots at once, seen side by side | Yes: the master Bot's panel shows every lead's screen. See bots.md |
| The user's own Chrome or computer | Left out on purpose: a server Bot never controls the user's computer |

## Checking it

`cargo test computer` needs nothing. `cargo test --no-default-features computer_live -- --ignored` needs Docker: it signs in
to a site of its own in three steps, does a job there, lets the user take over, turns the computer off, kills the browser, and
is still signed in. `FRIDAE_TEST_SHOTS` names a folder for the pictures.

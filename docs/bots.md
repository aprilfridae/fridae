# Bots, leads and the master Bot

Every project has one that runs it. What it is depends on where the project is:

| The project is | It has a | With a computer of its own |
|---|---|---|
| on a Linux server | **Bot** | yes: a desktop and a browser the user can watch and take over |
| anywhere else | **lead** | no |

Nobody needs a server: without one there are leads. Otherwise the two are the same thing: the first one of a project is its captain,
hands work to the project's chats, follows them and answers for them. More of them in a project are its crew. Any chat can still be
talked to directly.

**The master Bot** is above all of them, on the Bots page and nowhere else. The user says what they want; it works out which projects
have a part in it, tells those at the same time, and comes back with one answer. It reaches the ones on its own computer: the
server's when there is one.

## How work is passed on

`master.rs` keeps an *order* for whatever one Bot gave another. An order is over when the Bot ended its turn **and** nothing it
handed on is still at work, so "I started a job for it" is not an end. Bots that finish close together are reported in one
message, once whoever gave the work has ended its own turn. What the user stopped is not reported, so it isn't started again.
After 30 reports without a word from the user a Bot rests.

A question a Bot asks the user shows on the Bots page and in that Bot's chat. When the user answers it to the master instead, the
master passes the answer on with `answers: true`, which closes the question. While a question is open, `tell` refuses a message that
doesn't say whether it answers it. An open question holds up only the order it came from.

The master's chat stands: it is in no list of chats, and nothing archives, renames or deletes it. It keeps private notes
(`jobs/MASTER.md`) on who does what.

## Which one, and where

`manager::kind()` says it for the program: a headless Linux build is a server. It is a fact of the build, since names are given before
the server is up. `ui/src/manager/servers.ts` says it for the page, for every computer it knows. A computer says in its hello whether it
is a server, and that is kept with the pairing, so a Bot is not taken for a lead while the server is off.

- Each computer makes one for every project of its own, by itself (`bots::each`, on until the user turns it off in Settings). One the
  user deleted doesn't come back by itself.
- It works where its project is. Nothing is copied or sent elsewhere unless it names another computer for a job.
- A project that is in both places has one of each and shows one: the one the user writes to, else the server's (`unique` in
  `ui/src/manager/model.ts`). A new one for it is made on the server (`ui/src/manager/place.ts`).
- A lead that was named "… Bot" by fridae is called "… lead" from the next start. A name the user gave stays.

One that Grok answers for becomes the user's own with "Run it on my own AI" in its panel (`/api/manager`, action `own`). Its chat,
jobs, routines and name stay, and nothing is deleted at Grok.

## The page

`ui/src/bots`: `page.ts` (state, and when the page is on), `Roster.tsx` (the list, Bots and leads apart), `Wall.tsx` (the Bots' screens, and a line for each lead), `screens.ts`
(small pictures, one asked for after the other, which keep no computer on). The middle is the ordinary chat. The panel on the right
is `ui/src/computer/Computer.tsx`. A paired desktop app shows the master of the server it is paired with. In the sidebar Bots and leads
are two sections as well.

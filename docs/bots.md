# Bots: leads, crews and the master Bot

Three ways to work, each optional and all at once in one app.

1. **Just chats.** A project starts without a Bot. The user talks to its chats directly.
2. **A project lead.** The user adds one Bot to a project. It is that project's captain: it hands work to the project's chats,
   follows them, and answers for them. More Bots in the project are its crew. Any chat can still be talked to directly.
3. **The master Bot.** One Bot above all leads, on the Bots page and nowhere else. The user says what they want; it works out
   which projects have a part in it, tells their leads at the same time, and comes back with one answer.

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

## The page

`ui/src/bots`: `page.ts` (state, and when the page is on), `Roster.tsx` (the list), `Wall.tsx` (the leads' screens), `screens.ts`
(small pictures, one asked for after the other, which keep no computer on). The middle is the ordinary chat. The panel on the right
is `ui/src/computer/Computer.tsx`. A paired desktop app shows the master of the server it is paired with.

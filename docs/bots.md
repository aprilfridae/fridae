# Bots

A Bot is a project manager that you talk to. You say what you need, it hands the work to the project's chats, checks what comes back and reports to you. Coding and other work on the project it does itself only when you tell it to in so many words. That way it is always there for you. Errands in a browser (setting something up in a dashboard, signing up, forms, applications) it does itself, on its own computer. Bots live on a Linux server that runs the headless build of fridae. On a desktop app you have them through a server you are connected to.

Underneath, each Bot is a bot of [OpenMausBot](https://github.com/milind-soni/OpenMausBot) (Apache-2.0). The server sets it up by itself the first time it starts: that fetches Node.js and one fixed version of the program, about 800 MB on disk, and takes under a minute on a fast line. It listens on the server itself only, and you never see its own pages.

## The Bots page

The face button over the sidebar opens it. On top is the Chief of Staff, who knows all your Bots: tell it what you want and it hands the work to the right one and tells you what came of it. It has no computer, and it needs no Bots either: in a project without one it starts ordinary chats, checks what came back and reports to you. Below are the Bots by project. A project without one has **Add Bot** beside it, and the **+** beside a Bot adds another for the same project. Talking to chats directly works as it always did.

New projects get a Bot by themselves. Switch that off in Settings, Computers & Tools, Bots.

## What a Bot runs on

Pick the AI, the model and the effort under the message box, as in any chat. It counts from the next message. Bots use the AIs the server is signed in to.

## A Bot's own computer

With Docker or Podman on the server, each Bot has a Linux desktop of its own with a browser and a terminal. fridae prepares it once in the background, a download of about 450 MB. It is off while you only talk. The Bot turns it on itself when it needs a browser or a program, and it goes off after 20 minutes without work. What is on it stays. A server has room for one for every 2 GB of memory, at most eight.

- The panel beside the chat shows the screen live. **Take control** gives you its mouse and keyboard, and the Bot waits until you hand them back.
- When a page needs a sign-in, a code or a payment, the Bot asks for you with a card. Do it on its screen and press **Done**. What you type there does not go through the chat. A Bot that works for the Chief of Staff asks in its own chat.
- A Bot may install what it needs, with `sudo`, inside its own computer.
- A Bot can do without one: press **Never use one** in the panel, or switch it off when you make the Bot. It then talks and hands out work.
- Deleting a Bot deletes its computer.

Anybody who may use Docker on a machine can become its administrator. That is so without Bots too, but keep it in mind before you give others an account on the server.

## How chats use it

Every chat of a project with a Bot knows that the Bot has a browser. When a chat needs something done on a website, it asks the Bot by itself, goes on with the rest, and gets the answer as a message. The Bot does that in a conversation on the side, so you can go on talking to it. A line in its chat says what it is at, and when it needs you for a sign-in the card is there.

## Jobs, routines and questions

A Bot has fridae's own tools: it starts chats as jobs, hears when one stops, checks what came back and looks at pull requests. Merging, publishing, paying and deleting stay yours to decide. Its jobs are in the card over the message box. What it asks you is a card in its chat.

A Bot's routines are OpenMausBot's own. Ask the Bot to do something every morning, every hour or on certain days, and it sets that up itself. The panel beside its chat lists them: switch one off, run it now or delete it there. What a routine finds is said in the chat. Grok Bot and other bots you connect use the routines of their own apps in the same way. Fridae's Routines page is for ordinary chats and has no part in this.

## When something is wrong

Settings, Computers & Tools, Bots says how the engine and the computers stand. The engine comes back by itself when it ends. Its log is `openmausbot/log.txt` in fridae's data folder on the server.

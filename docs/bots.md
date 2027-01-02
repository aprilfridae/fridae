# Bots

A Bot is a project manager that you talk to. You say what you need, it hands the work to the project's chats, checks what comes back and reports to you. Coding and other work on the project it does itself only when you tell it to in so many words. That way it is always there for you. Errands in a browser (setting something up in a dashboard, signing up, forms, applications) it does itself, on its own computer. Bots live on a Linux server that runs the headless build of fridae. On a desktop app you have them through a server you are connected to.

Underneath, each Bot is a bot of [OpenMausBot](https://github.com/milind-soni/OpenMausBot) (Apache-2.0). The server sets it up by itself the first time it starts: that fetches Node.js and one fixed version of the program, about 800 MB on disk, and takes under a minute on a fast line. It listens on the server itself only, and you never see its own pages.

## The Bots page

The face button over the sidebar opens it. On top is the Chief of Staff, who knows all your Bots: tell it what you want and it hands the work to the right one and tells you what came of it. It has no computer, and it needs no Bots either: in a project without one it starts ordinary chats, checks what came back and reports to you. Below are the Bots by project. A project without one has **Add Bot** beside it, and the **+** beside a Bot adds another for the same project. Talking to chats directly works as it always did.

New projects get a Bot by themselves. Switch that off in Settings, Computers & Tools, Bots.

## What a Bot runs on

Pick the AI, the model, the effort and the account under the message box, as in any chat. It counts from the next message. Bots use the AIs the server is signed in to. An account you pick is for that Bot only. It stays on it, and says so when the account can't be used.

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

## Connected apps

Settings, Connected apps is where you let Bots use your mail, calendar, Slack, Notion and hundreds of others. It is on a server's own page too, and the Bots page leads there. Press an app, pick which Bots may use it, and sign in on its own page. Nothing of it happens outside fridae but the sign-in itself.

- **The first time** you also sign in to [Composio](https://composio.dev), once. It is the service through which OpenMausBot reaches apps, and it keeps their sign-ins. Neither fridae nor a Bot sees a password or an app's token.
- **Which Bots** is yours to say for each app. Nobody has one by itself, also not a Bot that is made later or by another Bot. **Look** lets a Bot read and nothing else. **Look and act** lets it change things too. **Bots** beside an app changes it.
- **Sending and deleting** is asked in the Bot's chat each time, with what it is: sending, posting, sharing, paying, and deleting. Without a yes nothing goes out. Nobody answers in about nine minutes: that is a no.
- **Several accounts** of one app each have a name of yours, such as Work, so that you and the Bot can tell them apart.
- **Sign in again** is there when an app's sign-in has run out. The old account goes once the new one works.
- **Disconnect** asks first, and signs the app out at Composio as well, for everything that uses it there.
- A Bot that lacks an app says so in its chat. One that has other apps already goes on by itself once you connected it and picked it.

What to know:

- Composio's key is in the engine's `config.json` in fridae's data folder on the server, readable by your account only and not encrypted. The programs that Bots run on, and the scripts of their routines, are started so that this file is not there for them, nor are the files at the top of fridae's own private folder. That keeps it from what a Bot reads in its work. It is no wall against a program that sets out to get it: a Bot works under your account, and the engine on this server answers any program of that account. For that, give fridae a server or an account of its own.
- It takes unprivileged user namespaces. Some systems switch those off, Ubuntu from 23.10 among them. There the page says so, and no app can be connected.
- What is asked first goes by what an app's tool is called. One that deletes or sends under a name that says nothing of it is not recognised. Other changes, such as moving an event, are not asked. The card shows the first 400 characters of what is sent.
- What an app may do at most is what its own page asks for. Composio decides that.
- A few apps, X among them, need a developer app of your own at Composio. The page says so when you press one.
- Signing out on the page removes the key there, also from the engine's older copies. Composio lists and ends its own sign-ins at composio.dev.
- Connected apps are for Bots. Ordinary chats don't have them, and give such work to their project's Bot.

The page "App integrations" is gone. What was set up there (programs chats can use, alerts, webhooks and saved website logins) goes on working. Where there is any, Computers & Tools has **Earlier connections** (GitHub & tools on a server's own page), where you try, switch off, change and remove them.

## When something is wrong

Settings, Computers & Tools, Bots says how the engine and the computers stand. The engine comes back by itself when it ends. Its log is `openmausbot/log.txt` in fridae's data folder on the server.

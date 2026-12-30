/* Settings › About › Quick guide. Use the same platform shortcuts as the command palette. */
import { label, labelOf } from "../palette/keys";
export type Row = [string, string, string?, string?];
/* Everything the program can do: [name, one short line, an example to put in the message box (or a page to open),
   and a longer explanation that waits behind "More"]. */
export const GUIDE: [string, Row[]][] = [
  ["Start", [
    ["Plan something new", "It asks about the idea, one question at a time, before building anything.", "This is a new project. Interview me about the idea before building anything, then write PROJECT.md."],
    ["Learn an existing project", "It reads the folder, then writes up how the project works in PROJECT.md.", "Read through this project and write up how it works in PROJECT.md."],
  ]],
  ["Build and test", [
    ["Features and fixes", "Reads the code first, keeps to the project's own conventions, and runs its tests after a change.", "Add a settings page that remembers the theme"],
    ["Run the tests", "Runs the project's tests and the program itself, and fixes what fails.", "Run the tests and fix what fails"],
    ["Images", "Icons, illustrations and UI art, made on your Gemini plan.", "Make an app icon: a paper plane on a soft blue square"],
    ["Get a review", "A separate reviewer looks at finished work with fresh eyes, as a new user would.", "Have a critic review what we just built"],
  ]],
  ["Bigger jobs", [
    ["Full auto", "It never asks for permission, and keeps going until the job is done.", "Build a first working version of this and keep going until it works: ", "Every chat runs in Full auto: every tool and command runs straight away, and nothing asks you to allow it. It still won't spend money, publish, or delete your work unless you asked in the chat."],
    ["Swarm", "In an Antigravity chat, /swarm starts its own team of workers on the job.", "/swarm ", "Type /swarm and the job. Antigravity runs the swarm itself. Its workers and their board show in the panel beside the chat: press a name to see only its lines, or open its chat. What you write on the board goes to the coordinator chat, which passes it on. Other AIs use their own built-in helpers."],
    ["Waiting for you", "Finished work to look at, at the end of the Lead's chat: Approve or Ask for changes.", "", "A project's run puts what waits for you in one box at the end of its Lead's chat (with no Lead, the chat the work came from). A number on a project, on the left, is how many things wait; press it to go there. Each thing is its pictures or clip (press a picture to see it large; the arrow keys go through them), its title, and two buttons: Approve, or Ask for changes, which opens a box to say what should change, and a fresh expert of the same kind redoes it. A to-do only you can do has Done. Pausing a run and its settings are behind the three dots at the top of the Lead's chat."],
    ["Split the work", "Hands parts of a big job to helpers that work at the same time.", "Split this into parallel tasks and build it: ", "It checks each helper's work. Each helper is one line in the chat that started it."],
    ["Knowledge vault", "Manage reference downloads in Settings › Fridae Vault and local skills in Settings › Skills.", "", "Download gets fridae's vault, with no sign-in: skills, and the Roblox guides fridae searches. Pull newest brings in what changed without overwriting yours: a file you never changed is updated; one you changed is left alone or, when both changes fit together, combined. When they clash, fridae asks you here: keep the vault's or keep yours. Keeping the vault's sets yours aside, never deletes it. A skill that overlaps one you have waits for your decision too. To share your own skills and your changes to guides, turn on Share your knowledge, connect GitHub, and look over exactly what will be sent: keys, emails and your computer's username are hidden first, and scripts are shown first. fridae's maintainer reads each one before anyone else gets it."],
  ]],
  ["Safety net", [
    ["Checkpoint", "Before an overnight run the project is committed to git, so it can go back.", "", "In a Roblox game, \"Take a checkpoint\" also saves every script of the place into the project folder."],
    ["Undo the night", "The chat's own Checkpoint saved line puts its files (and for a Roblox game, Studio) back as they were before an overnight run.", "", "An overnight run starts with a checkpoint. Studio must stay open, with the fridae plugin 2.8.0 or newer (an older one blocks Studio's part); the night's files stay in git history."],
    ["Stats", "The bars button in the switch at the bottom left opens Stats: AI usage across every chat, and how your shorts did on each social account.", "", "AI usage has your Claude plan limits (as of its last turn), today's total, and today's use by AI. Gemini, Cursor and OpenCode do not report their limits. Socials has All socials and one page each for YouTube, Instagram and TikTok: views, likes and posts by day, by account, and your top shorts. Connect accounts in Settings › Connections. "],
    ["Your notes", "Use /remember to save a note or /recall to read it.", "", "Shared decisions live in PROJECT.md in the current checkout. Private preferences belong in USER.md. Jobs keep separate progress notes. To find original notes on this computer, open Settings, then General, then Files and notes."],
  ]],
  ["Roblox games", [
    ["Plan a new game", "It asks about the idea, one question at a time, before building anything.", "This is a new game. Interview me about the idea before building anything."],
    ["Learn an existing game", "It reads the open place and the folder, then writes up how the game works.", "Read through this game and write up how it works."],
    ["3D models", "Modelled in Blender, checked from several angles, then placed in Studio.", "Model a street lamp and put it by the spawn"],
    ["Menus and HUDs", "Built from native Roblox UI and checked at phone size.", "Build a shop menu that matches the rest of the UI"],
    ["Visual effects", "Particles, beams and meshes, captured in slow motion to check the timing.", "Make a ground-slam effect with dust and a shockwave"],
    ["Textures", "Type /texture, /particle or /decal and say what it shows.", "/particle soft round glow", "It writes the prompt, you make the image in Gemini, and it cleans it up."],
    ["Icons", "Renders items from the place as icons with clear backgrounds.", "Render icons for everything in ReplicatedStorage.Items"],
    ["Animations", "Poses a rig in Blender and brings the animation into Studio.", "Animate a two-handed sword swing for R15"],
    ["Scripts and systems", "Gameplay code, with saving, security and networking handled properly.", "Add a daily reward that saves between sessions"],
    ["Playtest", "Plays the game with real clicks and key presses and reads the output.", "Playtest the shop and tell me what breaks"],
    ["Play like a new player", "Records a first session: where it got stuck and what was never found.", "Play the first five minutes like a new player and tell me what was confusing"],
    ["Performance", "Frame time, memory and part counts, compared with what a phone can take.", "Check performance in a playtest and tell me what is over budget"],
    ["Check a toolbox model", "Scans a model for hidden or risky scripts before you keep it.", "Check the model I have selected for hidden scripts"],
    ["Balance the numbers", "Simulates prices, rewards and drop rates, and shows where progress stalls.", "Simulate our upgrade prices and tell me where progression stalls"],
    ["Look at the market", "Live player counts and ratings for similar Roblox games.", "Find the most played games like ours and what they do well"],
    ["Sound", "Finds sounds and measures them, so the loud part lands on the action.", "Add sounds to the sword swing and line them up with the hit"],
    ["Shorts", "Turn on Shorts in General or project settings to cut a TikTok, Short or Reel from clips and reference links.", "@promos", "Create a style guide, preview a voiceover and schedule posts from the Shorts panel."],
    ["Undo a turn", "The link under a finished turn takes back what it changed in Studio.", "", "Scripts included. It needs the Studio plugin (Settings › Computers & Tools)."],
  ]],
];
/* How the app itself works, the same way: one short line, the rest behind "More". */
export const CONTROLS: [string, Row[]][] = [
  ["Shortcuts and navigation", [
    ["Search settings", "Use the search above the Settings sections. On small screens, open the sidebar first.", "", "Press " + labelOf("find") + " in Settings to search. Use the arrow keys to select a result and Enter to open it."],
    ["Go to anything (" + labelOf("palette") + ")", "Jump to a chat, project, setting or action.", "", "Press " + labelOf("searchAll") + " to search all chats or " + labelOf("keys") + " to see every shortcut."],
    ["Find in this chat (" + labelOf("find") + ")", "Look for words in the current chat.", "", "Enter moves forward. Shift+Enter moves back. Escape closes the search."],
    ["Changes (" + labelOf("changes") + ")", "Open Chat edits for this conversation. Git, History and Remote cover the whole project."],
    ["Chat notifications", "In the desktop app, open Settings › General to test an alert or turn notifications off."],
    ["Overview", "A live graph of every project, its chats and its experts (Overview in the sidebar).", "", "In the graph a square is a project, a dot a chat, and a small dot an expert tied to its Lead; what is working is bright. Around each project its code map hangs as faint points: its files, tied where one uses another, and in a Roblox game each remote, tied to the scripts that fire and answer it; point at one for its name. Ask a chat for a code map to create or refresh it. Overview shows the last saved map. Press a project to open its Lead's chat, a chat or an expert to open it; drag to arrange, scroll to zoom, double-click to fit. What needs you is at the end of the Lead's chat. This page opens first when a project has a run going or something waits for you."],
  ]],
  ["Projects and chats", [
    ["Projects, on the left", "A number means that many things wait for you; a pulsing dot means agents are working.", "", "Press the number to see what waits, at the end of the project's chat. Right-click a project (or press the button that shows on its row, or Shift+F10) to rename it, open its folder or delete it. Renaming changes the name fridae shows, not the folder. Deleting asks once. Then its folder goes to the Trash or Recycle Bin, and its chats and its Bot go with it, on each computer it is on. New project makes a folder for any project; mark it a Roblox game to add Roblox Studio and the Roblox tools. Chats that belong to no project sit under No project."],
    ["Chat, Shorts", "Use Chat for project work. Turn on Shorts for any project from its settings."],
    ["Rename a chat", "Open the project name at the top and choose Project settings. Select the title beside Current chat.", "", "Enter saves the name. Escape cancels. For chats outside a project, open Chat settings."],
    ["Project details", "Use the pull tab to open the project folder, PROJECT.md and project settings. Git history is in Changes."],
    ["The + in the message box", "Adds images, documents or video clips. Pasting or dropping them does the same."],
  ]],
  ["AIs and accounts", [
    ["The AI and model button", "Which AI and model this chat uses, and how much effort it puts in.", "", "You can switch at any time: a chat that has started carries on with the other AI, which is handed the chat so far (your messages and its replies) with your next message. When the chat is long, its older part goes as a short summary, written by the chat's own AI on your own account: the AI the chat is leaving, or the one it goes to when the first has run out. When your account gets close to its limit, the summary is written ahead, once, so a switch is ready straight away. Common keys and passwords are masked where recognised. A Cursor or OpenCode model carries its own effort, so none is set for those. It applies from your next message. An AI that is not signed in says so there, with a Sign in button (OpenCode: \"Free models only\", until fridae's OpenCode is signed in). Sign in opens the tool's usual sign-in: your Claude account, your Cursor account, your Google account. If you use an API key, a company gateway or an Enterprise plan, sign in in the tool itself instead."],
    ["More accounts", "Choose a provider in Settings › AIs to install it, sign in or add a supported account.", "", "When the account a chat is on runs out of usage, the chat carries on with the next one that has usage left, by itself: a new conversation there, handed the chat so far, and your message is sent again. One line in the chat says so, and the account is shown beside the model. They are used in the order of the list in Settings, your own account first, and new chats use your own account again once it is back. Add account signs you in with the tool's usual sign-in, kept in a folder of fridae's own: your own sign-in is never changed. Sign in to each with another account (sign out of the last one in your browser first), or it adds no usage. On an added Gemini account a command the agent runs sees that folder as its home, so your own keys and logins for other tools are not there. An added Gemini account keeps its sign-in in a keychain of its own, which fridae makes in that folder and opens by itself: your Mac's own keychain is not used for it and is never changed."],
    ["Full auto", "All chats run in Full auto. Image generation controls are under Settings › AIs › API keys and images."],
    ["Sending while it works", "In Settings › General, choose Queue to wait for the current turn or Steer to redirect it.", "", "Press " + label("mod+enter") + " to use the other option for one message."],
    ["Experts in a chat", "Each expert is a chat of its own, listed under the chat that started it in the sidebar.", "", "The arrow beside that chat shows or hides its experts; each row says who it is, what for, whether it is working and its AI. Those that have not worked for half an hour are behind one line (\"12 earlier\"); press it to see them. Press an expert to read its chat (read only; Stop is there while it works). In the chat that started it, one line marks where it began and opens it too. You never need to talk to them: the agent you talk to does."],
  ]],
  ["App settings", [
    ["The amber dot (bottom left)", "Something is not connected. Press it to see what, in Settings."],
    ["Selected in Studio", "In a Roblox game, with the Studio plugin connected, the agent is told what you have selected.", "", "The message box shows it, so \"this\" means that."],
    ["Text size", "Adjust the size under Settings › Appearance. Press " + label("mod+0") + " to reset it."],
    ["API keys on this computer", "Open Settings › AIs › API keys and images to allow environment keys. This is off by default.", "", "An AI signed in with your plan is never billed to an API key set on this computer (such as ANTHROPIC_API_KEY). Turn it on if you sign in with a key or a company gateway; a failed sign-in says so when such a key is set. OpenCode never gets these keys, whatever the switch says: each would add a provider billed to it; sign in to OpenCode in Settings instead."],
    ["Settings changed mid-turn", "A change in Settings reaches a working agent from its next turn.", "", "This goes for the paid Gemini textures switch and the Blender path: a turn already running keeps what it started with (turning paid textures off mid-turn still lets that turn's textures be billed)."],
    ["Settings put back", "If the settings file changes without fridae, it puts the risky settings back and says which.", "", "fridae keeps a copy of the settings that let agents do more or cost money (allowed programs, API key switches, the Gemini key, games, the Studio plugin link, the model picked for OpenCode) outside every folder an agent is given. If you changed the file yourself, the notice at start offers to use the file's settings instead."],
  ]],
];

Remote control on the page (machine chip, pairing, other computers' chats and projects), against a stand-in app on 127.0.0.1:8798:

    sh tests/remote-page/run.sh    # this checkout's ui/ (or name another); prints PASS/FAIL counts; output and screenshots in H:/rust/tmp/rvwork-remote

Other things the stand-in can do, each turned on by its own setting: `MOCK_ASKS=1` has a computer ask to connect to
each paired one (the "Old laptop wants to connect" cards), and `MOCK_COPY_MS=6000` makes a chat's move copy its
project's files slowly, so the copy's progress shows on the computer chip.

The stand-in app also answers Overview's Knowledge map (`/api/knowledge-graph`, `/api/knowledge-note`,
`/api/knowledge-open`) with a few dozen notes in their categories and sections (and a few skills). To see the map
with a big vault, start it with `MOCK_KNOWLEDGE=1500` for that many made-up notes, or `MOCK_KNOWLEDGE=vault` for the
checkout's own `vault/` folder read by the server's rules (category = top folder, section = the folder below without
its number, `<Category>/Skills/<skill>/SKILL.md` a skill, `Roblox/Games/<Game>/` a game's notes; `_tools`, `_data`
and dot folders skipped), plus two made-up games (Obby Rush, Castle) and two made-up categories (Writing, Art and
assets) with sections. `/api/skills` carries the one-time `sorted` line until the page posts `sorted_seen`.

On a Mac, to look at it by hand: `MOCK_UI="$PWD/ui" MOCK_KNOWLEDGE=vault .venv/bin/python tests/remote-page/mock.py 8811`,
then open http://127.0.0.1:8811/, Overview, Knowledge. In the console, `fridae.overview.knowledge(true, "settle")`
brings the layout to rest at once and lists the clusters and the names shown.

Settings › Connections, one computer at a time: `MOCK_UI="$PWD/ui" MOCK_ACCOUNTS=1 .venv/bin/python
tests/remote-page/mock.py 8821`, then open Settings › Connections (`fridae.windows.openSetup("connections")` in the
console). Three paired computers: Desktop (Claude with an added account, Gemini signed in), dockert1 (a Linux server
with everything signed out) and Studio laptop (offline). + Add account on Desktop's Claude starts the new account's
sign-in the link way; paste anything without "bad" in it and it signs in two seconds later. This computer's own + Add
account starts one that waits (the desktop way); Cancel ends it.

The README's pictures: `MOCK_UI="$PWD/ui" MOCK_DEMO=1 MOCK_KNOWLEDGE=vault .venv/bin/python tests/remote-page/mock.py 8821`
(made-up projects and chats; a message sent in a chat is answered with steps and a reply), then, in
`tests/remote-page/clips/`, `node chat.mjs` (or `map.mjs`, `settings.mjs`, `palette.mjs`) records into `out/f-*`,
and `../../../.venv/bin/python film.py out/f-chat out/chat.webp chat --start 0.2 --quality 72` makes the clip
(`map.webp` from `out/f-map` with scene `mapview`). `node stills.mjs` takes the stills. Start the mock again before
each recording, so each one begins from the same chats. DEVELOPING.md says how the camera works.

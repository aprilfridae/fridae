Remote control on the page (machine chip, pairing, other computers' chats and projects), against a stand-in app on 127.0.0.1:8798:

    sh tests/remote-page/run.sh H:/fridae-remote-page/ui    # prints PASS/FAIL counts; output and screenshots in H:/rust/tmp/rvwork-remote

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

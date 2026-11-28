Remote control on the page (machine chip, pairing, other computers' chats and projects), against a stand-in app on 127.0.0.1:8798:

    sh tests/remote-page/run.sh H:/fridae-remote-page/ui    # prints PASS/FAIL counts; output and screenshots in H:/rust/tmp/rvwork-remote

The stand-in app also answers Overview's Knowledge map (`/api/knowledge-graph`, `/api/knowledge-note`,
`/api/knowledge-open`) with a few dozen notes in their groups. To see the map with a big vault, start it with
`MOCK_KNOWLEDGE=1500` for that many made-up notes.

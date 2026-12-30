#!/usr/bin/python3
"""Finished work reaches main through a pull request: the real headless app with a local, offline Claude CLI stand-in
(this same file) and a project that is not on GitHub.

    python3 tests/pull_requests.py /path/to/fridae-headless          runs the checks
    python3 tests/pull_requests.py /path/to/fridae-headless --stay   leaves the app running to look at (Ctrl+C ends it)
"""
import json
import os
from pathlib import Path
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import traceback
import urllib.request

ENV = dict(GIT_AUTHOR_NAME="Example", GIT_AUTHOR_EMAIL="test@example.invalid",
           GIT_COMMITTER_NAME="Example", GIT_COMMITTER_EMAIL="test@example.invalid")


def eventually(condition, what="", seconds=20):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(.05)
    raise AssertionError("Timed out waiting for " + (what or "a condition"))


def request(url, headers, body):
    req = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(req, timeout=30) as response:
        return json.load(response), response.headers


def git(where, *args):
    return subprocess.check_output(["git", *args], cwd=where, env=os.environ | ENV, text=True).strip()


# ------------------------------------------------------------------ the stand-in for a chat's AI

def tools():
    config = json.loads(Path(sys.argv[sys.argv.index("--mcp-config") + 1]).read_text())["mcpServers"]
    headers = {"Authorization": "Bearer " + os.environ["FRIDAE_MCP_KEY"],
               "Content-Type": "application/json", "Accept": "application/json, text/event-stream"}

    def rpc(method, **params):
        result, response = request(config["fridae"]["url"], headers, dict(jsonrpc="2.0", id=1, method=method, params=params))
        headers["Mcp-Session-Id"] = response["Mcp-Session-Id"]
        return result["result"]

    rpc("initialize", protocolVersion="2025-06-18", clientInfo=dict(name="fixture", version="1"), capabilities={})
    return lambda **args: rpc("tools/call", name="pull_request", arguments=args)


def client(home):
    said = sys.stdin.readline() if "--input-format" in sys.argv else sys.stdin.read()
    here = Path.cwd()
    told = "".join(Path(sys.argv[i + 1]).read_text() for i, a in enumerate(sys.argv) if a.startswith("--append-system-prompt-file"))
    assert "WORK REACHES `main` THROUGH A PULL REQUEST" in told, told
    assert here.is_relative_to(home / "work" / "trees"), here
    pull = tools()
    if "conflicts with main in" in said:
        # An explicit follow-up from a user or Bot can still update this branch.
        clash = subprocess.run(["git", "merge", "-q", "main"], cwd=here, env=os.environ | ENV)
        assert clash.returncode == 1 and "<<<<<<<" in (here / "sword.luau").read_text()
        (here / "sword.luau").write_text("shine = true\nrust = true\n")
        git(here, "commit", "-qam", "Bring main in: it shines and rusts")
        settled = pull(action="open")
        assert not settled["isError"], settled
        return f"Settled. Pull request #{settled['structuredContent']['number']} is {settled['structuredContent']['stands'].lower()}."
    job = re.findall(r"job:(\w+)", said)[-1]  # (a handed-over conversation holds the earlier ones too)
    if job == "merge":
        done = pull(action="merge")
        assert not done["isError"], done
        return done["structuredContent"]["result"]
    name, text, title = {
        "shine": ("sword.luau", "shine = true\n", "Make the sword shine"),
        "rust": ("sword.luau", "shine = false\n", "Let the sword rust"),
        "axe": ("axe.luau", "sharp = true\n", "Add an axe"),
        "axe2": ("axe.luau", "sharp = true\nheavy = true\n", "Make the axe heavy"),
    }[job]
    if job == "axe":
        assert (here / "sword.luau").read_text() == "shine = true\nrust = true\n", "a new worktree starts from the merges"
    (here / name).write_text(text)
    git(here, "add", name)
    git(here, "commit", "-qm", title)
    opened = pull(action="open", title=title, body="**Changed:** " + name + "\n\n**Checked:** read it back.")
    assert not opened["isError"], opened
    facts = opened["structuredContent"]
    assert facts["keptIn"] == "Fridae" and facts["base"] == "main", facts
    return f"{title}: done. It is pull request #{facts['number']}, {facts['stands'].lower()}."


def cli():
    if "-p" not in sys.argv:
        print("2.1.99")
        return
    if "--append-system-prompt-file" not in sys.argv:
        return  # the app asking which models there are, not a chat's turn
    home = Path(__file__).resolve().parents[2]
    try:
        reply = client(home)
        message = dict(role="assistant", content=[dict(type="text", text=reply)])
        print(json.dumps(dict(type="assistant", message=message)), flush=True)
        print(json.dumps(dict(type="result", subtype="success", is_error=False, result=reply)), flush=True)
    except Exception:
        (home / f"failure-{os.getpid()}").write_text(traceback.format_exc())
        raise


# ------------------------------------------------------------------------------------ the app

def run(server, home, stay):
    repo = home / "Sword Game"
    repo.mkdir()
    env = dict(PATH=f"{home}/.local/bin:/usr/bin:/bin", HOME=str(home), LANG="C.UTF-8",
               RBXKIT_WORK=str(home / "work"), XDG_DATA_HOME=str(home / ".local/share"),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_CACHE_HOME=str(home / ".cache"),
               FRIDAE_WORKTREE_CLEANUP_SECS="5")
    (home / ".local/bin").mkdir(parents=True)
    shutil.copyfile(__file__, home / ".local/bin/claude").chmod(0o700)
    git(repo, "init", "-q", "-b", "main")
    (repo / "README.md").write_text("# Sword Game\n")
    git(repo, "add", ".")
    git(repo, "commit", "-qm", "Start the game")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    cmd = [server, "--web-host", "127.0.0.1", "--web-port", str(port)]
    with subprocess.Popen(cmd, cwd=home, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
        try:
            def token():
                raw = subprocess.run([server, "--web-url"], cwd=home, env=env, capture_output=True, text=True, timeout=5)
                return re.search(r"[?&]t=([a-f0-9]+)", raw.stdout)

            headers = {"X-Token": eventually(token, "the app")[1], "Content-Type": "application/json"}

            def api(route, **body):
                return request(f"http://127.0.0.1:{port}/api/{route}", headers, body)[0]

            def failures():
                return "\n".join(f.read_text() for f in home.glob("failure-*"))

            def state(chat):
                return api("chat-tree", agent=chat, action="pull_state")

            def ask(chat, text):
                assert api("send", agent=chat, text=text).get("ok", True)

            def chat(text):
                made = api("new", project=str(repo), ai="claude", tree=True)
                ask(made["agent"], text)
                return made["agent"]

            def request_of(who, number, step="ready"):
                def look():
                    assert not failures(), failures()
                    v = state(who)
                    p = v.get("pull") or {}
                    return v if p.get("number") == number and p.get("step") == step else None
                return eventually(look, f"#{number} to be {step}")

            assert api("project", action="add", path=str(repo))["ok"]
            # two chats at once on the same file: each ends in a request of its own, and main has nothing of either
            one, two = chat("Make the sword shine job:shine"), chat("Let the sword rust job:rust")
            eventually(lambda: failures() or all((state(c).get("pull") or {}).get("state") == "open" for c in (one, two)), "both requests", 40)
            assert not failures(), failures()
            first, second = (state(c)["pull"]["number"] for c in (one, two))
            assert sorted([first, second]) == [1, 2]
            assert not (repo / "sword.luau").exists()
            # (Fridae keeps the project's board in .fridae)
            assert git(repo, "status", "--porcelain", "--", ".", ":(exclude).fridae") == "", git(repo, "status", "--porcelain")
            assert api("pulls", project=str(repo), action="list")["open"] == 2
            if stay == "open":
                return hold(api, port, headers, one, two)
            # the user merges the first from its chat's branch menu
            merged = api("chat-tree", agent=one, action="pull_merge")
            assert merged["ok"] and merged["pull"]["state"] == "merged", merged
            assert (repo / "sword.luau").read_text() == "shine = true\n"
            assert git(repo, "log", "-1", "--format=%s") == f"Merge #{first}: Make the sword shine"
            # the other conflicts now, says where, and stays out of main
            clash = request_of(two, second, "conflicts")["pull"]
            assert clash["conflicts"] == ["sword.luau"], clash
            refused = api("chat-tree", agent=two, action="pull_merge")
            assert not refused["ok"] and "conflicts with main in sword.luau" in refused["error"], refused
            # asked to, its chat brings main in; then it can go in too
            ask(two, f"Pull request #{second} conflicts with main in sword.luau. Bring main into your branch and settle it.")
            assert request_of(two, second)["pull"]["title"] == "Let the sword rust"
            assert api("pulls", project=str(repo), action="merge", number=second)["ok"]
            assert (repo / "sword.luau").read_text() == "shine = true\nrust = true\n"
            # its worktree goes with the merge, and the chat's next message starts a fresh one from it
            eventually(lambda: state(one)["state"]["wanted"] and not state(one)["state"]["tree"], "the merged worktree to go", 40)
            ask(one, "Now an axe job:axe")
            third = eventually(lambda: failures() or (state(one).get("pull") or {}).get("number"), "the next request")
            assert third == 3, third
            assert state(one)["state"]["tree"]["branch"].startswith("fridae/now-an-axe")
            eventually(lambda: not state(one)["status"]["changes"], "the turn to end")
            # more work goes to the same request; told to, the chat's AI merges it
            time.sleep(1)
            ask(one, "Heavier job:axe2")
            eventually(lambda: failures() or state(one)["pull"]["title"] == "Make the axe heavy", "the same request to be updated")
            assert state(one)["pull"]["number"] == 3 and state(one)["pull"]["commits"] == 2
            time.sleep(1)
            ask(one, "Merge it job:merge")
            eventually(lambda: failures() or (repo / "axe.luau").exists(), "the AI's merge")
            assert not failures(), failures()
            assert (repo / "axe.luau").read_text() == "sharp = true\nheavy = true\n"
            merges = git(repo, "log", "--merges", "--first-parent", "--format=%s", "main").splitlines()
            assert merges == ["Merge #3: Make the axe heavy", f"Merge #{second}: Let the sword rust", f"Merge #{first}: Make the sword shine"], merges
            if stay:
                hold(api, port, headers, one, two)
        finally:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(15)
            except subprocess.TimeoutExpired:
                proc.kill()


def hold(api, port, headers, one, two):
    print(json.dumps(dict(url=f"http://127.0.0.1:{port}/?t={headers['X-Token']}", chats=[one, two])), flush=True)
    try:
        while True:
            time.sleep(1)
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    if Path(sys.argv[0]).name == "claude":
        cli()
    else:
        server = str(Path(sys.argv[1]).resolve())
        stay = "open" if "--stay-open" in sys.argv else "--stay" in sys.argv
        with tempfile.TemporaryDirectory(prefix="fridae-pulls-", ignore_cleanup_errors=True) as folder:
            run(server, Path(folder).resolve(), stay)
        print("Pull request flow passed.")

#!/usr/bin/python3
"""Linux headless smoke test. The same file doubles as the local, offline Claude CLI fixture."""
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


def eventually(condition, seconds=15):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = condition()
        if value:
            return value
        time.sleep(.05)
    raise AssertionError("Fixture timed out")


def request(url, headers, body):
    req = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(req, timeout=30) as response:
        return json.load(response), response.headers


def client(home):
    line = sys.stdin.readline() if "--input-format" in sys.argv else sys.stdin.read()
    config = Path(sys.argv[sys.argv.index("--mcp-config") + 1])
    servers = json.loads(config.read_text())["mcpServers"]
    mode = (home / "mode").read_text()
    if "task-alpha" in line or "task-beta" in line:
        # Verify both ways a worker can reach the filesystem.
        assert Path(servers["rbxkit"]["env"]["RBXKIT_PROJECT"]) == Path.cwd()
        assert Path.cwd().is_relative_to(home / "work" / "trees")
        name = "alpha" if "task-alpha" in line else "beta"
        assert "task-" + name in line
        assert Path("song.txt").read_text() == ("lead edit" if mode == "nested" else "chorus")
        assert Path("mix.txt").read_text() == "mix"
        assert not Path(".env").exists()
        assert not Path("ignored.txt").exists()
        Path("song.txt").write_text(name)
        (home / name).touch()
        # This barrier fails if the app runs workers sequentially.
        eventually(lambda: (home / "release").exists(), 30)
        return name + " complete"

    assert "worktree_swarm" in line
    headers = {"Authorization": "Bearer " + os.environ["FRIDAE_MCP_KEY"],
               "Content-Type": "application/json", "Accept": "application/json, text/event-stream"}
    if mode == "deferred":
        headers["fridae-tool-exposure"] = "deferred-proxy"
    url = servers["fridae"]["url"]
    assert url.startswith("http://127.0.0.1:")

    def rpc(method, **params):
        result, response = request(url, headers, dict(jsonrpc="2.0", id=1, method=method, params=params))
        headers["Mcp-Session-Id"] = response["Mcp-Session-Id"]
        return result["result"]

    rpc("initialize", protocolVersion="2025-06-18", clientInfo=dict(name="fixture", version="1"), capabilities={})
    listing = [x["name"] for x in rpc("tools/list")["tools"]]
    if mode == "deferred":
        assert "tool_search" in listing
        search = rpc("tools/call", name="tool_search", arguments={"query": "worktree_swarm"})
        assert "worktree_swarm" in str(search["structuredContent"])
    else:
        assert "worktree_swarm" in listing

    def call(**args):
        params = dict(name="worktree_swarm", arguments=args)
        if mode == "deferred":
            params = dict(name="tool_call", arguments=params)
        return rpc("tools/call", **params)

    tasks = [dict(title="Mix", message="task-" + name) for name in ("alpha", "beta")]
    target = {}
    if mode == "external":
        listing = rpc("tools/call", name="project_list", arguments={})["structuredContent"]["projects"]
        target = {"projectId": next(p["projectId"] for p in listing if p["name"] == "project")}
    bad = [tasks[0], dict(tasks[1], modelSelection=dict(ai="claude", account="missing"))]
    assert call(action="start", tasks=bad, clientRequestId="bad", **target)["isError"]
    assert not (home / "alpha").exists()
    if mode == "changing":
        # Change an untracked file after the first copy, before the second transfer.
        (home / "change-between-copies").touch()
        failed = call(action="start", tasks=tasks, clientRequestId="changing")
        assert failed["isError"] and "checkout changed" in failed["content"][0]["text"], failed
        assert (home / "project/mix.txt").read_text() == "fix"
        assert not (home / "alpha").exists() and not (home / "beta").exists()
        (home / "change-between-copies").unlink()
        (home / "project/mix.txt").write_text("mix")
    args = dict(action="start", tasks=tasks, clientRequestId="trial", **target)
    start = call(**args)["structuredContent"]
    assert call(**args)["structuredContent"] == start
    assert start["sourceFolder"] == (home / "source").read_text()
    swarm = start["swarmId"]
    assert not call(action="status", swarmId=swarm)["structuredContent"]["done"]
    assert call(action="wait", timeoutMs=0, swarmId=swarm)["structuredContent"]["timedOut"]
    eventually(lambda: (home / "alpha").exists() and (home / "beta").exists())
    if mode == "stop":
        call(action="stop", swarmId=swarm)
    else:
        (home / "release").touch()
    report = call(action="wait", timeoutMs=20000, swarmId=swarm)["structuredContent"]
    (home / "result.tmp").write_text(json.dumps(report))
    (home / "result.tmp").rename(home / "result")
    return "lead finished"


def cli():
    if "-p" not in sys.argv:
        print("2.1.99")
        return
    home = Path(__file__).resolve().parents[2]
    try:
        reply = client(home)
        message = dict(role="assistant", content=[dict(type="text", text=reply)])
        print(json.dumps(dict(type="assistant", message=message)), flush=True)
        print(json.dumps(dict(type="result", subtype="success", is_error=False, result=reply)), flush=True)
    except Exception:
        (home / f"failure-{os.getpid()}").write_text(traceback.format_exc())
        raise


def run(server, home, mode):
    repo = home / "project"
    repo.mkdir()
    env = dict(PATH=f"{home}:/usr/bin:/bin", HOME=str(home), LANG="C.UTF-8",
               RBXKIT_WORK=str(home / "work"), XDG_DATA_HOME=str(home / ".local/share"),
               XDG_CONFIG_HOME=str(home / ".config"), XDG_CACHE_HOME=str(home / ".cache"))
    tools = home / ".local/bin"
    tools.mkdir(parents=True)
    shutil.copyfile(__file__, tools / "claude").chmod(0o700)
    if mode == "changing":
        # Git hooks are disabled. Use a test-local Git wrapper to place the edit
        # exactly between copies, without relying on timing.
        wrapper = tools / "git"
        wrapper.write_text("""#!/bin/sh
case " $* " in
  *" worktree add "*)
    if test -e "$HOME/change-between-copies"; then
      if test -e "$HOME/first-copy"; then
        printf fix > "$HOME/project/mix.txt"
      else
        touch "$HOME/first-copy"
      fi
    fi
    ;;
esac
exec /usr/bin/git "$@"
""")
        wrapper.chmod(0o700)
    (home / "mode").write_text(mode)

    def git(*args):
        cmd = ["git", "-c", "user.name=Example", "-c", "user.email=test@example.invalid", *args]
        return subprocess.check_output(cmd, cwd=repo, env=env, text=True).strip()

    git("init", "-q", "-b", "main")
    (repo / ".gitignore").write_text("ignored.txt\n")
    (repo / "song.txt").write_text("verse")
    git("add", ".")
    git("commit", "-qm", "Base")
    (repo / "song.txt").write_text("bridge")
    git("add", "song.txt")
    (repo / "song.txt").write_text("chorus")
    (repo / "mix.txt").write_text("mix")
    (repo / ".env").write_text("dummy")
    (repo / "ignored.txt").write_text("ignored")
    chatdir = home / "work/chats"
    chatdir.mkdir(parents=True)
    cid = "c12345-1"
    events = [dict(kind="user", text="Mix"), dict(kind="text", text="Ready"), dict(kind="done")]
    chat = dict(id=cid, name="Mix", ai="claude", project=str(repo), events=events, updated=time.time())
    if mode == "external":
        del chat["project"]
    (chatdir / (cid + ".json")).write_text(json.dumps(chat))
    (chatdir / "_open.txt").write_text(cid + "\n")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    cmd = [server, "--web-host", "127.0.0.1", "--web-port", str(port)]
    with subprocess.Popen(cmd, cwd=home, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) as proc:
        try:
            def token():
                raw = subprocess.run([server, "--web-url"], cwd=home, env=env, capture_output=True, text=True, timeout=5)
                return re.search(r"[?&]t=([a-f0-9]+)", raw.stdout)

            headers = {"X-Token": eventually(token)[1], "Content-Type": "application/json"}
            api = f"http://127.0.0.1:{port}/api/"
            assert request(api + "project", headers, dict(action="add", path=str(repo)))[0]["ok"]
            source = repo
            base = "main"
            if mode == "nested":
                moved, _ = request(api + "chat-tree", headers, dict(action="move", agent=cid))
                tree = moved["state"]["tree"]
                source, base = Path(tree["folder"]), tree["branch"]
                (source / "song.txt").write_text("lead edit")
            (home / "source").write_text(str(source))
            body = dict(agent=cid, text="/swarm Mix on separate worktrees")
            assert request(api + "send", headers, body)[0]["ok"]
            eventually(lambda: (home / "result").exists() or list(home.glob("failure-*")), 45)
            for failure in home.glob("failure-*"):
                raise AssertionError(failure.read_text())
            result = json.loads((home / "result").read_text())
            workers = result["workers"]
            assert result["done"] and len(workers) == 2
            assert len({w["branch"] for w in workers}) == 2
            assert git("worktree", "list", "--porcelain").count("worktree ") == 3 + int(mode == "nested")
            assert len(git("branch", "--list", "fridae/*").splitlines()) == 2 + int(mode == "nested")
            if mode == "nested":
                assert (source / "song.txt").read_text() == "lead edit"
            assert {Path(w["folder"], "song.txt").read_text() for w in workers} == {"alpha", "beta"}
            for w in workers:
                folder = Path(w["folder"])
                assert w["base"] == base
                assert git("-C", folder, "branch", "--show-current") == w["branch"]
                assert git("-C", folder, "show", ":song.txt") == "bridge"
                if mode == "stop":
                    assert w["status"] == "stopped", w
                else:
                    assert w["status"] == "ok" and w["report"] == (folder / "song.txt").read_text() + " complete"
            assert (repo / "song.txt").read_text() == "chorus"
            assert git("show", ":song.txt") == "bridge"
            print(mode, "passed", flush=True)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()


if __name__ == "__main__":
    if Path(__file__).name == "claude":
        cli()
    else:
        # The parent runner may have blocked TERM. The server and worker fixtures
        # must be able to receive it to test cancellation and shut down cleanly.
        signal.pthread_sigmask(signal.SIG_UNBLOCK, [signal.SIGTERM])
        for scenario in ("direct", "deferred", "stop", "external", "nested", "changing"):
            with tempfile.TemporaryDirectory(prefix="fridae-swarm-") as directory:
                run(Path(sys.argv[1]).resolve(), Path(directory), scenario)

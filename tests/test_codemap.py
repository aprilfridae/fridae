"""The code map (rbxcodemap.py): the Luau cleaner, the Roblox links and a small build.

  python -m unittest tests.test_codemap
"""
import json, os, shutil, sys, tempfile, unittest

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxcodemap as cm

try:
    import tree_sitter_lua
    from tree_sitter import Language, Parser
    LUA = Parser(Language(tree_sitter_lua.language()))
except Exception:  # the reader is part of Graphify; without it only the text checks run
    LUA = None

LUAU = '''--!strict
local Players = game:GetService("Players")
export type Stone = {
\tid: string,
\tskips: number?,
}
type Pair<T> = { a: T, b: T }
local count: number = 0
local function add<T>(xs: { T }, x: T): { T }
\ttable.insert(xs, x)
\treturn xs
end
function Stone.new(id: string, ...: any): Stone
\tlocal s = { id = id } :: Stone
\tcount += 1
\tlocal label = `stone {id}`
\tlocal big = if count > 3 then "big" elseif count > 1 then "mid" else "small"
\tfor i: number = 1, 3 do
\t\tif i == 2 then continue end
\tend
\treturn s
end
local cb: (number) -> () = function(n: number) print(n) end
@native
local function fast(x: number): number return x * 2 end
return Stone
'''


def parses(src):
    return not LUA.parse(src.encode()).root_node.has_error


class CleanLuau(unittest.TestCase):
    def test_lines_stay_put(self):
        out = cm.clean_luau(LUAU)
        self.assertEqual(out.count("\n"), LUAU.count("\n"))
        for want in ("local function add", "function Stone.new", "table.insert(xs, x)", "return Stone"):
            line = next(i for i, l in enumerate(LUAU.split("\n")) if want in l)
            self.assertIn(want, out.split("\n")[line])

    def test_luau_only_parts_go(self):
        out = cm.clean_luau(LUAU)
        for gone in ("export type", "Pair<T>", ": number", "<T>", ":: Stone", "+=", "`", "continue", "@native", "->"):
            self.assertNotIn(gone, out)
        self.assertIn("count = 0 + 1", out)
        self.assertIn("and \"big\" or count > 1 and \"mid\" or \"small\"", out.replace("  ", " ").replace("  ", " "))
        self.assertIn("break", out)

    @unittest.skipIf(LUA is None, "no Lua reader")
    def test_the_lua_reader_reads_it(self):
        self.assertFalse(parses(LUAU), "the plain Lua reader should stop at Luau")
        self.assertTrue(parses(cm.clean_luau(LUAU)))

    def test_method_colons_and_strings_kept(self):
        src = 'local x = obj:Method("a: b") -- c: d\nlocal y = t.k:Other()\n'
        self.assertEqual(cm.clean_luau(src), src)

    @unittest.skipIf(LUA is None, "no Lua reader")
    def test_found_in_review(self):
        # '>=' straight after a generic closes it (it once blanked the rest of the file)
        src = "local x: Array<number>= {}\nlocal function f()\n  return 1\nend\nreturn f\n"
        out = cm.clean_luau(src)
        self.assertIn("return f", out)
        self.assertTrue(parses(out), out)
        out = cm.clean_luau("type T<A>= {A}\nreturn 1\n")
        self.assertNotIn("type", out)
        # 'continue' as a name stays a name; plain Lua's goto and labels stay as they are
        src = "local continue = false\nif continue then print(continue) end\nreturn continue\n"
        self.assertEqual(cm.clean_luau(src), src)
        src = "for i = 1, 3 do\n  if i == 2 then goto continue end\n  print(i)\n  ::continue::\nend\n"
        self.assertEqual(cm.clean_luau(src), src)
        self.assertIn("then break end", cm.clean_luau("for i = 1, 3 do\n  if i == 2 then continue end\nend\n"))
        # a statement if..else inside a function inside an if-expression keeps its own else
        src = "local f = if c then function() if d then return 1 else return 2 end end else nil\n"
        out = cm.clean_luau(src)
        self.assertTrue(parses(out), out)
        self.assertIn("return 1 else return 2", out)
        # backtick strings over several lines, and backticks inside one's {}
        for src in ("local s = `a\nb`\nreturn s\n", "local s = `x {`inner`} y`\nreturn s\n", "local s = `n={n + 1}`\nreturn s\n"):
            out = cm.clean_luau(src)
            self.assertEqual(out.count("\n"), src.count("\n"))
            self.assertTrue(parses(out), out)

    def test_never_breaks_a_file(self):
        for src in ("", "local", "type", "function(", "local x: {", "`unclosed", "--[[ open", "x = if a then"):
            self.assertEqual(cm.clean_luau(src).count("\n"), src.count("\n"))


def write(root, rel, text):
    p = os.path.join(root, rel)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, "w", encoding="utf-8") as f:
        f.write(text)


GAME = {
    "src/ReplicatedStorage/Shared/Config.luau": "return { speed = 3 }\n",
    "src/ReplicatedStorage/Shared/Math/init.luau": "local Config = require(script.Parent.Config)\nreturn {}\n",
    "src/StarterGui/HUD/SkipUI.luau": "return {}\n",
    "src/StarterGui/HUD/HUDController.client.luau": (
        'local ReplicatedStorage = game:GetService("ReplicatedStorage")\n'
        'local player = game:GetService("Players").LocalPlayer\n'
        'local hud = player:WaitForChild("PlayerGui"):WaitForChild("HUD")\n'
        'local UI = require(hud:WaitForChild("SkipUI"))\n'
        'local Shared = ReplicatedStorage:WaitForChild("Shared")\n'
        'local Config = require(Shared:WaitForChild("Config"))\n'
        'local MathMod = require(ReplicatedStorage.Shared.Math)\n'
        'local remotes = ReplicatedStorage:FindFirstChild("Remotes")\n'
        'local throw = remotes and remotes:FindFirstChild("Throw")\n'
        'throw:FireServer(1)\n'
        '(remotes:WaitForChild("Buy") :: RemoteFunction):InvokeServer()\n'),
    "src/ServerScriptService/Game/Main.server.luau": (
        'local function remote(kind: string, name: string) return Instance.new(kind) end\n'
        'local Throw: RemoteEvent = remote("RemoteEvent", "Throw")\n'
        'local Buy = remote("RemoteFunction", "Buy")\n'
        'local Data = require(script.Parent.Data)\n'
        'Throw.OnServerEvent:Connect(function(player: Player) end)\n'
        'Buy.OnServerInvoke = function(player) return true end\n'),
    "src/ServerScriptService/Game/Data.luau": "return {}\n",
    "src/ServerScriptService/Game/Score.luau": (
        "local M = {}\nlocal scoreRemote\nfunction M.Set(r) scoreRemote = r end\n"
        "function M.Tell(p) scoreRemote:FireClient(p) end\nreturn M\n"),
    "src/StarterPlayer/StarterPlayerScripts/Boot.client.luau": (
        'game.ReplicatedStorage.Remotes.Score.OnClientEvent:Connect(function() end)\n'),
    "GAME.md": "# My game\n\nThrow stones.\n",
    "art/big.luau": "return 'never read'\n",
}


class RobloxLinks(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp()
        for rel, text in GAME.items():
            write(self.dir, rel, text)

    def tearDown(self):
        shutil.rmtree(self.dir, ignore_errors=True)

    def test_instance_paths(self):
        roots = cm._rojo_roots(self.dir)
        self.assertEqual(roots["src/StarterGui"], ["StarterGui"])
        self.assertEqual(cm.instance_path("src/ReplicatedStorage/Shared/Math/init.luau", roots),
                         ["ReplicatedStorage", "Shared", "Math"])
        self.assertEqual(cm.instance_path("src/StarterGui/HUD/HUDController.client.luau", roots),
                         ["StarterGui", "HUD", "HUDController"])

    def test_rojo_project_file_wins(self):
        write(self.dir, "default.project.json", json.dumps(
            {"name": "x", "tree": {"$className": "DataModel", "ReplicatedStorage": {"Lib": {"$path": "src/ReplicatedStorage/Shared"}}}}))
        roots = cm._rojo_roots(self.dir)
        self.assertEqual(cm.instance_path("src/ReplicatedStorage/Shared/Config.luau", roots),
                         ["ReplicatedStorage", "Lib", "Config"])

    def test_requires_and_remotes(self):
        rels = [r for r, _ in cm._walk(self.dir)]
        self.assertNotIn("art/big.luau", rels)
        requires, remotes = cm.roblox_links(self.dir, rels)
        pairs = {(a.split("/")[-1], b.split("/")[-1]) for a, b, _ in requires}
        self.assertEqual(pairs, {("HUDController.client.luau", "SkipUI.luau"), ("HUDController.client.luau", "Config.luau"),
                                 ("HUDController.client.luau", "init.luau"), ("init.luau", "Config.luau"),
                                 ("Main.server.luau", "Data.luau")})
        self.assertEqual(set(remotes), {"Throw", "Buy", "Score"})
        self.assertIn("src/StarterGui/HUD/HUDController.client.luau", remotes["Throw"]["fires"])
        self.assertIn("src/ServerScriptService/Game/Main.server.luau", remotes["Throw"]["answers"])
        self.assertIn("src/StarterGui/HUD/HUDController.client.luau", remotes["Buy"]["fires"])
        self.assertIn("src/ServerScriptService/Game/Main.server.luau", remotes["Buy"]["answers"])
        # scoreRemote is only a variable's own name: it counts because a script reaches "Score" by name
        self.assertIn("src/ServerScriptService/Game/Score.luau", remotes["Score"]["fires"])

    def test_slim_map(self):
        graph = {"nodes": [{"id": "a", "label": "A.luau", "source_file": "A.luau", "file_type": "code"},
                           {"id": "a_f", "label": "f()", "source_file": "A.luau", "file_type": "code"},
                           {"id": "b", "label": "B.luau", "source_file": "B.luau", "file_type": "code"},
                           {"id": "x", "label": "waitforchild", "file_type": "concept", "type": "external"}],
                 "links": [{"source": "a", "target": "a_f", "relation": "contains"},
                           {"source": "a", "target": "x", "relation": "imports"}]}
        g = cm.add_roblox(graph, [("A.luau", "B.luau", 3)], {"Go": {"fires": {"A.luau": 4}, "answers": {"B.luau": 9}}})
        self.assertNotIn("x", {n["id"] for n in g["nodes"]})
        s = cm.slim(g)
        ids = {f["id"] for f in s["files"]}
        self.assertEqual(ids, {"A.luau", "B.luau", "remote:Go"})
        kinds = {(a, b): k for a, b, _, k in s["links"]}
        self.assertEqual(kinds[("A.luau", "B.luau")], "uses")
        self.assertEqual(kinds[("A.luau", "remote:Go")], "remote")
        # a second pass replaces Fridae's own links rather than adding them twice
        g2 = cm.add_roblox(g, [("A.luau", "B.luau", 3)], {})
        self.assertEqual(sum(1 for l in g2["links"] if l["relation"] == "requires"), 1)
        self.assertFalse([n for n in g2["nodes"] if n.get("node_kind") == "remote"])


@unittest.skipIf(LUA is None, "Graphify is not installed")
class Build(unittest.TestCase):
    def test_build_and_ask(self):
        project, out = tempfile.mkdtemp(), tempfile.mkdtemp()
        try:
            for rel, text in GAME.items():
                write(project, rel, text)
            st = cm.build(project, out)
            self.assertTrue(st["ok"], st)
            self.assertEqual(st["remotes"], 3)
            self.assertFalse(os.path.exists(os.path.join(project, "graphify-out")))
            self.assertEqual(sorted(os.listdir(project)), ["GAME.md", "art", "src"])  # nothing written into the project
            with open(os.path.join(out, "files.json"), encoding="utf-8") as f:
                files = json.load(f)
            self.assertIn("remote:Throw", {x["id"] for x in files["files"]})
            said = cm.ask(out, "explain", "Config.luau")
            self.assertIn("Config", said)
            # a change is picked up; a file that went is gone from the copy
            os.remove(os.path.join(project, "src/ServerScriptService/Game/Data.luau"))
            st = cm.build(project, out)
            self.assertTrue(st["ok"], st)
            self.assertFalse(os.path.exists(os.path.join(out, "shadow/src/ServerScriptService/Game/Data.luau")))
            self.assertEqual(cm.ask(out, "nope", "x")[:7], "Unknown")
        finally:
            shutil.rmtree(project, ignore_errors=True)
            shutil.rmtree(out, ignore_errors=True)

    def test_the_chat_tool_builds_then_answers(self):
        import rbxkit_mcp
        project, out = tempfile.mkdtemp(), tempfile.mkdtemp()
        old = {k: os.environ.get(k) for k in ("FRIDAE_CODEMAP", "RBXKIT_PROJECT")}
        try:
            for rel, text in GAME.items():
                write(project, rel, text)
            os.environ["FRIDAE_CODEMAP"], os.environ["RBXKIT_PROJECT"] = os.path.join(out, "m"), project
            r = rbxkit_mcp.t_codemap({"action": "explain", "name": "Throw (remote)"})
            self.assertFalse(r.get("isError"), r)
            said = r["content"][0]["text"]
            self.assertIn("HUDController", said)
            self.assertIn("Main.server", said)
            self.assertTrue(rbxkit_mcp.t_codemap({"action": "path"}).get("isError"))
            os.environ["FRIDAE_CODEMAP"] = ""
            self.assertIn("no project", rbxkit_mcp.t_codemap({"action": "query", "question": "x"})["content"][0]["text"])
        finally:
            for k, v in old.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v
            shutil.rmtree(project, ignore_errors=True)
            shutil.rmtree(out, ignore_errors=True)

    def test_two_builds_at_once_both_end_well(self):
        import threading
        project, out = tempfile.mkdtemp(), tempfile.mkdtemp()
        try:
            for k in range(150):
                write(project, "src/ReplicatedStorage/Shared/M%d.luau" % k, "local x = %d\nreturn {x = x}\n" % k)
            results = []
            ts = [threading.Thread(target=lambda: results.append(cm._sync_shadow(project, out))) for _ in range(4)]
            [t.start() for t in ts]
            [t.join() for t in ts]
            self.assertEqual(len(results), 4)
            self.assertTrue(all(r[0] == 150 for r in results), results)
        finally:
            shutil.rmtree(project, ignore_errors=True)
            shutil.rmtree(out, ignore_errors=True)

    def test_missing_project_says_why(self):
        out = tempfile.mkdtemp()
        try:
            st = cm.build(os.path.join(out, "nope"), os.path.join(out, "m"))
            self.assertFalse(st["ok"])
            self.assertIn("not on this computer", st["error"])
        finally:
            shutil.rmtree(out, ignore_errors=True)

    def test_walk_filters_bundles_gitignore_minified_and_caps_docs(self):
        project = tempfile.mkdtemp()
        try:
            write(project, ".gitignore", "ignored_dir/\n*.gen.py\n")
            write(project, "sub/.gitignore", "sub_ignored.py\n")
            write(project, "src/app.py", "def ok(): return 1\n")
            write(project, "build-out/App/_internal/py/x.py", "def skip1(): pass\n")
            write(project, "SomeApp.app/Contents/MacOS/foo.py", "def skip2(): pass\n")
            write(project, "ignored_dir/a.py", "def skip3(): pass\n")
            write(project, "src/x.gen.py", "def skip4(): pass\n")
            write(project, "sub/keep.py", "def keep(): return 2\n")
            write(project, "sub/sub_ignored.py", "def skip5(): pass\n")
            write(project, "web/app.min.js", "function a(){return 1}\n")
            write(project, "web/bigbundle.js", ("var x=1;" * 1500))
            write(project, "web/clean.js", "export function hi() {\n  return 1;\n}\n")
            write(project, "README.md", "# Root Doc\n")
            for i in range(cm.MAX_DOCS + 15):
                write(project, "notes/n%03d.md" % i, "# Note %d\n" % i)
            rels = [r for r, _ in cm._walk(project)]
            self.assertIn("src/app.py", rels)
            self.assertIn("sub/keep.py", rels)
            self.assertIn("web/clean.js", rels)
            self.assertIn("README.md", rels)
            for gone in ("build-out/App/_internal/py/x.py", "SomeApp.app/Contents/MacOS/foo.py",
                         "ignored_dir/a.py", "src/x.gen.py", "sub/sub_ignored.py",
                         "web/app.min.js", "web/bigbundle.js"):
                self.assertNotIn(gone, rels)
            docs = [r for r in rels if os.path.splitext(r)[1].lower() in cm.DOC_EXTS]
            self.assertEqual(len(docs), cm.MAX_DOCS)
            self.assertIn("README.md", docs)
        finally:
            shutil.rmtree(project, ignore_errors=True)

    def test_zero_change_skips_graphify_and_upgrade_cleans_shadow(self):
        from unittest import mock
        project, out = tempfile.mkdtemp(), tempfile.mkdtemp()
        try:
            write(project, "main.py", "def hello():\n    return 42\n")
            st1 = cm.build(project, out)
            self.assertTrue(st1["ok"], st1)
            with mock.patch.object(cm, "run_graphify", side_effect=AssertionError("must not re-run")) as _:
                st2 = cm.build(project, out)
            self.assertTrue(st2["ok"], st2)
            self.assertEqual(st2["changed"], 0)

            seen_argvs = []
            real_run = cm.run_graphify

            def track(argv):
                seen_argvs.append(list(argv))
                if len(seen_argvs) == 1:
                    return 1, "simulated incremental failure"
                return real_run(argv)

            write(project, "extra.py", "def extra():\n    return 1\n")
            with mock.patch.object(cm, "run_graphify", side_effect=track):
                st3 = cm.build(project, out)
            self.assertTrue(st3["ok"], st3)
            self.assertEqual(seen_argvs[0], ["update", os.path.join(out, "shadow")])
            self.assertEqual(seen_argvs[1], ["update", os.path.join(out, "shadow"), "--force"])

            # Simulate an older CLEANER record holding a stale excluded file in shadow/
            stale_shadow = os.path.join(out, "shadow", "build-out", "old.py")
            os.makedirs(os.path.dirname(stale_shadow), exist_ok=True)
            with open(stale_shadow, "w", encoding="utf-8") as f:
                f.write("x = 1\n")
            sync_path = os.path.join(out, "sync.json")
            with open(sync_path, encoding="utf-8") as f:
                rec = json.load(f)
            rec["cleaner"] = cm.CLEANER - 1
            rec["files"]["build-out/old.py"] = "1:1"
            with open(sync_path, "w", encoding="utf-8") as f:
                json.dump(rec, f)
            cm._sync_shadow(project, out)
            self.assertFalse(os.path.exists(stale_shadow))
            self.assertFalse(os.path.exists(os.path.join(out, "shadow", "build-out")))
        finally:
            shutil.rmtree(project, ignore_errors=True)
            shutil.rmtree(out, ignore_errors=True)


class ExplicitRequests(unittest.TestCase):
    def test_valid_request_checks_for_edits_even_with_a_cached_map(self):
        from unittest.mock import patch
        import rbxtools as tools
        with tempfile.TemporaryDirectory() as root:
            out = os.path.join(root, "cache")
            os.makedirs(os.path.join(out, "out"))
            with open(os.path.join(out, "out", "graph.json"), "w") as f:
                f.write("{}")
            with patch.dict(os.environ, FRIDAE_CODEMAP=out, RBXKIT_PROJECT=root), \
                    patch.object(tools, "run_rbx", return_value=(True, "")) as build, \
                    patch.object(tools, "_rbx") as ask:
                tools.t_codemap({"action": "path", "name": "one"})
                tools.t_codemap({"action": "query"})
                build.assert_not_called()
                ask.assert_not_called()
                tools.t_codemap({"action": "report"})
                build.assert_called_once_with(["codemap", "build", "--project=" + root, "--out=" + out], timeout=300)
                ask.assert_called_once()
                build.return_value = (False, "unavailable")
                tools.t_codemap({"action": "report"})
                self.assertEqual(ask.call_count, 1, "do not serve stale data as a current result")


if __name__ == "__main__":
    unittest.main()

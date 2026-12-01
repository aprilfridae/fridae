"""rbxvaultsync.apply: a vault update never overrides the user. Runs in a made-up Knowledge folder."""
import hashlib
import json
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxpaths
import rbxskills
import rbxvaultnew
import rbxvaultsync


def _links_work():
    """Whether this account may make links (Windows needs Developer Mode or admin for them)."""
    d = tempfile.mkdtemp()
    try:
        os.symlink(d, os.path.join(d, "l"), target_is_directory=True)
        return True
    except OSError:
        return False
    finally:
        shutil.rmtree(d, ignore_errors=True)


LINKS = _links_work()
NO_LINKS = "this account cannot make links (Windows without Developer Mode)"


def sha(text):
    return hashlib.sha256(text.encode("utf-8")).hexdigest()


# Names Windows would read as a drive, a stream or a device, or would change: the same table as vault_sync.rs's
# WINDOWS_BAD.
WINDOWS_BAD = (
    "Roblox/Skills/CON/x.md",
    "UI and UX/Skills/a/nul.txt",
    "UI and UX /x.md",
    "Skills/a/C:x.md",
    "Skills/C:/x.md",
    "Skills/a/SKILL.md:s",
    "Skills/CON/x.md",
    "Skills/a/nul.txt",
    "Skills/a/com1",
    "Skills/a./x.md",
    "Skills/a /x.md",
    "Skills/a/x.md.",
    "Skills/a/CONIN$",
    "Skills/a/conout$.md",
    "Skills/a/COM\u00b9",
    "Skills/a/lpt\u00b3.md",
    "Skills/a/LPT0",
    "Skills/a/aux .md",
    "Skills/ a/x.md",
    "Skills/a/x<y.md",
    "Skills/a/x?.md",
    "Skills/a/x|y.md",
    "Skills/a/x\x01y.md",
    "Roblox/CON.md",
    "Roblox/a:b.md",
)
WINDOWS_GOOD = ("Skills/a/console.md", "Skills/a/com10", "Skills/con-tips/SKILL.md", "Skills/a/nul-thing.md",
                "Skills/a/x.y.md", "Skills/a/comb", "Roblox/con-tips.md", "Roblox/Skills/con-tips/SKILL.md",
                "UI and UX/Skills/a/com10")

# The path rule's cases: the same as vault_sync.rs's manifest_rejects_bad_paths_and_limits.
BAD_PATHS = (
    "Skills/../x", "/etc/x", "Skills/a/.git/config", "Skills\\a", "Skills//a", "Skills/README.md", "Skills/a/b\0c",
    "Skills/a/..", "Skills/a/", "Skills/a/" + "x" * 256, "House rules.md", "Glossary.md", ".fridae-vault/base.json",
    "Roblox/.obsidian/x.json", "Roblox/_tools/roblox_api.json", "Roblox/_data/roblox_facts_2026.json", "Roblox",
    "Roblox/",
    # the category layout: a skill's files only inside its folder, never a game's own notes, never a dot
    "Roblox/Skills/README.md", "UI and UX/Skills/tidy", "Roblox/Skills/../x/y.md", "Roblox/Skills/.hidden/SKILL.md",
    "Roblox/Skills/a/.git/config", "Roblox/skills/a/SKILL.md", "Roblox/SKILLS/a/SKILL.md", "skills/a/SKILL.md",
    "Skills/Skills/a/b.md", "Roblox/Games/Tower Run/House rules.md", "Roblox/Games/Tower Run/studio-lessons.md",
    "Roblox/Games", "roblox/games/Tower Run/x.md", "ROBLOX/Games/x.md", "roblox/_tools/roblox_api.json",
    ".fridae-vault/clash/Roblox/x.md", "UI and UX/.obsidian/workspace.json", "UI and UX\\Skills\\a\\SKILL.md",
)
GOOD_PATHS = (
    "Roblox/Glossary.md", "Roblox/02 Luau Scripting/Buffers and Binary Data.md",
    "Roblox/18 Rigs and Skeletons/Spider_8Leg/Spider_8Leg.fbx", "Notes/a.md", "Taste/Softer.md", "Inbox/x.md",
    "Roblox/Skills/roblox-ui/SKILL.md", "UI and UX/Skills/tidy/scripts/go.sh", "UI and UX/05 Layout/Grids.md",
    "Game audio/Mixing.md", "Game audio/Skills/mixing/SKILL.md", "UI and UX/Games/Arcade feel.md",
    "Roblox/Gameplay/Loops.md", "Skills/a/" + "x" * 255, "Skills/a/b/c.md",
)


class VaultSyncTests(unittest.TestCase):
    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="vaultsync é ")
        self.addCleanup(shutil.rmtree, self.root, True)
        self.know = os.path.join(self.root, "Knowledge")
        p = mock.patch.object(rbxpaths, "KNOWLEDGE_DIR", self.know)
        p.start()
        self.addCleanup(p.stop)
        self.home = os.path.join(self.root, "home")
        self.kit = os.path.join(self.root, "kit")
        for q in (mock.patch.object(rbxpaths, "HOME_DIR", self.home), mock.patch.object(rbxskills, "KIT", self.kit)):
            q.start()
            self.addCleanup(q.stop)
        self.n = 0

    def stage(self, files, release="vault-2026.01.01", extra=None):
        """Write staged/<path> for each file and return (staged, manifest)."""
        self.n += 1
        staged = os.path.join(self.root, "staged%d" % self.n)
        entries = []
        for path, text in sorted(files.items()):
            full = os.path.join(staged, *path.split("/"))
            os.makedirs(os.path.dirname(full), exist_ok=True)
            with open(full, "w", encoding="utf-8", newline="") as f:
                f.write(text)
            entries.append({"path": path, "sha256": sha(text), "size": len(text.encode("utf-8"))})
        os.makedirs(staged, exist_ok=True)
        man = {"format": 1, "release": release, "made": "2026-01-01T00:00:00", "files": entries}
        man.update(extra or {})
        return staged, man

    def local(self, path):
        return os.path.join(self.know, *path.split("/"))

    def put(self, path, text):
        full = self.local(path)
        os.makedirs(os.path.dirname(full), exist_ok=True)
        with open(full, "w", encoding="utf-8", newline="") as f:
            f.write(text)

    def get(self, path):
        with open(self.local(path), encoding="utf-8", newline="") as f:
            return f.read()

    def snapshot(self):
        out = {}
        for r, ds, fs in os.walk(self.know):
            for d in ds:
                out[os.path.relpath(os.path.join(r, d), self.know)] = None
            for f in fs:
                p = os.path.join(r, f)
                with open(p, "rb") as h:
                    out[os.path.relpath(p, self.know)] = h.read()
        return out

    def apply(self, files, **kw):
        staged, man = self.stage(files, **kw)
        return rbxvaultsync.apply(staged, man)

    def seed(self, path, base_text, local_text, release="vault-2025.12.01"):
        """The base record knows path at base_text; the local file holds local_text (None: the user deleted it)."""
        b = rbxvaultsync.read_base()
        b["files"][path] = sha(base_text)
        b["release"] = release
        os.makedirs(rbxvaultsync.state_dir(), exist_ok=True)
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        bc = os.path.join(rbxvaultsync.state_dir(), "base", *path.split("/"))
        os.makedirs(os.path.dirname(bc), exist_ok=True)
        with open(bc, "w", encoding="utf-8", newline="") as f:
            f.write(base_text)
        if local_text is not None:
            self.put(path, local_text)

    P = "Coding workflow/Skills/x/SKILL.md"

    def test_first_download_adds_everything(self):
        files = {"Coding workflow/Skills/a/SKILL.md": "A", "Coding workflow/Skills/a/ref.md": "R", "Coding workflow/Skills/b/SKILL.md": "B"}
        r = self.apply(files)
        self.assertEqual(sorted(r["added"]), sorted(files))
        self.assertEqual(r["release"], "vault-2026.01.01")
        self.assertEqual(r["errors"], [])
        base = rbxvaultsync.read_base()
        self.assertEqual(base["files"], {p: sha(t) for p, t in files.items()})
        self.assertEqual(base["release"], "vault-2026.01.01")
        for p, t in files.items():
            self.assertEqual(self.get(p), t)
            with open(os.path.join(rbxvaultsync.state_dir(), "base", *p.split("/")), encoding="utf-8") as f:
                self.assertEqual(f.read(), t)

    def test_unchanged_local_file_is_replaced(self):
        self.seed(self.P, "v1", "v1")
        r = self.apply({self.P: "v2"})
        self.assertEqual(self.get(self.P), "v2")
        self.assertEqual(r["updated"], [self.P])
        self.assertEqual(rbxvaultsync.read_base()["files"][self.P], sha("v2"))

    def test_local_edit_with_no_upstream_change_is_left(self):
        self.seed(self.P, "v1", "mine")
        r = self.apply({self.P: "v1"})
        self.assertEqual(self.get(self.P), "mine")
        for k in ("added", "updated", "merged", "clashes", "removed", "skipped_deleted"):
            self.assertEqual(r[k], [], k)

    def test_both_changed_clean_merge(self):
        self.seed(self.P, "a\nb\nc\n", "A\nb\nc\n")
        r = self.apply({self.P: "a\nb\nC\n"})
        self.assertEqual(self.get(self.P), "A\nb\nC\n")
        self.assertEqual(r["merged"], [self.P])
        self.assertEqual(rbxvaultsync.read_base()["files"][self.P], sha("a\nb\nC\n"))

    def clash_copy(self, path):
        with open(os.path.join(rbxvaultsync.clash_dir(), *path.split("/")), encoding="utf-8", newline="") as f:
            return f.read()

    def no_beside_files(self):
        for r, ds, fs in os.walk(self.know):
            for f in fs:
                self.assertNotIn("(Fridae update", f)

    def test_both_changed_conflict_opens_a_clash(self):
        self.seed(self.P, "a\nb\nc\n", "a\nmine\nc\n")
        r = self.apply({self.P: "a\ntheirs\nc\n"})
        self.assertEqual(self.get(self.P), "a\nmine\nc\n")
        self.assertEqual(r["clashes"], ["Coding workflow/Skills/x"])  # a skill is one unit
        self.assertEqual(self.clash_copy(self.P), "a\ntheirs\nc\n")
        self.assertEqual(rbxvaultsync.read_base()["files"][self.P], sha("a\nb\nc\n"))
        self.no_beside_files()
        self.assertNotIn("kept", r)

    def test_user_deleted_file_never_returns(self):
        self.seed(self.P, "v1", None)
        r = self.apply({self.P: "v2"})
        self.assertFalse(os.path.exists(self.local(self.P)))
        self.assertIn(self.P, rbxvaultsync.read_base()["deleted"])
        self.assertEqual(r["skipped_deleted"], [self.P])
        self.apply({self.P: "v3"}, release="vault-2026.02.01")
        self.assertFalse(os.path.exists(self.local(self.P)))

    def test_removed_upstream_unchanged_moves_aside(self):
        self.seed(self.P, "v1", "v1")
        self.seed("Coding workflow/Skills/y/SKILL.md", "Y", "Y")
        r = self.apply({"Coding workflow/Skills/y/SKILL.md": "Y"}, release="vault-2026.03.01")
        self.assertFalse(os.path.exists(self.local(self.P)))
        moved = os.path.join(rbxvaultsync.state_dir(), "removed", "vault-2026.03.01", "Coding workflow", "Skills", "x", "SKILL.md")
        with open(moved, encoding="utf-8") as f:
            self.assertEqual(f.read(), "v1")
        self.assertEqual(r["removed"], [self.P])
        self.assertNotIn(self.P, rbxvaultsync.read_base()["files"])

    def test_removed_upstream_edited_is_kept(self):
        self.seed(self.P, "v1", "mine")
        self.seed("Coding workflow/Skills/y/SKILL.md", "Y", "Y")
        self.apply({"Coding workflow/Skills/y/SKILL.md": "Y"})
        self.assertEqual(self.get(self.P), "mine")
        self.assertNotIn(self.P, rbxvaultsync.read_base()["files"])

    def test_new_upstream_file_where_user_has_one(self):
        self.put(self.G, "mine")
        r = self.apply({self.G: "theirs"})
        self.assertEqual(self.get(self.G), "mine")
        self.assertEqual(r["clashes"], [self.G])
        self.assertEqual(self.clash_copy(self.G), "theirs")
        self.assertNotIn(self.G, rbxvaultsync.read_base()["files"])
        self.no_beside_files()

    def test_a_new_vault_skill_named_like_the_users_joins_beside_it(self):
        """Knowledge holds the user's skills and the vault's side by side: a skill of the user's with the new vault
        skill's name (in any category) keeps its folder, and the vault's joins as <name>-community."""
        self.put("UI and UX/Skills/x/SKILL.md", "mine")
        self.put("UI and UX/Skills/x/notes.md", "my notes")
        before = {k: v for k, v in self.snapshot().items() if k.startswith("UI and UX")}
        files = {self.P: "---\nname: x\n---\ntheirs", "Coding workflow/Skills/x/ref.md": "r"}
        r = self.apply(files)  # one name: the library asks which to keep
        self.assertEqual((r["incoming"], r["clashes"], r["added"]), (["x"], [], []))
        (dec,) = rbxskills.pending()
        self.assertEqual((dec["a"], dec["b"], dec["category"]), ("x", "x", "Coding workflow"))
        self.assertEqual({k: v for k, v in self.snapshot().items() if k.startswith("UI and UX")}, before)
        rbxskills.decide(dec["id"], "keep")
        shutil.rmtree(rbxvaultsync.state_dir())
        # were the library to let it in, it still never lands in the user's folder
        with mock.patch.object(rbxvaultsync, "newcomer", return_value="install"):
            r = self.apply(files)
        self.assertEqual((r["clashes"], r["errors"]), ([], []))
        self.assertEqual({k: v for k, v in self.snapshot().items() if k.startswith("UI and UX")}, before)
        self.assertEqual(self.get("Coding workflow/Skills/x-community/SKILL.md"), "---\nname: x-community\n---\ntheirs")
        self.assertEqual(self.get("Coding workflow/Skills/x-community/ref.md"), "r")
        base = rbxvaultsync.read_base()
        self.assertEqual(base["renamed"], {"x": "x-community"})
        self.assertEqual(sorted(base["files"]), [self.P, "Coding workflow/Skills/x/ref.md"])
        # a later release updates the vault's copy, never the user's
        self.apply({self.P: "---\nname: x\n---\ntheirs v2", "Coding workflow/Skills/x/ref.md": "r"}, release="vault-2026.02.01")
        self.assertIn("theirs v2", self.get("Coding workflow/Skills/x-community/SKILL.md"))
        self.assertEqual(self.get("UI and UX/Skills/x/SKILL.md"), "mine")

    def test_this_very_skill_already_there_is_only_recorded(self):
        """A pull cut off after it wrote a new skill and before it saved the record: the next one finds the same
        SKILL.md in place and records it, with no second copy and no question."""
        files = {self.P: "---\nname: x\n---\nv", "Coding workflow/Skills/x/ref.md": "r"}
        for p, t in files.items():
            self.put(p, t)
        r = self.apply(files)
        self.assertEqual((r["clashes"], r["incoming"], r["added"]), ([], [], []))
        self.assertEqual(rbxvaultsync.read_base()["files"], {p: sha(t) for p, t in files.items()})
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/x-community")))

    # ---- guides and clashes that wait for a choice
    G = "Roblox/A.md"

    def test_guides_are_added_updated_and_merged_like_skills(self):
        g1, g2 = "Roblox/Glossary.md", "Roblox/02 Luau Scripting/Buffers.md"
        r = self.apply({g1: "g1\n", g2: "a\nb\nc\n"})
        self.assertEqual(sorted(r["added"]), sorted([g1, g2]))
        self.assertEqual((self.get(g1), self.get(g2)), ("g1\n", "a\nb\nc\n"))
        self.assertEqual(rbxvaultsync.read_base()["files"], {g1: sha("g1\n"), g2: sha("a\nb\nc\n")})
        self.put(g2, "A\nb\nc\n")  # the user's edit; the vault changes another line
        r = self.apply({g1: "g1 v2\n", g2: "a\nb\nC\n"}, release="vault-2026.02.01")
        self.assertEqual((r["updated"], r["merged"], r["clashes"]), ([g1], [g2], []))
        self.assertEqual((self.get(g1), self.get(g2)), ("g1 v2\n", "A\nb\nC\n"))
        self.put(g1, "mine\n")  # the user's edit; the vault does not change it
        r = self.apply({g1: "g1 v2\n", g2: "a\nb\nC\n"}, release="vault-2026.03.01")
        self.assertEqual(self.get(g1), "mine\n")
        for k in ("added", "updated", "merged", "clashes", "removed", "skipped_deleted", "errors"):
            self.assertEqual(r[k], [], k)

    def test_skill_clash_holds_the_whole_folder(self):
        ref = "Coding workflow/Skills/x/ref.md"
        self.seed(self.P, "a\nb\nc\n", "a\nmine\nc\n")
        self.seed(ref, "r1", "r1")
        r = self.apply({self.P: "a\ntheirs\nc\n", ref: "r2"})
        self.assertEqual(self.get(ref), "r1")
        self.assertEqual(self.get(self.P), "a\nmine\nc\n")
        self.assertEqual(r["clashes"], ["Coding workflow/Skills/x"])
        self.assertEqual((self.clash_copy(self.P), self.clash_copy(ref)), ("a\ntheirs\nc\n", "r2"))
        base = rbxvaultsync.read_base()
        self.assertEqual((base["files"][self.P], base["files"][ref]), (sha("a\nb\nc\n"), sha("r1")))
        self.assertEqual(base["clashes"]["Coding workflow/Skills/x"]["kind"], "skill")
        self.assertEqual(sorted(base["clashes"]["Coding workflow/Skills/x"]["paths"]), sorted([self.P, ref]))
        self.assertEqual(r["updated"], [])

    def test_binary_both_changed_is_a_clash_never_combined(self):
        rig = "Roblox/18 Rigs/R.fbx"
        self.seed(rig, "a\nb\nc\n", "A\nb\nc\n")  # text bytes that would combine, were it not a model
        r = self.apply({rig: "a\nb\nC\n"})
        self.assertEqual(r["clashes"], [rig])
        self.assertEqual(r["merged"], [])
        self.assertEqual(self.get(rig), "A\nb\nc\n")
        base = rbxvaultsync.read_base()
        self.assertEqual(base["clashes"][rig]["kind"], "binary")
        self.assertEqual(base["files"][rig], sha("a\nb\nc\n"))

    def open_clash(self):
        self.seed(self.G, "a\nb\nc\n", "a\nmine\nc\n")
        r = self.apply({self.G: "a\ntheirs\nc\n"})
        self.assertEqual(r["clashes"], [self.G])
        c = rbxvaultsync.read_base()["clashes"][self.G]
        self.assertEqual((c["release"], c["kind"], c["paths"]), ("vault-2026.01.01", "file", [self.G]))
        self.assertTrue(c["made"])
        self.assertEqual(self.clash_copy(self.G), "a\ntheirs\nc\n")

    def test_newer_release_settles_an_open_clash_when_it_combines(self):
        self.open_clash()
        r = self.apply({self.G: "a\nmine\nc\n"}, release="vault-2026.02.01")
        self.assertEqual(r["clashes"], [])
        base = rbxvaultsync.read_base()
        self.assertEqual(base["clashes"], {})
        self.assertEqual(base["files"][self.G], sha("a\nmine\nc\n"))
        self.assertFalse(os.path.exists(os.path.join(rbxvaultsync.clash_dir(), "Roblox", "A.md")))
        self.assertEqual(self.get(self.G), "a\nmine\nc\n")

    def test_newer_release_refreshes_the_waiting_copy(self):
        self.open_clash()
        r = self.apply({self.G: "a\ntheirs again\nc\n"}, release="vault-2026.02.01")
        self.assertEqual(r["clashes"], [self.G])
        self.assertEqual(self.clash_copy(self.G), "a\ntheirs again\nc\n")
        base = rbxvaultsync.read_base()
        self.assertEqual(base["clashes"][self.G]["release"], "vault-2026.02.01")
        self.assertEqual(base["files"][self.G], sha("a\nb\nc\n"))
        self.assertEqual(self.get(self.G), "a\nmine\nc\n")

    def test_clash_gone_upstream_is_closed_and_set_aside(self):
        self.open_clash()
        r = self.apply({"Roblox/Other.md": "o"}, release="vault-2026.02.01")
        self.assertEqual(r["clashes"], [])
        self.assertEqual(rbxvaultsync.read_base()["clashes"], {})
        self.assertFalse(os.path.exists(os.path.join(rbxvaultsync.clash_dir(), "Roblox", "A.md")))
        aside = os.path.join(rbxvaultsync.state_dir(), "removed", "vault-2026.02.01", "Roblox", "A.md")
        with open(aside, encoding="utf-8", newline="") as f:
            self.assertEqual(f.read(), "a\ntheirs\nc\n")
        self.assertEqual(self.get(self.G), "a\nmine\nc\n")

    def test_identical_local_copies_are_only_recorded(self):
        """Review Focus 4: a first Download onto guides already there (copied by hand, or kept from developer mode)."""
        files = {"Roblox/a.md": "a", "Roblox/b.md": "b", "Roblox/sub/c.md": "c", "Roblox/d.md": "d"}
        for path, text in files.items():
            self.put(path, text if path != "Roblox/d.md" else "my d")
        r = self.apply(files)
        self.assertEqual(r["clashes"], ["Roblox/d.md"])
        self.assertEqual(r["added"], [])
        base = rbxvaultsync.read_base()
        self.assertEqual(base["files"], {p: sha(t) for p, t in files.items() if p != "Roblox/d.md"})
        self.assertEqual(self.get("Roblox/d.md"), "my d")

    def test_one_refused_file_does_not_stop_the_rest(self):
        """Review Focus 1: Windows will not let Fridae replace one guide (open elsewhere, or a path too long)."""
        files = {"Roblox/A.md": "a", "Roblox/B.md": "b", "Roblox/C.md": "c"}
        real = rbxpaths.replace

        def picky(src, dst, *a, **k):
            if dst.endswith("B.md"):
                raise PermissionError("Access is denied")
            return real(src, dst, *a, **k)
        with mock.patch.object(rbxpaths, "replace", picky):
            r = self.apply(files)
        self.assertEqual(len(r["errors"]), 1, r["errors"])
        self.assertTrue(r["errors"][0].startswith("Roblox/B.md: "), r["errors"])
        base = rbxvaultsync.read_base()
        self.assertNotIn("Roblox/B.md", base["files"])
        self.assertEqual((self.get("Roblox/A.md"), self.get("Roblox/C.md")), ("a", "c"))
        self.assertEqual(sorted(base["files"]), ["Roblox/A.md", "Roblox/C.md"])
        self.assertEqual(sorted(os.listdir(self.local("Roblox"))), ["A.md", "C.md"])  # no temp file left behind
        r = self.apply(files)
        self.assertEqual(r["added"], ["Roblox/B.md"])
        self.assertEqual(self.get("Roblox/B.md"), "b")

    def test_cut_off_pull_finishes_without_cards(self):
        """Review Focus 2: files written, the base record never saved (the app quit, the computer slept)."""
        files = {"Roblox/a.md": "a", "Roblox/b.md": "b", "Roblox/c.md": "c", "Roblox/d.md": "d"}
        self.apply(files)
        b = rbxvaultsync.read_base()
        for path in ("Roblox/c.md", "Roblox/d.md"):
            del b["files"][path]
            os.remove(os.path.join(rbxvaultsync.state_dir(), "base", *path.split("/")))
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        r = self.apply(files)
        self.assertEqual(r["clashes"], [])
        self.assertEqual(r["errors"], [])
        self.assertEqual(sorted(rbxvaultsync.read_base()["files"]), sorted(files))

    def test_code_data_and_house_rules_never_travel(self):
        self.put("House rules.md", "my rules\r\n")
        for bad in ("Roblox/_tools/x.json", "Roblox/_data/x.json", "House rules.md"):
            staged, man = self.stage({"Roblox/a.md": "a", bad: "{}"})
            before = self.snapshot()
            with self.assertRaises(ValueError) as cm:
                rbxvaultsync.apply(staged, man)
            self.assertEqual(str(cm.exception), rbxvaultsync.BAD)
            self.assertEqual(self.snapshot(), before, bad)
        self.apply({"Roblox/a.md": "a"})
        self.apply({"Roblox/a.md": "b"}, release="vault-2026.02.01")
        with open(self.local("House rules.md"), "rb") as f:
            self.assertEqual(f.read(), b"my rules\r\n")

    def test_symlinked_roblox_folder_is_refused(self):
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(self.know)
        try:
            os.symlink(outside, os.path.join(self.know, "Roblox"), target_is_directory=True)
        except OSError:
            self.skipTest("this computer cannot make symlinks")
        with self.assertRaises(ValueError):
            self.apply({"Roblox/a.md": "a", self.P: "v"})
        self.assertEqual(os.listdir(outside), [])
        self.assertFalse(os.path.exists(self.local(self.P)))

    def test_base_is_saved_every_50_guides(self):
        files = {"Roblox/g%03d.md" % i: "g%d" % i for i in range(120)}
        with mock.patch.object(rbxvaultsync, "_save_base", wraps=rbxvaultsync._save_base) as sv:
            r = self.apply(files)
        self.assertEqual(len(r["added"]), 120)
        self.assertLessEqual(sv.call_count, 4)
        self.assertGreaterEqual(sv.call_count, 3)  # after 50, after 100, at the end
        self.assertNotIn(self.P, rbxvaultsync.read_base()["files"])

    def test_bad_paths_refuse_everything(self):
        self.put("Coding workflow/Skills/keep/SKILL.md", "k")
        for bad in ("Coding workflow/Skills/../x", "/etc/x", "Coding workflow/Skills/a/.git/config", "Skills\\a", "Coding workflow/Skills//a", "House rules.md",
                    "Glossary.md", ".fridae-vault/base.json", "Roblox/.obsidian/x.json", "Roblox/_tools/roblox_api.json",
                    "Roblox/_data/roblox_facts_2026.json", "Roblox", "Roblox/"):
            before = self.snapshot()
            staged, man = self.stage({"Coding workflow/Skills/ok/SKILL.md": "ok"})
            man["files"].append({"path": bad, "sha256": sha("z"), "size": 1})
            with self.assertRaises(ValueError, msg=bad) as cm:
                rbxvaultsync.apply(staged, man)
            self.assertEqual(str(cm.exception), "This vault update looked wrong, so nothing was changed.")
            self.assertEqual(self.snapshot(), before, bad)

    def test_guides_and_topic_folders_travel(self):
        for good in ("Roblox/Glossary.md", "Roblox/02 Luau Scripting/Buffers and Binary Data.md",
                     "Roblox/18 Rigs and Skeletons/Spider_8Leg/Spider_8Leg.fbx", "Notes/a.md", "Taste/Softer.md",
                     "Inbox/x.md"):
            self.assertTrue(rbxvaultsync.check_path(good), good)
        self.assertEqual(rbxvaultsync.unit_of("Coding workflow/Skills/a/ref/x.md"), "Coding workflow/Skills/a")
        self.assertEqual(rbxvaultsync.unit_of("Roblox/Glossary.md"), "Roblox/Glossary.md")

    def test_renamed_and_declined_touch_only_skills(self):
        self.assertEqual(rbxvaultsync._local_path("Roblox/x/y.md", {"x": "z"}), "Roblox/x/y.md")
        self.assertEqual(rbxvaultsync._skill("Roblox/x/y.md"), "")
        self.assertEqual(rbxvaultsync._local_path("Coding workflow/Skills/x/y.md", {"x": "z"}), "Coding workflow/Skills/z/y.md")
        self.assertEqual(rbxvaultsync._skill("Coding workflow/Skills/x/y.md"), "x")

    def test_windows_names_refuse_everything(self):
        for bad in WINDOWS_BAD:
            self.assertFalse(rbxvaultsync.check_path(bad), bad)
        for good in WINDOWS_GOOD:
            self.assertTrue(rbxvaultsync.check_path(good), good)
        self.put("Coding workflow/Skills/keep/SKILL.md", "k")
        for bad in WINDOWS_BAD[:3]:
            before = self.snapshot()
            staged, man = self.stage({"Coding workflow/Skills/ok/SKILL.md": "ok"})
            man["files"].append({"path": bad, "sha256": sha("z"), "size": 1})
            with self.assertRaises(ValueError, msg=bad):
                rbxvaultsync.apply(staged, man)
            self.assertEqual(self.snapshot(), before, bad)

    def test_bad_manifest_and_tampered_staged_file(self):
        staged, man = self.stage({self.P: "v"})
        for broken in (dict(man, format=2), dict(man, release=""), dict(man, files="x"),
                       dict(man, files=[{"path": self.P}])):
            with self.assertRaises(ValueError):
                rbxvaultsync.apply(staged, broken)
        with open(os.path.join(staged, "Coding workflow", "Skills", "x", "SKILL.md"), "w") as f:
            f.write("tampered")
        with self.assertRaises(ValueError):
            rbxvaultsync.apply(staged, man)
        os.remove(os.path.join(staged, "Coding workflow", "Skills", "x", "SKILL.md"))
        with self.assertRaises(ValueError):
            rbxvaultsync.apply(staged, man)
        self.assertFalse(os.path.exists(self.local(self.P)))

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_symlinked_skill_folder_is_refused(self):
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(os.path.join(self.know, "Coding workflow", "Skills"))
        os.symlink(outside, os.path.join(self.know, "Coding workflow", "Skills", "x"))
        with self.assertRaises(ValueError):
            self.apply({self.P: "v", "Coding workflow/Skills/z/SKILL.md": "z"})
        self.assertEqual(os.listdir(outside), [])
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/z/SKILL.md")))

    def test_declined_and_renamed(self):
        b = rbxvaultsync.read_base()
        b["declined"] = ["no"]
        b["renamed"] = {"x": "x-community"}
        os.makedirs(rbxvaultsync.state_dir(), exist_ok=True)
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        r = self.apply({"Coding workflow/Skills/no/SKILL.md": "n", self.P: "---\nname: x\n---\nx"})
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/no")))
        self.assertEqual(self.get("Coding workflow/Skills/x-community/SKILL.md"), "---\nname: x-community\n---\nx")
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/x")))
        self.assertEqual(r["declined"], ["no"])

    def test_newcomer_seam_is_asked_only_for_new_skills(self):
        self.seed(self.P, "v1", "v1")
        with mock.patch.object(rbxvaultsync, "newcomer", return_value="hold") as nc:
            self.apply({self.P: "v2", "Coding workflow/Skills/new/SKILL.md": "n"})
        nc.assert_called_once()
        self.assertEqual(nc.call_args[0][0], "new")
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/new")))
        self.assertEqual(self.get(self.P), "v2")

    def cli(self, staged, manifest, *more):
        """Run `skills vault-apply` in-process on the made-up Knowledge folder: (exit code, stdout, stderr)."""
        import argparse
        import contextlib
        import io
        mf = os.path.join(self.root, "m.json")
        with open(mf, "w") as f:
            json.dump(manifest, f)
        ap = argparse.ArgumentParser()
        rbxskills.register(ap.add_subparsers(dest="cmd", required=True))
        a = ap.parse_args(["skills", "vault-apply", "--staged", staged, "--manifest", mf, "--json"] + list(more))
        out, err = io.StringIO(), io.StringIO()
        code = 0
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            try:
                a.fn(a)
            except SystemExit as e:
                code = e.code if isinstance(e.code, int) else 1
        return code, out.getvalue(), err.getvalue()

    def test_cli_success_prints_result(self):
        staged, man = self.stage({self.P: "v"})
        code, out, err = self.cli(staged, man)
        self.assertEqual(code, 0, err)
        self.assertEqual(json.loads(out)["added"], [self.P])
        self.assertEqual(self.get(self.P), "v")

    def test_cli_exit_2_on_bad_manifest(self):
        staged, man = self.stage({self.P: "v"})
        man["files"][0]["path"] = "House rules.md"
        code, out, err = self.cli(staged, man)
        self.assertEqual(code, 2)
        self.assertIn("This vault update looked wrong, so nothing was changed.", err)

    def test_cli_refuses_empty_staged_and_plain_errors(self):
        staged, man = self.stage({self.P: "v"})
        self.assertEqual(self.cli("", man)[0], 2)
        with mock.patch.object(rbxvaultsync, "apply", side_effect=OSError("disk full")):
            code, out, err = self.cli(staged, man)
        self.assertNotEqual(code, 0)
        self.assertIn("disk full", err)
        self.assertNotIn("Traceback", err)

    @unittest.skipIf(os.name == "nt", "Windows cannot make a file unreadable with chmod")
    def test_unreadable_or_non_file_target_is_never_overwritten(self):
        self.put(self.G, "MY WORK")
        os.chmod(self.local(self.G), 0)
        self.addCleanup(os.chmod, self.local(self.G), 0o644)
        os.makedirs(self.local("Roblox/dir.md"))
        r = self.apply({self.G: "theirs", "Roblox/dir.md": "d"})
        os.chmod(self.local(self.G), 0o644)
        self.assertEqual(self.get(self.G), "MY WORK")
        self.assertTrue(os.path.isdir(self.local("Roblox/dir.md")))
        self.assertEqual(len(r["errors"]), 2)
        base = rbxvaultsync.read_base()
        self.assertEqual(base["deleted"], [])
        self.assertEqual(base["files"], {})

    def test_unreadable_target_with_base_entry_is_not_marked_deleted(self):
        self.seed(self.P, "v1", "v1")
        os.chmod(self.local(self.P), 0)
        self.addCleanup(os.chmod, self.local(self.P), 0o644)
        r = self.apply({self.P: "v2"})
        os.chmod(self.local(self.P), 0o644)
        self.assertEqual(len(r["errors"]), 1)
        self.assertEqual(rbxvaultsync.read_base()["deleted"], [])
        self.assertEqual(self.get(self.P), "v1")

    def refused(self, files=None, mutate=None):
        staged, man = self.stage(files or {self.P: "v"})
        if mutate:
            mutate(man)
        before = self.snapshot()
        with self.assertRaises(ValueError):
            rbxvaultsync.apply(staged, man)
        self.assertEqual(self.snapshot(), before)

    def test_manifest_limits(self):
        """The real limits, from the manifest alone: a refused manifest reads no staged file, and one within the
        limits goes on to read them (and finds none)."""
        self.assertEqual((rbxvaultsync.MAX_FILES, rbxvaultsync.MAX_FILE, rbxvaultsync.MAX_TOTAL),
                         (20_000, 8 << 20, 256 << 20))

        def boom(path):
            raise AssertionError("a staged file was read")

        def passes(entries):
            staged = os.path.join(self.root, "nothing staged")
            os.makedirs(staged, exist_ok=True)
            man = {"format": 1, "release": "vault-2026.01.01", "files": entries}
            with mock.patch.object(rbxvaultsync, "_read", boom):
                try:
                    rbxvaultsync.apply(staged, man)
                except AssertionError:
                    return True  # past the limits: it went on to read a staged file
                except ValueError:
                    return False
            raise AssertionError("neither refused nor read")

        def files(n, size=1):
            return [{"path": "Coding workflow/Skills/s%d/SKILL.md" % i, "sha256": sha("x"), "size": size} for i in range(n)]

        before = self.snapshot()
        self.assertFalse(passes(files(20_001)), "20,001 files")
        self.assertTrue(passes(files(20_000)), "20,000 files")
        self.assertTrue(passes(files(1, 8 << 20)), "8 MiB")
        self.assertFalse(passes(files(1, (8 << 20) + 1)), "8 MiB and a byte")
        self.assertFalse(passes(files(33, 8 << 20)), "over 256 MiB in all")
        self.assertTrue(passes(files(32, 8 << 20)), "256 MiB in all")
        self.assertEqual(self.snapshot(), before)
        self.refused(mutate=lambda m: m.update(files=[]))

    def test_longest_accepted_name_really_writes(self):
        ok = "Roblox/%s.md" % ("n" * 252)
        self.assertEqual(len(ok.rsplit("/", 1)[1].encode()), 255)
        self.assertEqual(self.apply({ok: "a\nb\nc\n"})["added"], [ok])
        self.put(ok, "a\nmine\nc\n")
        r = self.apply({ok: "a\ntheirs\nc\n"}, release="vault-2026.02.01")
        self.assertEqual(r["clashes"], [ok])
        self.assertEqual(self.clash_copy(ok), "a\ntheirs\nc\n")
        too_long = "Roblox/%s.md" % ("n" * 253)  # no disk holds it, so it is refused from the manifest alone
        self.assertFalse(rbxvaultsync.check_path(too_long))
        self.refused(mutate=lambda m: m["files"].append({"path": too_long, "sha256": sha("v"), "size": 1}))

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_removing_through_a_symlinked_base_copy_is_refused(self):
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        self.seed(self.P, "v1", "v1")
        self.seed("Coding workflow/Skills/y/SKILL.md", "Y", "Y")
        folder = os.path.join(rbxvaultsync.state_dir(), "base", "Coding workflow", "Skills", "x")
        shutil.move(os.path.join(folder, "SKILL.md"), os.path.join(outside, "SKILL.md"))
        os.rmdir(folder)
        os.symlink(outside, folder)  # base/Skills/x is now a link to a folder outside the record
        self.apply({"Coding workflow/Skills/y/SKILL.md": "Y"})
        self.assertTrue(os.path.exists(os.path.join(outside, "SKILL.md")))
        self.assertTrue(os.path.islink(folder))

    def test_upstream_paths_equal_after_casefold_are_refused(self):
        """The two upstream paths map to different local files, so only the upstream check can refuse them."""
        b = rbxvaultsync.read_base()
        b["renamed"] = {"X": "x-big"}
        os.makedirs(rbxvaultsync.state_dir(), exist_ok=True)
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        # same bytes: they are one staged file on a case-insensitive disk
        self.refused({"Coding workflow/Skills/X/a.md": "same", "Coding workflow/Skills/x/a.md": "same"})

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_knowledge_itself_may_be_a_symlink(self):
        real = tempfile.mkdtemp(prefix="portable ")
        self.addCleanup(shutil.rmtree, real, True)
        os.symlink(real, self.know)
        r = self.apply({self.P: "v"})
        self.assertEqual(r["added"], [self.P])
        self.assertEqual(self.get(self.P), "v")
        self.assertTrue(os.path.exists(os.path.join(real, "Coding workflow", "Skills", "x", "SKILL.md")))

    def test_loose_file_under_skills_is_refused(self):
        for loose in ("Skills/README.md", "Coding workflow/Skills/README.md"):
            self.assertFalse(rbxvaultsync.check_path(loose))
            self.refused({loose: "v"})

    def test_two_paths_for_one_local_file_are_refused(self):
        b = rbxvaultsync.read_base()
        b["renamed"] = {"x": "x-community"}
        os.makedirs(rbxvaultsync.state_dir(), exist_ok=True)
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        self.refused({self.P: "a", "Coding workflow/Skills/x-community/SKILL.md": "b"})
        self.refused({"Coding workflow/Skills/y/SKILL.md": "a", "Coding workflow/Skills/y/skill.md": "b"})

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_symlinked_vault_folders_are_refused(self):
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(os.path.join(self.know, "Coding workflow"))
        os.symlink(outside, os.path.join(self.know, "Coding workflow", "Skills"))
        with self.assertRaises(ValueError):
            self.apply({self.P: "v"})
        os.remove(os.path.join(self.know, "Coding workflow", "Skills"))
        os.symlink(outside, os.path.join(self.know, ".fridae-vault"))
        with self.assertRaises(ValueError):
            self.apply({self.P: "v"})
        self.assertEqual(os.listdir(outside), [])

    @unittest.skipUnless(os.name == "nt", "Windows junctions")
    def test_junction_vault_folders_are_refused(self):
        # a junction: the link any Windows account can make (no Developer Mode), which os.path.islink does not see
        import _winapi
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(os.path.join(self.know, "Coding workflow"))
        _winapi.CreateJunction(outside, os.path.join(self.know, "Coding workflow", "Skills"))
        with self.assertRaises(ValueError):
            self.apply({self.P: "v"})
        os.rmdir(os.path.join(self.know, "Coding workflow", "Skills"))
        os.makedirs(os.path.join(self.know, "Coding workflow", "Skills"))
        _winapi.CreateJunction(outside, os.path.join(self.know, "Coding workflow", "Skills", "x"))
        with self.assertRaises(ValueError):
            self.apply({self.P: "v", "Coding workflow/Skills/z/SKILL.md": "z"})
        self.assertEqual(os.listdir(outside), [])

    def test_base_is_saved_after_each_skill_folder(self):
        b = rbxvaultsync.read_base()
        b["declined"] = ["b"]
        os.makedirs(rbxvaultsync.state_dir(), exist_ok=True)
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        with mock.patch.object(rbxvaultsync, "_save_base", wraps=rbxvaultsync._save_base) as sv:
            self.apply({"Coding workflow/Skills/a/SKILL.md": "a", "Coding workflow/Skills/b/SKILL.md": "b", "Coding workflow/Skills/c/SKILL.md": "c"})
        self.assertEqual(sv.call_count, 4)  # a, b (declined), c, then the end

    # ---- a new skill that meets the library
    DESC = "Find the root cause of a bug before fixing it. Use when a test fails or something breaks."

    def user_skill(self, name, desc=DESC, body="Mine.", extra=None):
        d = self.mine(name)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: %s\ndescription: %s\n---\n\n%s\n" % (name, desc, body))
        for rel, text in (extra or {}).items():
            with open(os.path.join(d, rel), "w", encoding="utf-8") as f:
                f.write(text)
        return d

    def mine(self, name):
        """Where the user's own skill of that name sits: a category's Skills folder in Knowledge."""
        return os.path.join(self.know, "UI and UX", "Skills", name)

    def kit_skill(self, name, owner, desc="Something else entirely about crochet."):
        d = os.path.join(self.kit, "vault", "Fridae", "Skills", name)
        os.makedirs(d, exist_ok=True)
        with open(os.path.join(d, "SKILL.md"), "w", encoding="utf-8") as f:
            f.write("---\nname: %s\ndescription: %s\nowner: %s\n---\n\nKit.\n" % (name, desc, owner))
        return d

    def vfiles(self, name, desc=DESC, body="Theirs."):
        return {"Coding workflow/Skills/%s/SKILL.md" % name: "---\nname: %s\ndescription: %s\n---\n\n%s\n" % (name, desc, body),
                "Coding workflow/Skills/%s/ref.md" % name: "ref of " + name}

    def waiting_one(self, **kw):
        """A user debugging and a vault debug-helper that overlaps it; returns the one open decision."""
        self.user_skill("debugging")
        r = self.apply(self.vfiles("debug-helper", **kw))
        self.assertEqual(r["incoming"], ["debug-helper"])
        (dec,) = rbxskills.pending()
        return dec

    def test_overlapping_newcomer_waits(self):
        dec = self.waiting_one()
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper")))
        self.assertEqual(dec["from"], "vault")
        self.assertEqual((dec["a"], dec["b"], dec["reason"]), ("debugging", "debug-helper", "overlap"))
        self.assertEqual(dec["source"], "Fridae vault vault-2026.01.01")
        self.assertEqual(dec["b_dir"], os.path.join(rbxvaultsync.incoming_dir(), "debug-helper"))
        self.assertTrue(os.path.isfile(os.path.join(dec["b_dir"], "ref.md")))
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debugging"])
        self.assertEqual(rbxvaultsync.read_base()["waiting"], {"debug-helper": "vault-2026.01.01"})
        self.assertEqual(rbxvaultsync.read_base()["files"], {})

    def test_replace_moves_it_in_and_sets_mine_aside(self):
        dec = self.waiting_one()
        rbxvaultsync.decide_vault(dec, "replace", None)
        lib = {e["id"]: e for e in rbxskills.library()}
        self.assertEqual(list(lib), ["debug-helper"])
        self.assertEqual(lib["debug-helper"]["origin"], "vault")
        self.assertTrue(os.path.isdir(os.path.join(rbxskills.user_dir(), ".replaced", "debugging")))
        base = rbxvaultsync.read_base()
        for f in ("SKILL.md", "ref.md"):
            p = "Coding workflow/Skills/debug-helper/" + f
            self.assertEqual(base["files"][p], sha(self.get(p)))
            with open(os.path.join(rbxvaultsync.state_dir(), "base", *p.split("/")), encoding="utf-8") as h:
                self.assertEqual(h.read(), self.get(p))
        self.assertEqual(base["waiting"], {})
        self.assertFalse(os.path.exists(dec["b_dir"]))
        self.assertEqual(rbxskills.pending(), [])
        self.apply(self.vfiles("debug-helper", body="Theirs v2."), release="vault-2026.02.01")  # follows upstream
        self.assertIn("Theirs v2.", self.get("Coding workflow/Skills/debug-helper/SKILL.md"))

    def test_accept_all_settles_vault_decisions(self):
        dec = self.waiting_one()
        done = rbxskills.decide(dec["id"], "replace")
        self.assertEqual(done["state"], "done")
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debug-helper"])

    def test_keep_declines_future_versions(self):
        dec = self.waiting_one()
        rbxskills.decide(dec["id"], "keep")
        base = rbxvaultsync.read_base()
        self.assertIn("debug-helper", base["declined"])
        self.assertEqual(base["waiting"], {})
        self.assertFalse(os.path.exists(dec["b_dir"]))
        self.assertTrue(os.path.isdir(os.path.join(rbxvaultsync.state_dir(), "removed")))
        self.assertTrue(os.path.isdir(self.mine("debugging")))
        before = self.snapshot()
        r = self.apply(self.vfiles("debug-helper", body="v2"), release="vault-2026.02.01")
        self.assertEqual(r["declined"], ["debug-helper"])
        after = self.snapshot()
        after.pop(os.path.join(".fridae-vault", "base.json"))
        before.pop(os.path.join(".fridae-vault", "base.json"))
        self.assertEqual(after, before)

    def test_keep_both_renames(self):
        dec = self.waiting_one()
        rbxskills.decide(dec["id"], "keep_both")
        self.assertEqual(rbxvaultsync.read_base()["renamed"], {"debug-helper": "debug-helper-community"})
        self.assertIn("name: debug-helper-community", self.get("Coding workflow/Skills/debug-helper-community/SKILL.md"))
        self.assertEqual(sorted(e["id"] for e in rbxskills.library()), ["debug-helper-community", "debugging"])
        self.assertEqual(rbxvaultsync.read_base()["files"]["Coding workflow/Skills/debug-helper/ref.md"], sha("ref of debug-helper"))
        self.apply({"Coding workflow/Skills/debug-helper/SKILL.md": self.get("Coding workflow/Skills/debug-helper-community/SKILL.md"),
                    "Coding workflow/Skills/debug-helper/ref.md": "ref v2"}, release="vault-2026.02.01")
        self.assertEqual(self.get("Coding workflow/Skills/debug-helper-community/ref.md"), "ref v2")
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper")))

    def test_keep_both_name_taken_goes_to_next_free(self):
        dec = self.waiting_one()
        self.put("Coding workflow/Skills/debug-helper-community/SKILL.md", "x")
        rbxskills.decide(dec["id"], "keep_both")
        self.assertEqual(rbxvaultsync.read_base()["renamed"], {"debug-helper": "debug-helper-community-2"})

    def test_own_share_comes_back_without_a_card(self):
        d = self.user_skill("tidy", "Tidy up a project folder.", extra={"notes.md": "n"})
        h = rbxskills.folder_hash(d)
        rbxskills._write_json(os.path.join(d, rbxskills.SHARED_FILE),
                              {"sent": [{"name": "Tidy", "hash": h, "pr": "https://x/1", "at": 1}]})
        r = self.apply(self.vfiles("tidy", "Tidy up a project folder."))
        self.assertEqual(r["settled"], ["tidy"])
        self.assertEqual(len(r["added"]), 2)
        self.assertTrue(os.path.isdir(os.path.join(rbxskills.user_dir(), ".replaced", "tidy")))
        self.assertFalse(os.path.exists(d))
        self.assertEqual(rbxskills.pending(), [])
        self.assertEqual([e["origin"] for e in rbxskills.library()], ["vault"])

    def test_edited_share_opens_a_decision(self):
        d = self.user_skill("tidy", "Tidy up a project folder.")
        h = rbxskills.folder_hash(d)
        rbxskills._write_json(os.path.join(d, rbxskills.SHARED_FILE), {"sent": [{"name": "tidy", "hash": h}]})
        with open(os.path.join(d, "extra.md"), "w") as f:
            f.write("edited after sending")
        r = self.apply(self.vfiles("tidy", "Tidy up a project folder."))
        self.assertEqual(r["incoming"], ["tidy"])
        self.assertEqual(r["settled"], [])
        self.assertTrue(os.path.isdir(d))
        self.assertEqual(len(rbxskills.pending()), 1)

    def test_app_name_is_declined(self):
        self.kit_skill("critic", "app")
        r = self.apply({"Coding workflow/Skills/critic/SKILL.md": "---\nname: critic\n---\nx", "Coding workflow/Skills/fine/SKILL.md": "f"})
        self.assertEqual(r["declined"], ["critic"])
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/critic")))
        self.assertIn("critic", rbxvaultsync.read_base()["declined"])
        self.assertTrue(os.path.exists(self.local("Coding workflow/Skills/fine/SKILL.md")))

    def test_app_only_name_is_declined_and_never_listed(self):
        r = self.apply({"Coding workflow/Skills/docs/SKILL.md": "---\nname: docs\n---\nx"})
        self.assertEqual(r["declined"], ["docs"])
        self.assertIn("docs", rbxvaultsync.read_base()["declined"])
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/docs")))
        self.put("Coding workflow/Skills/computer-use/SKILL.md", "---\nname: computer-use\ndescription: d\n---\nx")
        self.assertEqual(rbxskills.library(), [])

    def test_identical_body_is_declined_as_already_had(self):
        self.user_skill("mine", "Totally different words here.", body="Same body.\nTwo lines.  ")
        files = {"Coding workflow/Skills/theirs/SKILL.md": "---\nname: theirs\ndescription: Other words about crochet.\n---\n"
                                           "\nSame body.  \nTwo lines.\n\n"}
        r = self.apply(files)
        self.assertEqual(r["declined"], ["theirs"])
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/theirs")))
        self.assertNotIn("theirs", rbxvaultsync.read_base()["declined"])
        self.assertEqual(rbxskills.pending(), [])

    def test_unrelated_newcomer_installs(self):
        self.user_skill("debugging")
        r = self.apply(self.vfiles("crochet", "Stitch a granny square blanket with wool."))
        self.assertEqual(len(r["added"]), 2)
        self.assertEqual(rbxskills.pending(), [])

    def test_newer_release_replaces_the_waiting_copy_and_clears_the_recommendation(self):
        dec = self.waiting_one()
        decs = rbxskills._decisions()
        decs[0]["recommendation"] = {"choice": "replace"}
        rbxskills._save_decisions(decs)
        r = self.apply(self.vfiles("debug-helper", body="Theirs v2."), release="vault-2026.02.01")
        self.assertEqual(r["incoming"], ["debug-helper"])
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper")))
        with open(os.path.join(dec["b_dir"], "SKILL.md"), encoding="utf-8") as f:
            self.assertIn("Theirs v2.", f.read())
        (again,) = rbxskills.pending()
        self.assertEqual(again["id"], dec["id"])
        self.assertIsNone(again["recommendation"])
        self.assertEqual(rbxvaultsync.read_base()["waiting"], {"debug-helper": "vault-2026.02.01"})
        self.assertEqual(len(rbxskills._decisions()), 1)

    def test_replace_a_shipped_skill_supersedes_it(self):
        self.kit_skill("debugging", "shipped", self.DESC)
        self.apply(self.vfiles("debug-helper"))
        (dec,) = rbxskills.pending()
        rbxskills.decide(dec["id"], "replace")
        self.assertEqual(rbxvaultsync.read_base()["patch"]["debug-helper"]["supersedes"], ["debugging"])
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debug-helper"])

    def test_replace_an_app_skill_is_refused(self):
        self.kit_skill("debugging", "app", self.DESC)
        self.apply(self.vfiles("debug-helper"))
        (dec,) = rbxskills.pending()
        with self.assertRaises(ValueError) as cm:
            rbxskills.decide(dec["id"], "replace")
        self.assertEqual(str(cm.exception), rbxskills.APP_SKILL)
        self.assertTrue(os.path.isdir(dec["b_dir"]))
        self.assertEqual(len(rbxskills.pending()), 1)

    def test_merge_edits_the_one_in_use_and_declines(self):
        dec = self.waiting_one()
        rbxskills.decide(dec["id"], "merge", "---\nname: debugging\ndescription: Merged.\n---\n\nBoth.\n")
        mine = os.path.join(self.mine("debugging"), "SKILL.md")
        with open(mine, encoding="utf-8") as f:
            self.assertIn("Both.", f.read())
        self.assertTrue(os.path.isdir(os.path.join(rbxskills.user_dir(), ".replaced", "debugging")))
        base = rbxvaultsync.read_base()
        self.assertIn("debug-helper", base["declined"])
        self.assertEqual(base["waiting"], {})
        self.assertFalse(os.path.exists(dec["b_dir"]))
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper")))

    def test_decide_vault_refuses_a_folder_outside_the_known_places(self):
        dec = self.waiting_one()
        outside = os.path.join(self.root, "elsewhere")
        os.makedirs(outside)
        decs = rbxskills._decisions()
        decs[0]["b_dir"] = outside
        rbxskills._save_decisions(decs)
        for choice in ("replace", "keep", "keep_both"):
            with self.assertRaises(ValueError):
                rbxskills.decide(dec["id"], choice)
        self.assertTrue(os.path.isdir(outside))

    def test_locks_are_taken_vault_first_then_library(self):
        dec = self.waiting_one()
        order = []
        real = rbxskills._locked

        import contextlib

        @contextlib.contextmanager
        def spy(root):
            order.append(os.path.basename(root))
            with real(root):
                yield
        with mock.patch.object(rbxskills, "_locked", spy):
            rbxskills.decide(dec["id"], "keep")
        self.assertEqual(order, [".fridae-vault", "Knowledge"])

    def test_upstream_change_reaches_a_keep_both_copy_cleanly(self):
        dec = self.waiting_one()
        rbxskills.decide(dec["id"], "keep_both")
        base = rbxvaultsync.read_base()
        up = self.vfiles("debug-helper")["Coding workflow/Skills/debug-helper/SKILL.md"]
        self.assertEqual(base["files"]["Coding workflow/Skills/debug-helper/SKILL.md"], sha(up))  # upstream's hash, for the fetcher
        r = self.apply(self.vfiles("debug-helper", desc=self.DESC + " Also for crashes."), release="vault-2026.02.01")
        p = "Coding workflow/Skills/debug-helper/SKILL.md"
        self.assertTrue(p in r["updated"] or p in r["merged"], r)
        self.assertEqual(r["clashes"], [])
        text = self.get("Coding workflow/Skills/debug-helper-community/SKILL.md")
        self.assertIn("name: debug-helper-community", text)
        self.assertIn("Also for crashes.", text)
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper-community/SKILL (Fridae update).md")))

    def test_replace_a_vault_skill_moves_it_to_removed_and_declines_it(self):
        OLD = self.vfiles("old-way", "Stitch a granny square blanket with wool.")
        self.apply(OLD)
        self.apply({**OLD, **self.vfiles("debug-helper", "Stitch a granny square blanket with wool. Use it for wool.",
                                         body="Newer.")}, release="vault-2026.02.01")
        (dec,) = rbxskills.pending()
        self.assertEqual(dec["a"], "old-way")
        rbxskills.decide(dec["id"], "replace")
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debug-helper"])
        self.assertTrue(os.path.isdir(os.path.join(rbxvaultsync.state_dir(), "removed", "vault-2026.02.01",
                                                   "Skills", "old-way")))
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/old-way")))
        base = rbxvaultsync.read_base()
        self.assertIn("old-way", base["declined"])
        self.assertEqual([p for p in base["files"] if "old-way" in p], [])
        self.assertIn("Coding workflow/Skills/debug-helper/SKILL.md", base["files"])

    def test_library_is_read_once_for_thirty_newcomers(self):
        words = ["alpha", "bravo", "cobalt", "delta", "ember", "fjord", "garnet", "harbor", "indigo", "juniper"]
        files = {}
        for i in range(30):
            n = "s%02d%s" % (i, words[i % 10])
            files.update(self.vfiles(n, "%s %s %s unique%d tale" % (words[i % 10], words[(i * 3 + 1) % 10], n, i * 7919),
                                     body="Body number %d about %s." % (i, n)))
        with mock.patch.object(rbxskills, "library", wraps=rbxskills.library) as lib:
            r = self.apply(files)
        self.assertEqual(len(r["added"]), 60)
        self.assertEqual(lib.call_count, 1)

    def test_a_second_newcomer_sees_the_first_one_installed(self):
        files = {**self.vfiles("first-one", body="One."), **self.vfiles("first-two", body="Two.")}
        r = self.apply(files)
        self.assertEqual(r["incoming"], ["first-two"])
        self.assertTrue(os.path.exists(self.local("Coding workflow/Skills/first-one/SKILL.md")))

    def test_upstream_rename_same_body_installs_the_new_name(self):
        self.apply(self.vfiles("old-name", "Stitch a granny square blanket with wool."))
        r = self.apply(self.vfiles("new-name", "Stitch a granny square blanket with wool.", body="Theirs."),
                       release="vault-2026.02.01")
        self.assertEqual(r["declined"], [])
        self.assertEqual([e["id"] for e in rbxskills.library()], ["new-name"])
        self.assertEqual(rbxskills.pending(), [])

    def test_upstream_rename_edited_body_asks_no_card(self):
        self.apply(self.vfiles("old-name", "Stitch a granny square blanket with wool.", body="Old."))
        r = self.apply(self.vfiles("new-name", "Stitch a granny square blanket with wool.", body="Edited."),
                       release="vault-2026.02.01")
        self.assertEqual(r["incoming"], [])
        self.assertEqual([e["id"] for e in rbxskills.library()], ["new-name"])
        self.assertEqual(rbxskills.pending(), [])

    def failing_second_record(self):
        real, calls = rbxvaultnew._record_base, []

        def fake(*a, **k):
            calls.append(1)
            if len(calls) == 2:
                raise OSError("disk full")
            return real(*a, **k)
        return mock.patch.object(rbxvaultnew, "_record_base", fake)

    def test_failed_replace_is_rolled_back_whole(self):
        dec = self.waiting_one()
        before = [e["id"] for e in rbxskills.library()]
        with self.failing_second_record(), self.assertRaises(OSError):
            rbxskills.decide(dec["id"], "replace")
        self.assertEqual([e["id"] for e in rbxskills.library()], before)
        self.assertEqual([d["id"] for d in rbxskills.pending()], [dec["id"]])
        self.assertTrue(os.path.isfile(os.path.join(dec["b_dir"], "ref.md")))
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/debug-helper")))
        self.assertEqual(rbxvaultsync.read_base()["files"], {})
        self.assertTrue(os.path.isdir(self.mine("debugging")))
        rbxskills.decide(dec["id"], "replace")  # and it can be tried again
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debug-helper"])

    def test_failed_keep_both_is_rolled_back_whole(self):
        dec = self.waiting_one()
        with self.failing_second_record(), self.assertRaises(OSError):
            rbxskills.decide(dec["id"], "keep_both")
        self.assertEqual([e["id"] for e in rbxskills.library()], ["debugging"])
        self.assertTrue(os.path.isdir(dec["b_dir"]))
        self.assertEqual(rbxvaultsync.read_base()["renamed"], {})

    def test_library_lock_timeout_on_a_waiting_skill_does_not_abort_the_update(self):
        self.waiting_one()
        with mock.patch.object(rbxvaultnew, "_renew", side_effect=rbxpaths.KitError("busy")):
            r = self.apply({**self.vfiles("debug-helper", body="v2"), **self.vfiles("crochet", "Stitch wool.")},
                           release="vault-2026.02.01")
        self.assertEqual(len(r["errors"]), 1)
        self.assertTrue(os.path.exists(self.local("Coding workflow/Skills/crochet/SKILL.md")))

    def test_merge_into_a_vault_skill_makes_a_user_skill_and_removes_the_vault_one(self):
        OLD = self.vfiles("old-way", "Stitch a granny square blanket with wool.", body="Old.")
        self.apply(OLD)
        self.apply({**OLD, **self.vfiles("debug-helper", "Stitch a granny square blanket with wool.", body="Newer.")},
                   release="vault-2026.02.01")
        (dec,) = rbxskills.pending()
        rbxskills.decide(dec["id"], "merge", "---\nname: old-way\ndescription: Merged.\n---\n\nBoth.\n")
        (e,) = rbxskills.library()
        self.assertEqual((e["id"], e["origin"]), ("old-way", "user"))
        # the user's merged copy takes the vault copy's place (same name, same category), and is the user's now
        self.assertEqual(os.path.realpath(e["dir"]), os.path.realpath(self.local("Coding workflow/Skills/old-way")))
        self.assertNotIn(os.path.realpath(e["dir"]), {os.path.realpath(d) for d in rbxvaultsync.vault_skill_dirs()})
        self.assertTrue(os.path.isdir(os.path.join(rbxvaultsync.state_dir(), "removed", "vault-2026.02.01",
                                                   "Skills", "old-way")))
        base = rbxvaultsync.read_base()
        self.assertIn("debug-helper", base["declined"])
        self.assertIn("old-way", base["declined"])
        self.assertEqual([p for p in base["files"] if "old-way" in p], [])
        self.apply(self.vfiles("old-way", "Stitch a granny square blanket with wool.", body="Old v2."),
                   release="vault-2026.03.01")  # an update never touches the merged user skill
        self.assertEqual([s["origin"] for s in rbxskills.library() if s["id"] == "old-way"], ["user"])
        self.assertIn("Both.", self.get_text(e["dir"]))

    def get_text(self, d):
        with open(os.path.join(d, "SKILL.md"), encoding="utf-8") as f:
            return f.read()

    def test_replace_a_hand_made_folder_beside_the_vaults_is_the_users_and_is_not_declined(self):
        """A folder the user made in a category's Skills folder, the vault's skills beside it, is their own skill."""
        self.put("Coding workflow/Skills/mine/SKILL.md", "---\nname: mine\ndescription: Stitch a granny square blanket with wool.\n---\n\nB\n")
        self.apply(self.vfiles("debug-helper", "Stitch a granny square blanket with wool.", body="Newer."))
        (dec,) = rbxskills.pending()
        rbxskills.decide(dec["id"], "replace")
        self.assertEqual(rbxvaultsync.read_base()["declined"], [])
        self.assertTrue(os.path.isdir(os.path.join(rbxskills.user_dir(), ".replaced", "mine")))
        self.assertFalse(os.path.exists(self.local("Coding workflow/Skills/mine")))

    def test_keep_both_avoids_a_name_a_library_skill_has(self):
        self.user_skill("debug-helper-community", "Something about crochet wool.")
        dec = self.waiting_one()
        rbxskills.decide(dec["id"], "keep_both")
        self.assertEqual(rbxvaultsync.read_base()["renamed"], {"debug-helper": "debug-helper-community-2"})

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_symlinked_vault_folder_on_decide_gives_a_plain_message(self):
        dec = self.waiting_one()
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(os.path.join(self.know, "Coding workflow"), exist_ok=True)
        os.symlink(outside, os.path.join(self.know, "Coding workflow", "Skills"))
        with self.assertRaises(ValueError) as cm:
            rbxskills.decide(dec["id"], "replace")
        self.assertEqual(str(cm.exception), rbxvaultsync.BAD)

    def test_a_vault_decision_waits_only_while_its_folder_is_in_incoming(self):
        dec = self.waiting_one()
        outside = os.path.join(self.root, "elsewhere")
        os.makedirs(outside)
        decs = rbxskills._decisions()
        decs[0]["b_dir"] = outside
        rbxskills._save_decisions(decs)
        self.assertEqual(rbxskills.pending(), [])
        self.assertEqual(rbxskills._decisions()[0]["state"], "gone")

    # ---- the category layout: <Category>/Skills/<skill>/, and the old layout's Skills/<skill>/ moved into it
    TIDY = "---\nname: tidy\ndescription: Put things away when you finish with them.\n---\n\nPut things away.\n"

    def test_category_path_rules_match_vault_sync_rs(self):
        for bad in BAD_PATHS:
            self.assertFalse(rbxvaultsync.check_path(bad), bad)
        for good in GOOD_PATHS:
            self.assertTrue(rbxvaultsync.check_path(good), good)
        self.assertEqual(rbxvaultsync.unit_of("Roblox/Skills/a/ref/x.md"), "Roblox/Skills/a")
        self.assertEqual(rbxvaultsync.unit_of("UI and UX/Skills/tidy/SKILL.md"), "UI and UX/Skills/tidy")
        self.assertEqual(rbxvaultsync.unit_of("Roblox/Skills.md"), "Roblox/Skills.md")
        for unit in ("Roblox/Skills/a", "UI and UX/Skills/tidy", "Skills/a"):
            self.assertTrue(rbxvaultsync.is_skill_unit(unit), unit)
        for not_one in ("Roblox/Skills", "Roblox", "Skills", "Roblox/Skills/a/b", "Roblox/Games/Skills/a", ".x/Skills/a",
                        "Roblox/Skills/.a"):
            self.assertFalse(rbxvaultsync.is_skill_unit(not_one), not_one)
        # a release holding any of them changes nothing
        for bad in ("Roblox/Games/Tower Run/House rules.md", "Coding workflow/Skills/README.md", ".fridae-vault/x.md"):
            self.refused(mutate=lambda m, bad=bad: m["files"].append({"path": bad, "sha256": sha("z"), "size": 1}))

    @unittest.skipUnless(LINKS, NO_LINKS)
    def test_a_link_in_a_category_skills_folder_is_refused(self):
        outside = tempfile.mkdtemp(prefix="outside ")
        self.addCleanup(shutil.rmtree, outside, True)
        os.makedirs(self.local("UI and UX"))
        os.symlink(outside, self.local("UI and UX/Skills"))
        with self.assertRaises(ValueError):
            self.apply({"UI and UX/Skills/tidy/SKILL.md": self.TIDY})
        self.assertEqual(os.listdir(outside), [])

    def test_two_skills_of_one_name_in_two_categories_are_refused(self):
        self.refused({"Roblox/Skills/tidy/SKILL.md": "a", "UI and UX/Skills/Tidy/SKILL.md": "b"})
        self.refused({"Roblox/Skills/tidy/SKILL.md": "a", "Skills/tidy/SKILL.md": "b"})

    def test_an_old_layout_release_lands_in_categories(self):
        import rbxcategories
        cat = rbxcategories.choose("tidy", "Put things away when you finish with them.")
        unit = cat + "/Skills/tidy"
        r = self.apply({"Skills/tidy/SKILL.md": self.TIDY, "Skills/tidy/ref.md": "r1", "Roblox/A.md": "a"})
        self.assertEqual(sorted(r["added"]), sorted([unit + "/SKILL.md", unit + "/ref.md", "Roblox/A.md"]))
        self.assertEqual(self.get(unit + "/ref.md"), "r1")
        self.assertFalse(os.path.exists(self.local("Skills")))
        self.assertEqual(sorted(rbxvaultsync.read_base()["files"]), sorted([unit + "/SKILL.md", unit + "/ref.md", "Roblox/A.md"]))
        # the same old-layout release again changes nothing; a newer one updates it where it is
        r = self.apply({"Skills/tidy/SKILL.md": self.TIDY, "Skills/tidy/ref.md": "r1", "Roblox/A.md": "a"})
        for k in ("added", "updated", "merged", "clashes", "removed", "incoming", "errors"):
            self.assertEqual(r[k], [], k)
        # the user moves it to another category in Finder: the folders are the truth
        os.makedirs(self.local("UI and UX/Skills"))
        os.rename(self.local(unit), self.local("UI and UX/Skills/tidy"))
        r = self.apply({"Skills/tidy/SKILL.md": self.TIDY, "Skills/tidy/ref.md": "r2", "Roblox/A.md": "a"},
                       release="vault-2026.02.01")
        self.assertEqual((r["updated"], r["clashes"], r["removed"], r["added"]), ([unit + "/ref.md"], [], [], []))
        self.assertEqual(self.get("UI and UX/Skills/tidy/ref.md"), "r2")
        self.assertFalse(os.path.exists(self.local(unit)))
        # the vault files it in a category of its own: the record follows, the folder stays where the user put it
        r = self.apply({"Roblox/Skills/tidy/SKILL.md": self.TIDY, "Roblox/Skills/tidy/ref.md": "r3", "Roblox/A.md": "a"},
                       release="vault-2026.03.01")
        self.assertEqual((r["updated"], r["clashes"], r["removed"], r["added"]),
                         (["Roblox/Skills/tidy/ref.md"], [], [], []), r)
        self.assertEqual(self.get("UI and UX/Skills/tidy/ref.md"), "r3")
        self.assertEqual(sorted(rbxvaultsync.read_base()["files"]),
                         ["Roblox/A.md", "Roblox/Skills/tidy/SKILL.md", "Roblox/Skills/tidy/ref.md"])
        self.assertFalse(os.path.exists(self.local("Roblox/Skills")))

    def test_an_old_layout_release_follows_the_category_a_skill_is_already_in(self):
        """A skill of that name already in a category (the vault's, recorded there, or a folder found there) gets
        the old-layout release's files there; declined and renamed, kept by name, still hold."""
        self.seed("Game audio/Skills/mix/SKILL.md", "m1", "m1")
        b = rbxvaultsync.read_base()
        b["declined"], b["renamed"] = ["no"], {"x": "x-community"}
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        self.put("UI and UX/Skills/x-community/SKILL.md", "---\nname: x-community\n---\nx")
        self.seed("UI and UX/Skills/x/SKILL.md", "---\nname: x\n---\nx", None)
        os.remove(rbxvaultsync.base_path())
        b["files"] = {"Game audio/Skills/mix/SKILL.md": sha("m1"), "UI and UX/Skills/x/SKILL.md": sha("---\nname: x\n---\nx")}
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        r = self.apply({"Skills/mix/SKILL.md": "m2", "Skills/no/SKILL.md": "n", "Skills/x/SKILL.md": "---\nname: x\n---\nx v2"})
        self.assertEqual(self.get("Game audio/Skills/mix/SKILL.md"), "m2")
        self.assertEqual(self.get("UI and UX/Skills/x-community/SKILL.md"), "---\nname: x-community\n---\nx v2")
        self.assertEqual(r["declined"], ["no"])
        self.assertEqual((r["clashes"], r["removed"], r["errors"]), ([], [], []))
        self.assertEqual(sorted(rbxvaultsync.read_base()["files"]),
                         ["Game audio/Skills/mix/SKILL.md", "UI and UX/Skills/x/SKILL.md"])
        for top in ("Skills", "Other"):
            self.assertFalse(os.path.exists(self.local(top)), top)

    def test_a_roblox_game_folder_is_never_touched(self):
        self.put("Roblox/Games/Tower Run/House rules.md", "mine")
        before = self.snapshot()
        self.refused({"Roblox/Games/Tower Run/House rules.md": "theirs"})
        self.apply({"Roblox/A.md": "a"})
        self.apply({"Roblox/B.md": "b"}, release="vault-2026.02.01")  # A.md dropped upstream: Games/ is never looked at
        self.assertEqual(self.get("Roblox/Games/Tower Run/House rules.md"), "mine")
        self.assertEqual({k: v for k, v in self.snapshot().items() if "Games" in k},
                         {k: v for k, v in before.items() if "Games" in k})

    def test_a_note_republished_at_a_new_path_keeps_its_record_and_the_users_edit(self):
        self.seed("Roblox/Buffers.md", "a\nb\nc\nd\ne\n", "a\nmine\nc\nd\ne\n")
        self.seed("Roblox/Glossary.md", "g", "g")
        r = self.apply({"Roblox/02 Luau/Buffers.md": "a\nb\nc\nd\ne\n", "Roblox/Glossary.md": "g"})
        self.assertEqual((r["removed"], r["added"], r["clashes"], r["errors"]), ([], [], [], []), r)
        self.assertEqual(self.get("Roblox/02 Luau/Buffers.md"), "a\nmine\nc\nd\ne\n")
        self.assertFalse(os.path.exists(self.local("Roblox/Buffers.md")))
        base = rbxvaultsync.read_base()
        self.assertEqual(base["files"], {"Roblox/02 Luau/Buffers.md": sha("a\nb\nc\nd\ne\n"), "Roblox/Glossary.md": sha("g")})
        # the next change upstream combines with the user's, at the new path
        r = self.apply({"Roblox/02 Luau/Buffers.md": "a\nb\nc\nd\nE\n", "Roblox/Glossary.md": "g"}, release="vault-2026.02.01")
        self.assertEqual(r["merged"], ["Roblox/02 Luau/Buffers.md"])
        self.assertEqual(self.get("Roblox/02 Luau/Buffers.md"), "a\nmine\nc\nd\nE\n")

    def old_layout(self):
        """A computer from before categories: the vault's skills in Knowledge/Skills, the base record keyed there,
        with a user edit, a file the user deleted, an open clash and a skill the user renamed."""
        self.seed("Skills/tidy/SKILL.md", self.TIDY, self.TIDY + "Mine too.\n")
        self.seed("Skills/tidy/ref.md", "r1", None)
        self.seed("Skills/x/SKILL.md", "a\nb\nc\n", "a\nmine\nc\n")
        self.seed("Skills/kb/SKILL.md", "---\nname: kb\n---\nk", "---\nname: kb-community\n---\nk")
        b = rbxvaultsync.read_base()
        b["deleted"] = ["Skills/tidy/ref.md"]
        b["renamed"] = {"kb": "kb-community"}
        b["clashes"] = {"Skills/x": {"release": "vault-2025.12.01", "kind": "skill", "paths": ["Skills/x/SKILL.md"],
                                     "made": 1}}
        rbxskills._write_json(rbxvaultsync.base_path(), b)
        os.rename(self.local("Skills/kb"), self.local("Skills/kb-community"))
        clash = os.path.join(rbxvaultsync.clash_dir(), "Skills", "x", "SKILL.md")
        os.makedirs(os.path.dirname(clash))
        with open(clash, "w", encoding="utf-8", newline="") as f:
            f.write("a\ntheirs\nc\n")
        rbxskills._write_json(os.path.join(rbxvaultsync.state_dir(), rbxvaultsync.SHARED_UNITS),
                              {"Skills/tidy": [{"hash": "h"}]})

    def test_relayout_moves_the_old_skills_and_carries_every_record(self):
        import rbxcategories
        self.old_layout()
        cat = {n: rbxcategories.choose(n, d) for n, d in (("tidy", "Put things away when you finish with them."),
                                                         ("x", ""), ("kb", ""))}
        out = rbxvaultsync.relayout()
        self.assertEqual(sorted((m["from"], m["to"]) for m in out["moved"]),
                         sorted([("Skills/kb-community", cat["kb"] + "/Skills/kb-community"),
                                 ("Skills/tidy", cat["tidy"] + "/Skills/tidy"), ("Skills/x", cat["x"] + "/Skills/x")]))
        self.assertEqual((out["carried"], out["left"]), (4, []))
        self.assertFalse(os.path.exists(self.local("Skills")))
        tidy, x = cat["tidy"] + "/Skills/tidy", cat["x"] + "/Skills/x"
        self.assertEqual(self.get(tidy + "/SKILL.md"), self.TIDY + "Mine too.\n")
        self.assertEqual(self.get(cat["kb"] + "/Skills/kb-community/SKILL.md"), "---\nname: kb-community\n---\nk")
        base = rbxvaultsync.read_base()
        self.assertEqual(sorted(base["files"]), sorted([tidy + "/SKILL.md", tidy + "/ref.md", x + "/SKILL.md",
                                                        cat["kb"] + "/Skills/kb/SKILL.md"]))
        self.assertEqual(base["deleted"], [tidy + "/ref.md"])
        self.assertEqual(list(base["clashes"]), [x])
        self.assertEqual(base["clashes"][x]["paths"], [x + "/SKILL.md"])
        self.assertEqual(self.clash_copy(x + "/SKILL.md"), "a\ntheirs\nc\n")
        with open(os.path.join(rbxvaultsync.state_dir(), "base", *tidy.split("/"), "SKILL.md"), encoding="utf-8") as f:
            self.assertEqual(f.read(), self.TIDY)
        self.assertEqual(rbxskills._read_json(os.path.join(rbxvaultsync.state_dir(), rbxvaultsync.SHARED_UNITS), {}),
                         {tidy: [{"hash": "h"}]})
        self.assertEqual(rbxvaultsync.relayout(), {"moved": [], "carried": 0, "left": []}, "a second run does nothing")
        # a later old-layout release asks nothing new and deletes nothing: the moves were never a delete and an add
        r = self.apply({"Skills/tidy/SKILL.md": self.TIDY.replace("when you finish", "as soon as you finish"),
                        "Skills/tidy/ref.md": "r2", "Skills/x/SKILL.md": "a\ntheirs\nc\n",
                        "Skills/kb/SKILL.md": "---\nname: kb\n---\nk v2"}, release="vault-2026.02.01")
        self.assertEqual((r["removed"], r["added"], r["errors"]), ([], [], []), r)
        self.assertEqual(r["clashes"], [x])  # the clash that was waiting, still waiting: no new one
        self.assertEqual(r["skipped_deleted"], [tidy + "/ref.md"])
        self.assertEqual(sorted(r["merged"] + r["updated"]), sorted([tidy + "/SKILL.md", cat["kb"] + "/Skills/kb/SKILL.md"]))
        self.assertEqual(self.get(tidy + "/SKILL.md"), self.TIDY.replace("when you finish", "as soon as you finish") + "Mine too.\n")
        self.assertEqual(self.get(cat["kb"] + "/Skills/kb-community/SKILL.md"), "---\nname: kb-community\n---\nk v2")
        self.assertFalse(os.path.exists(self.local(tidy + "/ref.md")))
        self.assertFalse(os.path.exists(self.local("Skills")))

    def test_relayout_with_nothing_to_do_changes_nothing(self):
        self.assertEqual(rbxvaultsync.relayout(), {"moved": [], "carried": 0, "left": []})
        self.assertFalse(os.path.exists(self.know))
        self.apply({"Coding workflow/Skills/a/SKILL.md": "a", "Roblox/A.md": "x"})
        before = self.snapshot()
        self.assertEqual(rbxvaultsync.relayout(self.know), {"moved": [], "carried": 0, "left": []})
        self.assertEqual(self.snapshot(), before)

    def test_relayout_leaves_a_skill_whose_name_a_category_has(self):
        self.seed("Skills/tidy/SKILL.md", self.TIDY, self.TIDY)
        self.put("UI and UX/Skills/tidy/SKILL.md", "my own tidy")
        out = rbxvaultsync.relayout()
        self.assertEqual(out, {"moved": [], "carried": 0,
                               "left": [{"skill": "Skills/tidy", "why": "UI and UX/Skills/tidy is there already"}]})
        self.assertEqual(self.get("Skills/tidy/SKILL.md"), self.TIDY)
        self.assertEqual(self.get("UI and UX/Skills/tidy/SKILL.md"), "my own tidy")
        self.assertEqual(list(rbxvaultsync.read_base()["files"]), ["Skills/tidy/SKILL.md"])

    def test_a_failed_relayout_puts_everything_back(self):
        self.old_layout()
        before = self.snapshot()
        with mock.patch.object(rbxvaultsync, "_save_base", side_effect=OSError("disk full")):
            with self.assertRaises(OSError):
                rbxvaultsync.relayout()
        self.assertEqual(self.snapshot(), before)
        out = rbxvaultsync.relayout()  # and it can be run again
        self.assertEqual(len(out["moved"]), 3)

    def test_pull_newest_moves_the_old_layout_first(self):
        self.old_layout()
        r = self.apply({"Coding workflow/Skills/tidy/SKILL.md": self.TIDY, "Coding workflow/Skills/tidy/ref.md": "r1",
                        "Coding workflow/Skills/x/SKILL.md": "a\ntheirs\nc\n",
                        "Coding workflow/Skills/kb/SKILL.md": "---\nname: kb\n---\nk"}, release="vault-2026.02.01")
        self.assertEqual((r["removed"], r["added"], r["errors"]), ([], [], []), r)
        self.assertFalse(os.path.exists(self.local("Skills")))
        self.assertEqual(sorted(rbxvaultsync.read_base()["files"]),
                         ["Coding workflow/Skills/kb/SKILL.md", "Coding workflow/Skills/tidy/SKILL.md",
                          "Coding workflow/Skills/tidy/ref.md", "Coding workflow/Skills/x/SKILL.md"])
        self.assertEqual(sorted(d.replace(self.know + os.sep, "").replace(os.sep, "/") for d in rbxvaultsync.vault_skill_dirs()),
                         sorted(d.replace(self.know + os.sep, "").replace(os.sep, "/")
                                for d in rbxvaultsync.vault_skill_dirs(self.know)))

    def test_one_state_dir(self):
        self.assertEqual(rbxvaultsync.state_dir(), rbxskills.vault_state_dir())


class ClashTests(VaultSyncTests):
    """Listing and settling clashes: Keep the vault's / Keep mine."""
    X = "Coding workflow/Skills/x"  # the unit of P: a skill is decided whole
    R1 = "a\ntheirs\nc\nd\n"

    def clash(self):
        self.seed(self.P, "a\nb\nc\nd\n", "a\nmine\nc\nd\n")
        r = self.apply({self.P: self.R1})
        self.assertEqual(r["clashes"], [self.X])

    def replaced(self, rel):
        import glob
        return glob.glob(os.path.join(rbxvaultsync.replaced_dir(), "*", *rel.split("/")))

    def test_keep_the_vaults_sets_mine_aside_and_records_the_base(self):
        self.clash()
        out = rbxvaultsync.decide_clash(self.X, "vault")
        self.assertEqual((out["unit"], out["choice"]), (self.X, "vault"))
        self.assertTrue(out["replaced"])
        self.assertEqual(self.get(self.P), self.R1)
        (aside,) = self.replaced(self.P)
        with open(aside, encoding="utf-8", newline="") as f:
            self.assertEqual(f.read(), "a\nmine\nc\nd\n")
        base = rbxvaultsync.read_base()
        self.assertEqual(base["files"][self.P], sha(self.R1))
        self.assertEqual(base["clashes"], {})
        self.assertEqual(rbxvaultsync.clashes(), [])
        self.assertFalse(os.path.exists(os.path.join(rbxvaultsync.clash_dir(), "Coding workflow", "Skills", "x")))

    def test_keep_mine_makes_the_vaults_version_the_base_so_later_changes_combine(self):
        self.clash()
        out = rbxvaultsync.decide_clash(self.X, "mine")
        self.assertEqual(out["replaced"], None)
        self.assertEqual(self.get(self.P), "a\nmine\nc\nd\n")
        self.assertEqual(rbxvaultsync.read_base()["files"][self.P], sha(self.R1))
        r = self.apply({self.P: "a\ntheirs\nc\nD\n"}, release="vault-2026.02.01")
        self.assertEqual(r["merged"], [self.P])
        self.assertEqual(self.get(self.P), "a\nmine\nc\nD\n")
        self.assertEqual(r["clashes"], [])

    def test_keep_mine_is_not_asked_again_for_the_same_release(self):
        self.clash()
        rbxvaultsync.decide_clash(self.X, "mine")
        r = self.apply({self.P: self.R1})
        self.assertEqual(r["clashes"], [])
        self.assertEqual(self.get(self.P), "a\nmine\nc\nd\n")

    def cut_keep_the_vaults(self, unit):
        """Keep the vault's on unit, cut off (the app quits) after the user's files were moved aside, at the first
        write of the vault's file into Knowledge."""
        class Cut(BaseException):
            pass
        real, state = rbxvaultsync._write, os.path.realpath(rbxvaultsync.state_dir())

        def cut(path, data):
            if os.path.realpath(path).startswith(state + os.sep):
                return real(path, data)
            raise Cut()
        with mock.patch.object(rbxvaultsync, "_write", cut):
            with self.assertRaises(Cut):
                rbxvaultsync.decide_clash(unit, "vault")

    def test_a_cut_off_keep_the_vaults_is_finished_by_the_next_pull_never_read_as_a_deletion(self):
        """Final review #10: the next Pull newest saw no file and a known base, recorded "you deleted it" and closed
        the clash without asking. It finishes the Keep the vault's instead."""
        self.seed(self.G, "a\nb\nc\nd\n", "a\nmine\nc\nd\n")
        self.assertEqual(self.apply({self.G: self.R1})["clashes"], [self.G])
        self.cut_keep_the_vaults(self.G)
        self.assertFalse(os.path.exists(self.local(self.G)), "the cut came after the user's file was moved aside")
        (aside,) = self.replaced(self.G)
        r = self.apply({self.G: "a\ntheirs\nc\nD\n"}, release="vault-2026.02.01")
        base = rbxvaultsync.read_base()
        self.assertNotIn(self.G, base["deleted"])
        self.assertNotIn(self.G, r["skipped_deleted"])
        self.assertEqual(self.get(self.G), "a\ntheirs\nc\nD\n", "the vault's, then the newer release over it")
        self.assertEqual(r["updated"], [self.G])
        self.assertEqual((base["clashes"], r["clashes"]), ({}, []))
        self.assertEqual(self.replaced(self.G), [aside], "the user's copy is kept once, where it went")
        with open(aside, encoding="utf-8", newline="") as f:
            self.assertEqual(f.read(), "a\nmine\nc\nd\n")

    def test_keep_mine_after_a_cut_off_keep_the_vaults_puts_the_users_file_back(self):
        self.seed(self.G, "a\nb\nc\nd\n", "a\nmine\nc\nd\n")
        self.apply({self.G: self.R1})
        self.cut_keep_the_vaults(self.G)
        out = rbxvaultsync.decide_clash(self.G, "mine")
        self.assertEqual(out["replaced"], None)
        self.assertEqual(self.get(self.G), "a\nmine\nc\nd\n")
        self.assertEqual(self.replaced(self.G), [])
        r = self.apply({self.G: self.R1}, release="vault-2026.02.01")
        self.assertEqual((r["skipped_deleted"], r["clashes"]), ([], []))
        self.assertEqual(self.get(self.G), "a\nmine\nc\nd\n")

    def test_a_cut_off_keep_the_vaults_on_a_skill_is_finished_by_pressing_it_again(self):
        self.put("Coding workflow/Skills/x/notes.md", "my notes")
        self.clash()
        self.cut_keep_the_vaults(self.X)
        self.assertEqual([c["unit"] for c in rbxvaultsync.clashes()], [self.X], "still waiting")
        out = rbxvaultsync.decide_clash(self.X, "vault")
        self.assertEqual(self.get(self.P), self.R1)
        self.assertEqual(sorted(os.listdir(self.local("Coding workflow/Skills/x"))), ["SKILL.md"])
        self.assertEqual(len(self.replaced(self.P)), 1)
        self.assertEqual(len(self.replaced("Coding workflow/Skills/x/notes.md")), 1)
        self.assertEqual(out["replaced"], os.path.relpath(os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(
            self.replaced(self.P)[0])))), self.know).replace(os.sep, "/"), "the same replaced/ folder as the cut run")
        base = rbxvaultsync.read_base()
        self.assertEqual((base["clashes"], base["files"][self.P]), ({}, sha(self.R1)))

    def test_skill_decided_as_a_whole_folder(self):
        self.put("Coding workflow/Skills/x/notes.md", "my notes")
        self.clash()
        rbxvaultsync.decide_clash(self.X, "vault")
        self.assertEqual(sorted(os.listdir(self.local("Coding workflow/Skills/x"))), ["SKILL.md"])
        (aside,) = self.replaced("Coding workflow/Skills/x/notes.md")
        with open(aside, encoding="utf-8") as f:
            self.assertEqual(f.read(), "my notes")

    def test_binary_clash_lists_name_size_and_date(self):
        rig = "Roblox/18 Rigs/R.fbx"
        self.seed(rig, "a\nb\nc\n", "A\nb\nc\n")
        self.apply({rig: "a\nb\nC\nmore\n"})
        (c,) = rbxvaultsync.clashes()
        self.assertEqual((c["unit"], c["kind"], c["title"]), (rig, "binary", "R.fbx"))
        self.assertEqual((c["mine"]["size"], c["vault"]["size"]), (6, 11))
        self.assertEqual(c["mine"]["path"], rig)
        self.assertIsInstance(c["mine"]["modified"], float)
        self.assertEqual(c["show"], {"mine": "", "vault": ""})
        self.assertEqual((c["mine"]["changed"], c["vault"]["changed"]), (None, None))

    def test_clash_listing_summarises_both_sides(self):
        self.clash()
        (c,) = rbxvaultsync.clashes()
        self.assertEqual((c["unit"], c["kind"], c["title"], c["both_new"]), (self.X, "skill", "x", False))
        self.assertEqual(c["release"], "vault-2026.01.01")
        self.assertTrue(c["made"])
        self.assertEqual((c["mine"]["changed"], c["vault"]["changed"]), (2, 2))
        self.assertEqual(c["files"], ["SKILL.md"])
        self.assertIn("+theirs", c["show"]["vault"])
        self.assertIn("+mine", c["show"]["mine"])
        self.assertEqual(c["mine"]["path"], "Coding workflow/Skills/x")

    def test_long_sides_are_cut_to_300_lines(self):
        self.put(self.G, "".join("mine %d\n" % i for i in range(400)))
        self.apply({self.G: "theirs\n"})
        (c,) = rbxvaultsync.clashes()
        lines = c["show"]["mine"].split("\n")
        self.assertEqual(len(lines), 301)
        self.assertEqual(lines[-1], "\u2026 (100 more lines)")
        self.assertEqual(c["title"], "A")

    def test_same_name_clash_is_both_new(self):
        self.put(self.G, "mine\n")
        self.apply({self.G: "theirs\n"})
        (c,) = rbxvaultsync.clashes()
        self.assertTrue(c["both_new"])
        self.assertEqual((c["mine"]["changed"], c["vault"]["changed"]), (None, None))
        self.assertEqual((c["kind"], c["files"]), ("file", []))
        self.assertIn("mine", c["show"]["mine"])
        self.assertIn("theirs", c["show"]["vault"])

    def test_deciding_a_clash_that_is_not_waiting_says_so(self):
        with self.assertRaises(LookupError) as cm:
            rbxvaultsync.decide_clash("Roblox/none.md", "vault")
        self.assertEqual(str(cm.exception.args[0]), rbxvaultsync.NOT_WAITING)
        self.clash()
        with self.assertRaises(ValueError) as cm:
            rbxvaultsync.decide_clash(self.X, "merge")
        self.assertEqual(str(cm.exception), "Choose vault or mine.")
        shutil.rmtree(os.path.join(rbxvaultsync.clash_dir(), "Coding workflow", "Skills", "x"))  # its copy is gone
        with self.assertRaises(LookupError):
            rbxvaultsync.decide_clash(self.X, "vault")
        self.assertEqual(self.get(self.P), "a\nmine\nc\nd\n")

    def test_decide_clash_takes_the_vault_lock(self):
        import contextlib
        self.clash()
        roots, real = [], rbxskills._locked

        @contextlib.contextmanager
        def spy(root):
            roots.append(root)
            with real(root):
                yield
        with mock.patch.object(rbxskills, "_locked", spy):
            rbxvaultsync.decide_clash(self.X, "mine")
        self.assertIn(rbxvaultsync.state_dir(), roots)

    def run_cli(self, *args):
        import argparse
        import contextlib
        import io
        ap = argparse.ArgumentParser()
        rbxskills.register(ap.add_subparsers(dest="cmd", required=True))
        a = ap.parse_args(["skills"] + list(args))
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            a.fn(a)
        return json.loads(out.getvalue())

    def test_cli_vault_clashes_and_vault_clash_print_json(self):
        self.clash()
        listed = self.run_cli("vault-clashes", "--json")
        self.assertEqual([c["unit"] for c in listed], [self.X])
        out = self.run_cli("vault-clash", "--unit", self.X, "--choice", "mine", "--json")
        self.assertEqual((out["ok"], out["unit"], out["choice"]), (True, self.X, "mine"))
        self.assertEqual(self.run_cli("vault-clashes", "--json"), [])
        out = self.run_cli("vault-clash", "--unit", self.X, "--choice", "mine", "--json")
        self.assertEqual(out, {"ok": False, "error": rbxvaultsync.NOT_WAITING})


if __name__ == "__main__":
    unittest.main()

"""What the build bundles from vault/: every category's notes and skills, the Roblox guides whole (the one-time move
copies them into Knowledge), never vault/Roblox's _tools/ or dot-files."""
import os
import shutil
import tempfile
import unittest

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import build_datas


class BuildDatasTests(unittest.TestCase):
    def test_the_roblox_guides_ship_without_their_tools(self):
        here = tempfile.mkdtemp(prefix="build datas ")
        self.addCleanup(shutil.rmtree, here, True)
        made = {}
        for rel in ("vault/Roblox/a.md", "vault/Roblox/LICENSE.md", "vault/Roblox/02 Luau/b.md", "vault/Roblox/_tools/x.json",
                    "vault/Fridae/Data/roblox_api.json", "vault/Fridae/Skills/s/SKILL.md", "vault/Roblox/Skills/vfx/SKILL.md",
                    "vault/Roblox/Skills/LICENSE-roblox-skills.txt", "vault/UI and UX/Skills/unslop/SKILL.md",
                    "vault/.obsidian/y.json", "vault/Fridae/.DS_Store"):
            path = os.path.join(here, *rel.split("/"))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write("x")
            made[rel] = path
        got = sorted(build_datas.vault_datas(here))
        self.assertEqual(got, sorted([
            (made["vault/Roblox/a.md"], os.path.join("vault", "Roblox")),
            (made["vault/Roblox/LICENSE.md"], os.path.join("vault", "Roblox")),
            (made["vault/Roblox/02 Luau/b.md"], os.path.join("vault", "Roblox", "02 Luau")),
            (made["vault/Fridae/Data/roblox_api.json"], os.path.join("vault", "Fridae", "Data")),
            (made["vault/Fridae/Skills/s/SKILL.md"], os.path.join("vault", "Fridae", "Skills", "s")),
            (made["vault/Roblox/Skills/vfx/SKILL.md"], os.path.join("vault", "Roblox", "Skills", "vfx")),
            (made["vault/Roblox/Skills/LICENSE-roblox-skills.txt"], os.path.join("vault", "Roblox", "Skills")),
            (made["vault/UI and UX/Skills/unslop/SKILL.md"], os.path.join("vault", "UI and UX", "Skills", "unslop")),
        ]))


if __name__ == "__main__":
    unittest.main()

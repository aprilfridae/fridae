"""What the build bundles from vault/: only vault/Fridae (the app's own guides, team and data), never the knowledge
categories beside it (the maintainer's own vault) nor dot-files."""
import os
import shutil
import tempfile
import unittest

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import build_datas


class BuildDatasTests(unittest.TestCase):
    def test_only_fridaes_own_folder_ships(self):
        here = tempfile.mkdtemp(prefix="build datas ")
        self.addCleanup(shutil.rmtree, here, True)
        made = {}
        for rel in ("vault/Roblox/a.md", "vault/Roblox/LICENSE.md", "vault/Roblox/02 Luau/b.md", "vault/Roblox/_tools/x.json",
                    "vault/Fridae/Data/roblox_api.json", "vault/Fridae/Skills/s/SKILL.md", "vault/Fridae/Team/roster.json",
                    "vault/Roblox/Skills/vfx/SKILL.md", "vault/Roblox/Skills/LICENSE-roblox-skills.txt",
                    "vault/UI and UX/Skills/unslop/SKILL.md", "vault/Coding workflow/Skills/rea/SKILL.md",
                    "vault/Start Here.md", "vault/.obsidian/y.json", "vault/Fridae/.DS_Store", "vault/Fridae/.hidden/z.md"):
            path = os.path.join(here, *rel.split("/"))
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w", encoding="utf-8") as f:
                f.write("x")
            made[rel] = path
        got = sorted(build_datas.vault_datas(here))
        self.assertEqual(got, sorted([
            (made["vault/Fridae/Data/roblox_api.json"], os.path.join("vault", "Fridae", "Data")),
            (made["vault/Fridae/Skills/s/SKILL.md"], os.path.join("vault", "Fridae", "Skills", "s")),
            (made["vault/Fridae/Team/roster.json"], os.path.join("vault", "Fridae", "Team")),
        ]))

    def test_a_checkout_without_the_folder_bundles_nothing(self):
        here = tempfile.mkdtemp(prefix="build datas empty ")
        self.addCleanup(shutil.rmtree, here, True)
        self.assertEqual(build_datas.vault_datas(here), [])


if __name__ == "__main__":
    unittest.main()

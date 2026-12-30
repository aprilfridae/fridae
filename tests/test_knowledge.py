"""Named guide reads, section parsing, file limits and bundled API data."""
import os
import shutil
import tempfile
import unittest
from unittest import mock

import _paths  # noqa: F401  (python/ and packaging/ on the search path)
import rbxkit_mcp
import rbxpaths
import rbxvault
from tests import guides

_WORK = None


def setUpModule():
    """One temporary work folder and home for the whole module: guide reads never touch the user's real
    folders."""
    global _WORK, _PATCHES
    guides.use_guides()
    _WORK = tempfile.mkdtemp(prefix="knowledge work é ")
    _PATCHES = [mock.patch.object(rbxpaths, "WORK", _WORK),
                mock.patch.object(rbxpaths, "HOME_DIR", os.path.join(_WORK, "home é"))]
    for p in _PATCHES:
        p.start()


def tearDownModule():
    for p in _PATCHES:
        p.stop()
    shutil.rmtree(_WORK, True)


SAMPLE = """---
name: sample-guide
description: >
  A sample guide about saving coins
  and menus.
tags: [one, two]
---

# Sample Guide

Opening words for the guide.

## Saving coins

Use UpdateAsync for coins.

```lua
# not a heading inside a fence
## also not a heading
local x = 1
```

### Retries

Retry with backoff.

## Café menüs — ünïcode

Les menus du café.

~~~
## fenced with tildes
~~~

## Checklist

- one
"""


class GuidesHomeTests(unittest.TestCase):
    """Guide locations respect the installed kit; the API snapshot is the app's."""

    def test_vault_shelf_uses_bundled_kit_when_present_else_knowledge(self):
        import tempfile
        tmp = tempfile.mkdtemp(prefix="guides home ")
        self.addCleanup(shutil.rmtree, tmp, True)
        home, kit = os.path.join(tmp, "home"), os.path.join(tmp, "kit")
        know = os.path.join(home, "Knowledge")
        with mock.patch.object(rbxpaths, "HOME_DIR", home), mock.patch.object(rbxpaths, "KIT", kit), \
                mock.patch.object(rbxpaths, "CONFIG", os.path.join(home, "config.json")):
            self.assertEqual(rbxvault.guides_dir(), os.path.join(know, "Roblox"), "no bundled copy: Knowledge's")
            os.makedirs(os.path.join(kit, "vault", "Roblox"))
            self.assertEqual(rbxvault.guides_dir(), os.path.join(kit, "vault", "Roblox"), "bundled read-only guides always win")

    def test_api_reads_the_apps_own_data(self):
        empty = tempfile.mkdtemp(prefix="empty guides ", dir=_WORK)
        with mock.patch.object(rbxvault, "KB", empty), mock.patch.object(rbxvault, "_API", None):
            self.assertTrue(rbxvault.api_status("TeleportService", "ReserveServer"))
        self.assertEqual(rbxvault.API_DIR, os.path.join(rbxpaths.KIT, "vault", "Fridae", "Data"))
        for name in ("roblox_api.json", "api_overrides.json", "roblox_facts_2026.json"):
            self.assertTrue(os.path.isfile(os.path.join(rbxvault.API_DIR, name)), name)


class SectionParsingTests(unittest.TestCase):
    def test_front_matter_label_and_sections(self):
        p = rbxvault.parse_sections(SAMPLE)
        self.assertEqual(p["fm"]["name"], "sample-guide")
        self.assertEqual(p["description"], "A sample guide about saving coins and menus.")
        self.assertEqual(p["label"], "Sample Guide")
        heads = [s["heading"] for s in p["sections"]]
        self.assertEqual(heads, [rbxvault.OPENING, "Saving coins", "Retries", "Café menüs — ünïcode", "Checklist"])

    def test_code_fences_hide_hashes(self):
        p = rbxvault.parse_sections(SAMPLE)
        saving = p["sections"][1]
        text = p["body"][saving["start"]:saving["end"]]
        self.assertIn("# not a heading inside a fence", text)
        self.assertIn("### Retries", text, "a read of a ## section includes its ### parts")
        own = p["body"][saving["start"]:saving["own_end"]]
        self.assertNotIn("Retry with backoff", own)
        self.assertNotIn("fenced with tildes", [s["heading"] for s in p["sections"]])
        self.assertEqual(p["sections"][2]["parents"], ["Saving coins"])

    def test_no_front_matter_no_headings(self):
        p = rbxvault.parse_sections("Just a few lines\nof text.\n")
        self.assertEqual(p["fm"], {})
        self.assertEqual([s["heading"] for s in p["sections"]], [rbxvault.WHOLE])

    def test_read_cap_keeps_unicode_and_lists_subheadings(self):
        body = "é" * 10000
        out = rbxvault.cap_text(body, [(3, "Saving")], "guide", "guides", cap=1001)
        self.assertTrue(out.startswith("é" * 500 + "\n"))
        self.assertIn("Saving", out)
        self.assertNotIn("�", out)

    def test_find_section(self):
        p = rbxvault.parse_sections(SAMPLE)
        self.assertEqual(rbxvault.find_section(p, "saving coins")["heading"], "Saving coins")
        self.assertEqual(rbxvault.find_section(p, "retr")["heading"], "Retries")
        self.assertEqual(rbxvault.find_section(p, "café")["heading"], "Café menüs — ünïcode")
        self.assertEqual(rbxvault.find_section(p, "Saving coins > Retries")["heading"], "Retries")
        self.assertEqual(rbxvault.find_section(p, "opening")["heading"], rbxvault.OPENING)
        self.assertIsNone(rbxvault.find_section(p, "nothing like this"))

    def test_duplicate_headings_get_a_parent(self):
        text = "# T\n\n## A\n\n### Example\n\nfirst\n\n## B\n\n### Example\n\nsecond\n"
        p = rbxvault.parse_sections(text)
        second = p["sections"][-1]
        arg = rbxvault.heading_arg(p, second)
        self.assertEqual(arg, "B > Example")
        found = rbxvault.find_section(p, arg)
        self.assertIn("second", p["body"][found["start"]:found["end"]])


class GuideToolTests(unittest.TestCase):
    def guide(self, **a):
        with mock.patch.dict(os.environ, {"RBXKIT_AGENT_ROLE": ""}):
            res = rbxkit_mcp.t_guide(a)
        return res, res["content"][0]["text"]

    def test_large_guide_comes_as_outline(self):
        res, text = self.guide(topic="unslop")
        self.assertFalse(res["isError"])
        self.assertIn("## Sections of this guide", text)
        self.assertIn("## 2. Color", text)
        self.assertIn("unslop was created by Damir Sokolovsky", text, "the opening (with its credit) is kept")
        self.assertLess(len(text), 8000)
        self.assertIn("Reference files for this guide", text)

    def test_whole_forces_full_text(self):
        _, text = self.guide(topic="unslop", whole=True)
        self.assertIn("Build from one neutral ramp", text)
        self.assertNotIn("## Sections of this guide", text)

    def test_section(self):
        res, text = self.guide(topic="unslop", section="color")
        self.assertFalse(res["isError"])
        self.assertIn("## 2. Color", text)
        self.assertNotIn("## 3. Icons", text)
        res, text = self.guide(topic="unslop", section="no such heading here")
        self.assertTrue(res["isError"])
        self.assertIn("2. Color", text)
        res, text = self.guide(topics=["roblox-luau", "unslop"], section="types")
        self.assertIn("not loaded: unslop", text)
        res, text = self.guide(topic="roblox-trend-game/trend-games-research", section="sources")
        self.assertFalse(res["isError"], text)

    def test_always_whole_and_small_guides(self):
        self.assertEqual(rbxkit_mcp.ALWAYS_WHOLE, ("workflow", "studio", "critic", "producer", "game-bible"))
        for topic in rbxkit_mcp.ALWAYS_WHOLE + ("playtest", "sound-design"):
            _, text = self.guide(topic=topic)
            self.assertNotIn("## Sections of this guide", text, topic)
            self.assertIn(rbxkit_mcp._one_guide(topic)[:500], text, topic)
        self.assertGreater(len(rbxkit_mcp._one_guide("workflow").encode("utf-8")), rbxkit_mcp.OUTLINE_OVER)

    def test_every_guide_still_loads(self):
        for topic in rbxkit_mcp.KIT_GUIDES:
            text = rbxkit_mcp.guide_text(topic)
            self.assertTrue(text, topic)
            if topic not in rbxkit_mcp.ALWAYS_WHOLE:
                self.assertLess(len(text.encode("utf-8")), rbxkit_mcp.OUTLINE_OVER + 6000, topic)

    def test_outline_carries_every_rules_section(self):
        expected = {
            "lihfolk-systems": ["Hard rules"],
            "unslop": ["Do not"],
            "lihfolk-vfx": ["Rules", "General rules"],
            "lihfolk-sfx": ["Rules", "Roblox audio upload rules (2026)"],
            "redesign-skill": ["Rules"],
            "emil-design-eng": ["Never animate from scale(0)", "Buttons must feel responsive", "Performance Rules"],
            "roblox-blender-modeling": ["Pipeline (do every step)", "Known traps"],
            "motion-design": ["Quality while composing"],
            "promo": ["Checklist before you show the user"],
        }
        import rbxvault
        for topic, heads in expected.items():
            text = rbxkit_mcp.guide_text(topic, outline=True)
            self.assertIn("## Sections of this guide", text, topic)
            with open(rbxkit_mcp._guide_path(topic), encoding="utf-8") as f:
                raw = rbxkit_mcp.fill(f.read())
            p = rbxvault.parse_sections(raw)
            for h in heads:
                s = next((s for s in p["sections"] if s["heading"].startswith(h)), None)
                self.assertIsNotNone(s, (topic, h))
                body = p["body"][s["start"]:s["end"]].strip()
                listed = "Rules sections you must read" in text and s["heading"] in text.split("you must read")[1]
                self.assertTrue(body in text or listed, (topic, h))
            self.assertLess(len(text.encode("utf-8")), rbxkit_mcp.RULES_CAP + 6000, topic)

    def test_outline_on_request_for_any_guide(self):
        _, text = self.guide(topics=["roblox-luau", "economy-design"], outline=True)
        self.assertEqual(text.count("## Sections of this guide"), 2)
        self.assertLess(len(text), len(rbxkit_mcp._one_guide("roblox-luau")) + len(rbxkit_mcp._one_guide("economy-design")))
        _, text = self.guide(topic="roblox-luau", outline="true")
        self.assertIn("## Sections of this guide", text)

    def test_rules_guides_come_whole_when_bundled_with_outlines(self):
        _, text = self.guide(topics=["workflow", "roblox-luau"], outline=True)
        self.assertIn(rbxkit_mcp._one_guide("workflow")[:2000], text)
        self.assertEqual(text.count("## Sections of this guide"), 1)
        _, text = self.guide(topic="workflow", outline=True)
        self.assertIn("## Sections of this guide", text, "asked alone, its outline is given")

    def test_claude_code_skill_names_are_accepted(self):
        for alias, topic in rbxkit_mcp.GUIDE_ALIASES.items():
            self.assertIn(topic, rbxkit_mcp.KIT_GUIDES, alias)
            res, text = self.guide(topic=alias)
            self.assertFalse(res["isError"], alias)
            self.assertIn("GUIDE: " + topic + " ", text, alias)
        _, text = self.guide(topic="roblox-ui-design", section="opening")
        self.assertIn("GUIDE: ui-design", text)
        import install
        for topic, name in install.CLAUDE_SKILL_NAMES.items():
            self.assertEqual(rbxkit_mcp.GUIDE_ALIASES.get(name, name), topic, name)

    def test_tool_schema(self):
        tools = {t["name"]: t for t in rbxkit_mcp.handle({"method": "tools/list"})["tools"]}
        g = tools["rbx_guide"]["inputSchema"]["properties"]
        self.assertIn("section", g)
        self.assertIn("whole", g)
        self.assertIn("outline", g)
        self.assertNotIn("rbx_vault", tools)

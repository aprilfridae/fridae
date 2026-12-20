import copy
import unittest

import _paths  # noqa: F401
from rbxpromo import explainer as ex
from rbxpromo.recipe import validate, recipe_duration


def board():
    return dict(schema="explainer/1", title="Reverse", claims=[
        dict(id="c", support="360 / 8 = 45 degrees per spoke")],
        entities=[dict(id="wheel", type="dial", spokes=8, anchor="upper", marker=True),
                  dict(id="camera", type="sampledCopy", source="wheel", hz=5, anchor="lower", marker=False)],
        beats=[dict(id="slow", say="Watch the spokes turn.", claim="c",
                    events=[dict(target="wheel", at="start", speedDegPerSec=200)]),
               dict(id="stop", say="Now the spokes seem to freeze.", claim="c",
                    cue=dict(phrase="stop", word="freeze", occurrence=1),
                    events=[dict(target="wheel", at="cue", speedDegPerSec=225)])])


def readout_board():
    b = board()
    b["entities"] = [
        dict(id="sheet", type="fold", folds=3, anchor="center"),
        dict(id="route", type="flow", nodes=["A", "B"], unit="min", anchor="upper"),
        dict(id="chart", type="plot", values=[2, 4], axis="Fold", offset=10, anchor="lower"),
    ]
    b["beats"][0]["events"] = [
        dict(target="route", at="start", reading=0, note="Waiting"),
        dict(target="route", at="cue", reading=10.5, note="Moving"),
    ]
    b["beats"][1]["events"] = [dict(target="sheet", at="end", progress=1)]
    return b


class ContractTests(unittest.TestCase):
    def test_compile_fold_and_flow_readouts(self):
        b = readout_board()
        original = copy.deepcopy(b)
        timing = ex.animatic(b)
        recipe = ex.compile_recipe(b, timing)
        self.assertEqual(validate(recipe, "."), [])
        diagram = recipe["scenes"][0]["diagram"]
        self.assertEqual(diagram["entities"], original["entities"])
        self.assertEqual(diagram["beats"][0]["events"], [
            dict(target="route", frame=0, reading=0, note="Waiting"),
            dict(target="route", frame=timing["beats"][0]["cueFrame"], reading=10.5, note="Moving"),
        ])
        self.assertEqual(diagram["beats"][1]["events"], [
            dict(target="sheet", frame=timing["beats"][1]["endFrame"] - 1, progress=1)])
        self.assertEqual(b, original)

    def test_fold_and_readout_limits(self):
        b = readout_board()
        sheet, route, chart = b["entities"]
        sheet["folds"] = 1
        del route["unit"], chart["axis"], chart["offset"]
        b["beats"][0]["events"] = [dict(target="route", at="start", reading=1_000_000),
                                  dict(target="route", at="cue", note="x" * 18)]
        b["beats"][1]["events"][0]["progress"] = 0
        ex.validate_board(b)
        sheet["folds"] = 24
        route["unit"] = chart["axis"] = "x" * 18
        for offset in (0, 1_000_000):
            chart["offset"] = offset
            ex.validate_board(b)

    def test_reject_invalid_fold_and_readout_data(self):
        for index, field, values in [
            (0, "folds", (0, 25, 1.5, True, "3")),
            (1, "unit", ("", "x" * 19, "<svg>", 2)),
            (2, "axis", (" ", "x" * 19, "<svg>", False)),
            (2, "offset", (-1, 1_000_001, 2.5, True)),
            (0, "unit", ("min",)), (1, "offset", (0,)), (1, "axis", ("Fold",)),
        ]:
            for value in values:
                with self.subTest(index=index, field=field, value=value), self.assertRaises(ex.Invalid):
                    b = readout_board()
                    b["entities"][index][field] = value
                    ex.validate_board(b)
        for field in ("folds", "anchor"):
            b = readout_board()
            del b["entities"][0][field]
            with self.assertRaises(ex.Invalid):
                ex.validate_board(b)

    def test_reject_invalid_readouts_before_and_after_compilation(self):
        for target, field, values in [
            ("sheet", "progress", (-0.1, 1.1, True)),
            ("route", "reading", (-1, 1_000_001, True, "1")),
            ("route", "note", ("", "x" * 19, "<svg>", 3)),
            ("chart", "reading", (1,)), ("sheet", "note", ("Waiting",)),
        ]:
            for value in values:
                with self.subTest(target=target, field=field, value=value):
                    b = readout_board()
                    scene = ex.compile_recipe(b, ex.animatic(b))["scenes"][0]
                    change = {"target": target, field: value}
                    b["beats"][0]["events"][0] = dict(change, at="start")
                    scene["diagram"]["beats"][0]["events"][0] = dict(change, frame=0)
                    with self.assertRaises(ex.Invalid):
                        ex.validate_board(b)
                    with self.assertRaises(ex.Invalid):
                        ex.validate_scene(scene)

    def test_compile_continuous_stage(self):
        b = board()
        original = copy.deepcopy(b)
        t = ex.animatic(b)
        t["beats"][1]["cueFrame"] = 113
        r = ex.compile_recipe(b, t)
        self.assertEqual(b, original)
        self.assertEqual(validate(r, "."), [])
        self.assertEqual(len(r["scenes"]), 1)
        self.assertEqual(recipe_duration(r), t["beats"][-1]["endFrame"]/30)
        beat = r["scenes"][0]["diagram"]["beats"][1]
        self.assertEqual(beat["events"][0]["frame"], 114)
        self.assertEqual(beat["cueFrame"], 113)
        for k, v in [("version", 1), ("fps", 60), ("scenes", r["scenes"]*2)]:
            self.assertTrue(validate(dict(r, **{k: v}), "."))
        beat["events"][0]["frame"] = 9000
        self.assertTrue(validate(r, "."))

    def test_bad_input_before_synthesis(self):
        for path, value in [
            ("schema", "explainer/3"), ("entities.0.spokes", True),
            ("entities.0.id", "camera"), ("entities.0.label", "<svg/>"),
            ("entities.1.source", "camera"), ("entities.1.hz", 0),
            ("beats.1.id", "slow"), ("beats.1.cue.phrase", "slow"),
            ("beats.1.events.0.target", "missing"), ("beats.0.claim", "no"),
            ("beats.1.events.0.speedDegPerSec", float("inf")),
            ("beats.0.events.0.js", "code"), ("claims.0.support", ""),
            ("beats.1.events", []), ("beats", [None]*13), ("entities", [None]*65),
            ("title", "a"*1048577), ("accent", "url(http://bad)"),
        ]:
            with self.subTest(field=path), self.assertRaises(ex.Invalid) as err:
                b = board()
                target = b
                *keys, field = path.split(".")
                for key in keys:
                    target = target[int(key) if key.isdecimal() else key]
                target[field] = value
                ex.validate_board(b)
            self.assertTrue(err.exception.field)

    def test_missing_dependency_is_not_a_final(self):
        r = ex.compile_recipe(board(), ex.animatic(board()))
        self.assertEqual(r["captions"]["source"], "none")
        self.assertNotIn("voice", r["audio"])

    def test_unsafe_render_bypass(self):
        r = ex.compile_recipe(board(), ex.animatic(board()))
        for key, value in [("clip","somefile"), ("title","text"), ("duration",46)]:
            altered = copy.deepcopy(r)
            altered["scenes"][0][key] = value
            self.assertTrue(validate(altered, "."))
        r["scenes"][0]["diagram"]["entities"][0]["script"] = "hello"
        self.assertTrue(validate(r, "."))

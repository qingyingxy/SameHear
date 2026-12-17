"""Offline tests using invented inventory data. No Windows APIs."""
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import apo_baseline as baseline


def snapshot():
    data = {"version": 1, "capture": [], "config": []}
    for index, raw in enumerate([True, False]):
        for category in ["Communications", "Media"]:
            for mode in (["Default", "Raw"] if raw else ["Default"]):
                data["capture"].append({
                    "device": str(index) * 64,
                    "defaultInput": not index, "communicationsInput": not index,
                    "rawSupported": raw, "category": category, "processing": mode,
                    "reportedEffects": ["NoiseSuppression"] if mode == "Default" else [],
                    "errorCode": None,
                })
        config = {"interfaceName": str(index + 2) * 64, "readable": True}
        for layer in ["stream", "mode", "endpoint"]:
            config[layer] = {"fingerprint": "d" * 64, "listedModes": ["Default"],
                             "visibleClassCount": 2}
        data["config"].append(config)
    return data


class Baseline(unittest.TestCase):
    def test_endpoint_order_does_not_matter(self):
        data = snapshot()
        data["capture"].reverse()
        data["config"].reverse()
        self.assertEqual(baseline.changes(snapshot(), data), [])

    def test_default_changes_are_independent(self):
        data = snapshot()
        for row in data["capture"]:
            row["communicationsInput"] = not row["communicationsInput"]
        self.assertEqual(baseline.changes(snapshot(), data), ["默认通信输入 有变化"])

    def test_effect_removal_and_reordered_class_list_are_visible(self):
        data = snapshot()
        data["capture"][0]["reportedEffects"] = []
        data["config"][1]["mode"]["fingerprint"] = "e" * 64
        diff = baseline.changes(snapshot(), data)
        self.assertEqual(len(diff), 2)
        self.assertIn("Communications/Default", diff[0])
        self.assertIn("mode", diff[1])

    def test_two_broken_observations_never_pass_as_matching(self):
        for defect in [
            lambda d: d["capture"].pop(1),
            lambda d: d["capture"].append(d["capture"][0]),
            lambda d: d["config"].pop(),
            lambda d: d["config"][0].update(readable=False),
            lambda d: d["config"][0]["mode"].update(fingerprint=""),
            lambda d: d["capture"][0].update(device="microphone name"),
            lambda d: d["capture"][0].update(errorCode=-1),
            lambda d: d["capture"][1].update(rawSupported=None),
            lambda d: d["capture"][1].update(defaultInput=False),
            lambda d: d["capture"].clear(),
        ]:
            data = snapshot()
            defect(data)
            with self.assertRaises(ValueError):
                baseline.changes(data, data)

    def test_inconsistent_pair_is_rejected(self):
        changed = snapshot()
        changed["config"][1]["stream"]["fingerprint"] = "a" * 64
        with patch.object(baseline, "collect", side_effect=[snapshot(), changed]):
            with self.assertRaises(ValueError):
                baseline.stable_snapshot()

    def test_save_never_overwrites_the_original(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "baseline.json"
            baseline.save(path, snapshot())
            with self.assertRaises(FileExistsError):
                baseline.save(path, snapshot())
            saved = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(baseline.changes(snapshot(), saved), [])


if __name__ == "__main__":
    unittest.main()

"""Tests for tools/capture/jobs/make_detection_jobs.py and tools/capture/detection_fit.py
(#9907). No game or game data is used. The readings in `Observed` are the original's, from
the public log of issue #7031 and from docs/spec-notes/actor-behaviour.md section 2.1a."""
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
CAPTURE = os.path.dirname(HERE)
sys.path.insert(0, HERE)
sys.path.insert(0, CAPTURE)
sys.path.insert(0, os.path.join(CAPTURE, "jobs"))

import capture_steps as cs  # noqa: E402
import detection_fit as fit  # noqa: E402
import make_detection_jobs as mk  # noqa: E402
import test_owner_decision_jobs as od_tests  # noqa: E402


class Jobs(od_tests.Rules, unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.jobs = mk.all_jobs()

    def test_the_script_rules(self):
        for j in self.jobs:
            with self.subTest(j["name"]):
                self.check_job(j)

    def test_every_label_parses_and_every_job_samples_what_it_claims(self):
        for j in self.jobs:
            labels = [fit.parse_label(s["label"]) for s in j["steps"] if s.get("field") in ("s", "c", "w")]
            self.assertTrue(labels, j["name"])
            self.assertLessEqual({keys["target"] for _, keys, _ in labels}, {"player", "B"})
        with_npc = {j["name"] for j in self.jobs if any("target=B" in s.get("label", "") for s in j["steps"])}
        self.assertEqual(with_npc, {f"det_{n}" for n in ("01_distance", "04_sneak_levels", "05_light", "06_movement", "07_sounds",
                                                         "08_cloak", "09_states", "11_reaction", "12_cloak_in_a_fight")})

    def test_held_keys_toggles_and_settings_are_put_back(self):
        for j in self.jobs:
            text = [s.get("script", "") for s in j["steps"]]
            self.assertEqual(sum("HoldKey" in t for t in text), sum("ReleaseKey" in t for t in text), j["name"])
            for toggle in ("tgm", "tcl", "tdetect"):
                self.assertEqual(sum(s.get("console") == toggle for s in j["steps"]) % 2, 0, f"{j['name']} {toggle}")
            changed = [t for t in text if "SetNumericGameSetting" in t]
            self.assertEqual(sum("%{old}" in t for t in changed) * 2, len(changed), j["name"])

    def test_every_setting_that_is_changed_is_one_the_fit_knows(self):
        only_thresholds = {"fSneakNoticedMin", "fSneakSeenMin", "fDetectionViewCone"}
        self.assertEqual({s[0] for s in mk.SETTINGS} - set(fit.DEFAULTS), only_thresholds)


class Observed(unittest.TestCase):
    """The formula against readings of the original."""

    # The player of #7031: level 1 and 15 points of Sneak over what the probe set, with the
    # sum capped at 100. That one assumption fits all the sneaking readings.
    BONUS = 15

    def reading(self, **r):
        sneak = r.pop("sneak", None)
        if sneak is not None:
            r.update(sneaking=1, sneak=min(sneak + self.BONUS, 100))
        return dict({"perception": 5, "target_level": 1, "detector_level": 1}, **r)

    def shown(self, **r):
        return fit.as_shown(fit.predict(self.reading(**r)))

    def test_7031_in_view_out_of_view_and_out_of_reach(self):
        house = {"interior": True, "distance": 250}
        # The room's light was not in the log: 66 of 100 fits the standing reading, and the
        # sneaking one follows from it.
        self.assertEqual(self.shown(**house, los=1, light=66), 60)
        self.assertEqual(self.shown(**house, los=1, light=66, sneak=50), 7)
        self.assertEqual(self.shown(**house), -14)
        self.assertEqual(self.shown(**house, sneak=50), -67)
        self.assertEqual(self.shown(distance=5200), -35)
        self.assertEqual(self.shown(distance=5200, sneak=50), -87)

    def test_7031_behind_a_wall_by_sneak(self):
        # The distance was not in the log: 1,130 units fits the standing reading.
        wall = {"interior": True, "wall": True, "distance": 1130}
        self.assertEqual([self.shown(**wall), self.shown(**wall, sneak=15), self.shown(**wall, sneak=100)], [-27, -62, -97])

    def test_run15b_calm_fighting_the_target_and_fighting_another(self):
        # (distance, in combat, the player its target, the original's reading). The player
        # sneaked with an unknown Sneak, so all the readings are off by one same amount.
        rows = [(695, 0, 0, 79), (650, 0, 0, 82), (601, 0, 0, 85), (690, 1, 1, 83), (650, 1, 1, 85.5), (627, 1, 1, 87),
                (609, 1, 0, 81), (547, 1, 0, 84), (591, 1, 0, 83)]
        gaps = [fit.predict(self.reading(distance=d, los=1, light=100, in_combat=c, on_target=t)) - v for d, c, t, v in rows]
        self.assertLess(max(gaps) - min(gaps), 2.5, gaps)
        # The wiki formula's own reading of the combat term does not fit: 0.8 against its target.
        turned = [fit.predict(self.reading(distance=d, los=1, light=100, in_combat=c, on_target=c and not t)) - v for d, c, t, v in rows]
        self.assertGreater(max(turned) - min(turned), 8, turned)


class Report(unittest.TestCase):
    def output(self, value, error=None):
        name = mk.label("t", target="player", view="front") + "|0"
        c = [50, 1, 5, 1, 0, 0, 0, 12]
        s = [value, 1, 3, 1, 1000, 0, 100, 0, 0, 0, 0, 0, 0, 2, 0, 0]
        rec = [{"kind": "result", "label": cs.MODINDEX_LABEL, "field": "FalloutNV.esm", "value": 0},
               {"kind": "result", "label": name, "field": "c", "value": " ".join(map(str, c))},
               {"kind": "result", "label": name, "field": "w", "value": 0}]
        last = {"kind": "result", "label": name, "field": "s"}
        rec.append(dict(last, error=error) if error else dict(last, value=" ".join(map(str, s))))
        return [json.dumps(r) for r in rec + [{"kind": "end"}]]

    def test_agrees_differs_and_failed(self):
        # 0.64 of 140 and of half of 50, less 35: 70.6.
        rows, failed = fit.readings(self.output(70))
        self.assertEqual((fit.report(rows, 1, False), failed), (([], 0), []))
        lines, differ = fit.report(fit.readings(self.output(40))[0], 1, False)
        self.assertEqual(differ, 1)
        self.assertIn("off by -30", lines[0])
        rows, failed = fit.readings(self.output(0, error="did not compile"))
        self.assertEqual((rows, len(failed)), ([], 1))

    def test_not_measured_is_no_agreement(self):
        self.assertEqual(fit.report(fit.readings(self.output(-100))[0], 1, False)[1], 1)

    def test_a_changed_setting_moves_the_prediction(self):
        r = {"distance": 1000, "los": 1, "light": 100, "perception": 5}
        self.assertEqual(fit.predicted({"setting": "fSneakLightMult:0.7"}, r), int(-35 + 0.64 * 70 + 16))


if __name__ == "__main__":
    unittest.main()

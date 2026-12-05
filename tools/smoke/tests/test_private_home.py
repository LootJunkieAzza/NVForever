"""The home a game launch runs in (smoke/runner.py's notes): a launch whose scenario sets no
NVFOREVER_HOME gets a fresh one under the run's output folder, never the player's."""
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from smoke import runner
from smoke.plan import Launch
from smoke.scenarios import GAME, Scenario


def launch(name: str, env: dict[str, str]) -> Launch:
    return Launch(name, GAME, [Scenario(name)], ["--play"], env, 1.0)


class PrivateHomeTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "target" / "smoke"
        self.out.mkdir(parents=True)
        self.env = runner.Env(repo=self.root, out=self.out, exe=None, data=None, fnvtool=None)
        # The developer's own home, inherited from the runner's environment.
        self.player = self.root / "profile" / "Documents" / "My Games" / "NVForever"

    def built(self, x: Launch) -> tuple[Path | None, dict[str, str]]:
        aids = runner.game_env(x)
        home = runner.launch_home(x, self.env, aids)
        return home, runner.launch_environ(aids, home)

    def test_a_launch_without_a_home_gets_a_fresh_one_under_the_run_folder(self):
        stale = self.out / "home" / "no-home" / "saves" / "autosave.nvfsave"
        stale.parent.mkdir(parents=True)
        stale.write_text("an earlier run's autosave", encoding="utf-8")
        with mock.patch.dict(os.environ, {"NVFOREVER_HOME": str(self.player)}):
            home, child = self.built(launch("no-home", {"NVF_PLAY_TEST_GOD": "1"}))
        got = Path(child["NVFOREVER_HOME"])
        self.assertEqual(got, home)
        self.assertEqual(got, self.out.resolve() / "home" / "no-home")
        self.assertTrue(got.is_absolute(), "the game's working directory is the run folder: a relative path would nest")
        self.assertFalse(got.is_relative_to(self.player), "never the player's home")
        self.assertFalse(got.is_relative_to(Path.home() / "Documents" / "My Games"))
        self.assertEqual(list(got.iterdir()), [], "made empty: nothing of an earlier run is left")

    def test_two_launches_do_not_share_a_private_home(self):
        a, _ = self.built(launch("a", {}))
        b, _ = self.built(launch("b", {}))
        self.assertNotEqual(a, b)

    def test_a_scenario_home_is_kept_and_not_made(self):
        home, child = self.built(launch("own", {"NVFOREVER_HOME": "own-home"}))
        self.assertEqual(child["NVFOREVER_HOME"], "own-home", "relative, as the game resolves it from its working directory")
        self.assertEqual(home, self.out.resolve() / "own-home")
        self.assertFalse(home.exists())

    def test_an_empty_home_runs_with_none_even_when_one_is_inherited(self):
        with mock.patch.dict(os.environ, {"NVFOREVER_HOME": str(self.player)}):
            home, child = self.built(launch("opt-out", {"NVFOREVER_HOME": ""}))
        self.assertIsNone(home)
        self.assertNotIn("NVFOREVER_HOME", {k.upper() for k in child})
        self.assertFalse((self.out / "home" / "opt-out").exists())


if __name__ == "__main__":
    unittest.main()

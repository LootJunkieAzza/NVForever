"""Tests for the AppImage (tools/release/appimage.sh, tools/release/appimage/, #6630,
docs/design/linux-appimage.md).

- AppRun's choice of program, run in a fake tree with stub programs (Linux, no network);
- the desktop file and metainfo agree on the id;
- with NVF_APPIMAGE_BUILD=1 (ci.yml's appimage job): a whole AppImage built by appimage.sh
  from a stub tarball, started unpacked (no FUSE); with NVF_APPIMAGE_MOUNT=1 too, started
  mounted (needs FUSE and a setuid fusermount3).
"""

import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
HERE = ROOT / "tools" / "release" / "appimage"
ID = "io.github.lootjunkieazza.NVForever"
PROGRAMS = ["nvforever", "nvforever-launcher", "nvf-viewer", "fnvtool"]
LINUX = sys.platform.startswith("linux") and shutil.which("sh") is not None


def stub_programs(folder: Path) -> None:
    """Each program prints its name and arguments; the wrappers are the real ones."""
    folder.mkdir(parents=True, exist_ok=True)
    for p in PROGRAMS:
        f = folder / p
        f.write_text(f'#!/bin/sh\necho "{p} $*"\n')
        f.chmod(0o755)
    for w in ["nvforever.sh", "nvf-viewer.sh"]:
        shutil.copy(ROOT / "tools" / "release" / w, folder / w)
        (folder / w).chmod(0o755)


@unittest.skipUnless(LINUX, "AppRun is a Linux shell script")
class AppRunTest(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = Path(tempfile.mkdtemp())
        self.tree = self.tmp / "tree"
        stub_programs(self.tree / "usr" / "lib" / "nvforever")
        shutil.copy(HERE / "AppRun", self.tree / "AppRun")
        (self.tree / "AppRun").chmod(0o755)
        self.home = self.tmp / "home"
        # Only the tools AppRun uses: no notify-send, zenity or kdialog, so a test never pops
        # a notice on the desktop it runs on.
        self.bin = self.tmp / "bin"
        self.bin.mkdir()
        for tool in ["sh", "dirname", "basename", "sed", "sort", "head", "getconf", "ldd", "tr", "date", "mkdir", "cat"]:
            found = shutil.which(tool)
            if found:
                (self.bin / tool).symlink_to(found)

    def tearDown(self) -> None:
        shutil.rmtree(self.tmp, ignore_errors=True)

    def run_apprun(self, *args: str, argv0: str | None = None, appimage: str | None = None, appdir: bool = True):
        env = {k: v for k, v in os.environ.items() if k not in ("APPDIR", "APPIMAGE", "ARGV0")}
        env["NVFOREVER_HOME"] = str(self.home)
        env["PATH"] = str(self.bin)
        if appdir:
            env["APPDIR"] = str(self.tree)
        if appimage is not None:
            env["APPIMAGE"] = appimage
        if argv0 is not None:
            env["ARGV0"] = argv0
        return subprocess.run([str(self.tree / "AppRun"), *args], env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL)

    def first_word(self, r) -> str:
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout.split()[0]

    def test_the_file_itself_opens_the_launcher_whatever_its_name(self):
        for name in ["NVForever-x86_64.AppImage", "NVForever-x86_64(1).AppImage", "nvf.AppImage"]:
            r = self.run_apprun(argv0=f"/home/p/Apps/{name}", appimage=f"/home/p/Apps/{name}")
            self.assertEqual(self.first_word(r), "nvforever-launcher", name)

    def test_symlink_names_open_their_program(self):
        file = "/home/p/Apps/NVForever-x86_64.AppImage"
        for link, prog in [("nvforever-launcher", "nvforever-launcher"), ("nvforever-game", "nvforever"),
                           ("nvf-viewer", "nvf-viewer"), ("fnvtool", "fnvtool")]:
            r = self.run_apprun("x", argv0=f"/home/p/bin/{link}", appimage=file)
            self.assertEqual(self.first_word(r), prog, link)

    def test_the_game_and_viewer_get_the_shipped_schemas(self):
        r = self.run_apprun("--game", "--play", appimage="/a/NVForever-x86_64.AppImage", argv0="/a/NVForever-x86_64.AppImage")
        lib = self.tree / "usr" / "lib" / "nvforever"
        self.assertEqual(r.stdout.strip(), f"nvforever --esm-schema {lib}/schemas/fnv --nif-schema {lib}/schemas/nif --play")
        r = self.run_apprun("--viewer", "m.nif", appimage="/a/x.AppImage", argv0="/a/x.AppImage")
        self.assertEqual(r.stdout.strip(), f"nvf-viewer --schema {lib}/schemas/nif m.nif")

    def test_flags_choose_the_program_and_are_dropped(self):
        for flag, prog in [("--launcher", "nvforever-launcher"), ("--game", "nvforever"), ("--viewer", "nvf-viewer"), ("--fnvtool", "fnvtool")]:
            # Under AppImageLauncher ARGV0 is the file even through a symlink: the flag decides.
            r = self.run_apprun(flag, "--help", argv0="/a/NVForever-x86_64.AppImage", appimage="/a/NVForever-x86_64.AppImage")
            self.assertEqual(self.first_word(r), prog, flag)
            self.assertNotIn(flag, r.stdout.split()[1:])

    def test_an_unknown_link_name_says_so_and_starts_nothing(self):
        r = self.run_apprun(argv0="/home/p/bin/nvforever", appimage="/a/NVForever-x86_64.AppImage")
        self.assertEqual(r.returncode, 2)
        self.assertEqual(r.stdout, "")
        self.assertIn('Unknown name "nvforever"', r.stderr)
        self.assertIn('Unknown name "nvforever"', (self.home / "logs" / "apprun.log").read_text())

    def test_unpacked_tree_without_appdir_opens_the_launcher(self):
        # squashfs-root/AppRun after --appimage-extract: no APPDIR, APPIMAGE or ARGV0.
        r = self.run_apprun("a", appdir=False)
        self.assertEqual(r.stdout.strip(), "nvforever-launcher a")
        r = self.run_apprun("--fnvtool", "b", appdir=False)
        self.assertEqual(r.stdout.strip(), "fnvtool b")


class MetadataTest(unittest.TestCase):
    def test_desktop_file_and_metainfo_share_the_id(self):
        desktop = (HERE / f"{ID}.desktop").read_text()
        meta = (HERE / f"{ID}.appdata.xml").read_text()
        self.assertIn(f"<id>{ID}</id>", meta)
        self.assertIn(f'<launchable type="desktop-id">{ID}.desktop</launchable>', meta)
        self.assertIn(f"Icon={ID}\n", desktop)
        self.assertIn(f"StartupWMClass={ID}\n", desktop)
        # The launcher's window names the same id (crates/nvf-launcher/src/main.rs).
        self.assertIn(f'.with_app_id("{ID}")', (ROOT / "crates" / "nvf-launcher" / "src" / "main.rs").read_text())

    def test_the_pins_are_full_sha256(self):
        script = (ROOT / "tools" / "release" / "appimage.sh").read_text()
        pins = re.findall(r"^(APPIMAGETOOL|RUNTIME)_SHA256=([0-9a-f]+)$", script, re.M)
        self.assertEqual(len(pins), 2)
        for name, pin in pins:
            self.assertEqual(len(pin), 64, name)


@unittest.skipUnless(LINUX and os.environ.get("NVF_APPIMAGE_BUILD") == "1", "set NVF_APPIMAGE_BUILD=1 (downloads the pinned tools)")
class BuildTest(unittest.TestCase):
    """A whole AppImage from a stub tarball, as release.yml builds the real one."""

    @classmethod
    def setUpClass(cls) -> None:
        cls.tmp = Path(tempfile.mkdtemp())
        name = "NVForever-v0.0.1-x86_64-unknown-linux-gnu"
        stub_programs(cls.tmp / name)
        (cls.tmp / name / "THIRD-PARTY-LICENSES.txt").write_text("notices\n")
        tarball = cls.tmp / f"{name}.tar.gz"
        with tarfile.open(tarball, "w:gz") as t:
            t.add(cls.tmp / name, arcname=name)
        subprocess.run([str(ROOT / "tools" / "release" / "appimage.sh"), str(tarball), str(cls.tmp / "out")], check=True)
        cls.appimage = cls.tmp / "out" / "NVForever-x86_64.AppImage"

    @classmethod
    def tearDownClass(cls) -> None:
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def start(self, *args: str, mount: bool):
        env = dict(os.environ, NVFOREVER_HOME=str(self.tmp / "home"), NVF_REPORTS="0")
        if not mount:
            env["APPIMAGE_EXTRACT_AND_RUN"] = "1"
        return subprocess.run([str(self.appimage), *args], env=env, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120)

    def test_unpacked_run(self):
        r = self.start("--fnvtool", "x", mount=False)
        self.assertEqual(r.stdout.strip(), "fnvtool x", r.stderr)
        r = self.start(mount=False)
        self.assertEqual(r.stdout.strip(), "nvforever-launcher", r.stderr)

    def test_contents(self):
        r = subprocess.run([str(self.appimage), "--appimage-extract"], cwd=self.tmp, capture_output=True, text=True)
        self.assertEqual(r.returncode, 0, r.stderr)
        root = self.tmp / "squashfs-root"
        self.assertTrue((root / f"{ID}.desktop").is_file())
        self.assertTrue((root / "usr" / "share" / "applications" / f"{ID}.desktop").is_symlink())
        self.assertIn("X-AppImage-Version=0.0.1", (root / f"{ID}.desktop").read_text())
        meta = (root / "usr" / "share" / "metainfo" / f"{ID}.appdata.xml").read_text()
        self.assertIn('<release version="0.0.1"', meta)
        self.assertIn("libfuse3 (LGPL-2.1)", (root / "usr" / "lib" / "nvforever" / "THIRD-PARTY-LICENSES.txt").read_text())

    @unittest.skipUnless(os.environ.get("NVF_APPIMAGE_MOUNT") == "1", "set NVF_APPIMAGE_MOUNT=1 (needs FUSE)")
    def test_mounted_run(self):
        r = self.start("--fnvtool", "y", mount=True)
        self.assertEqual(r.stdout.strip(), "fnvtool y", r.stderr)


if __name__ == "__main__":
    unittest.main()

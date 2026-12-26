# SPDX-License-Identifier: GPL-3.0-or-later
import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "builder"))
import core

VERSION = "1.33.0"
COMMIT = "a" * 40
TAG = "v1.33.0-r123"


class Routing(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.base = Path(tmp.name)
        self.root = self.base / "checkout"
        for name in core.EDITOR_INPUTS + core.PACKAGE_INPUTS:
            src, dst = core.ROOT / name, self.root / name
            dst.parent.mkdir(parents=True, exist_ok=True)
            if src.is_dir():
                shutil.copytree(src, dst)
            else:
                shutil.copyfile(src, dst)
        self.stage = self.base / "stage"
        for name in core.CORE:
            path = self.stage / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(name)
        self.manifest = self.stage / "BUILD.json"
        self.manifest.write_text(json.dumps(dict(version=VERSION, commit=COMMIT, target=core.TARGET)))
        core.seal(self.stage, self.root)
        self.info = json.loads(self.manifest.read_text())
        self.info.update(tag=TAG, builderCommit="b" * 40,
                         packageKey=core.package_key(self.info["coreKey"], self.root))

    def route(self):
        return core.decide(VERSION, COMMIT, self.info, self.root)

    def test_skip(self):
        (self.root / "README.md").write_text("docs")
        self.assertEqual(self.route(), "skip")

    def test_changes(self):
        for mode, names in (
            ("reuse", ("manager/Manager.cs", "tools/Program.cs", "builder/Package.py",
                       "tools/NativePdf.cs", "manager/Manager.manifest", "manager/ManagerUi.cs")),
            ("build", ("src/typst_preview.rs", "src/markdown.patch", "src/new.inc",
                       "Apply.ps1", "builder/Build-Editor.ps1", ".github/workflows/build.yml")),
        ):
            for name in names:
                with self.subTest(name=name):
                    path = self.root / name
                    original = path.read_bytes() if path.exists() else None
                    path.write_bytes(b"changed")
                    self.assertEqual(self.route(), mode)
                    if original is None:
                        path.unlink()
                    else:
                        path.write_bytes(original)

    def test_new_or_unknown_editor(self):
        for changes in ({"version": "1.34.0"}, {"commit": "c"*40}, {"target": "other"},
                        {"coreKey": None}, {"coreFiles": {}}, {"coreFiles": {"../Zed.exe": "0"*64}}):
            with self.subTest(changes=changes):
                self.assertEqual(core.decide(VERSION, COMMIT, self.info | changes, self.root), "build")
        self.assertEqual(core.plan(VERSION, COMMIT, True), ("build", ""))
        with patch.object(core, "api", return_value=[dict(tag_name=TAG, draft=False,
                                                        prerelease=False, immutable=False)]):
            self.assertEqual(core.plan(VERSION, COMMIT, False), ("build", ""))

    def test_optional_loader(self):
        (self.stage / core.LOADER).write_bytes(b"loader")
        with self.assertRaisesRegex(ValueError, "Loader"):
            core.verify(self.stage, self.info, self.root)
        core.seal(self.stage, self.root)
        core.verify(self.stage, json.loads(self.manifest.read_text()), self.root)

    def test_release(self):
        # Use the real plan, download checks and restore with an offline gh substitute.
        self.manifest.write_text(json.dumps(self.info))
        index = {k: self.info[k] for k in ("version", "tag", "commit")}
        index.update(protocol=1, files=self.info["coreFiles"])
        with zipfile.ZipFile(self.stage / core.PACKAGE, "w") as z:
            z.writestr("package.json", json.dumps(index))
            for name in core.CORE:
                if name not in core.SOURCES:
                    z.write(self.stage / name, name)
            z.writestr("app/TypstTools.exe", b"old tools")
            z.writestr("../unexpected", b"ignored")
        assets = []
        for name in ("BUILD.json", core.PACKAGE, *core.SOURCES):
            path = self.stage / name
            assets.append(dict(name=name, size=path.stat().st_size, state="uploaded",
                               digest="sha256:" + core.sha(path)))
        release = dict(tag_name=TAG, draft=False, prerelease=False, immutable=True, assets=assets)

        def download(cmd, check):
            self.assertTrue(check)
            self.assertEqual(cmd[:4], ["gh", "release", "download", TAG])
            shutil.copyfile(self.stage / cmd[-1], Path(cmd[cmd.index("--dir")+1]) / cmd[-1])

        def api(path):
            return [release] if path.startswith("?") else release

        with patch.object(core, "api", api), patch.object(core.subprocess, "run", download):
            self.assertEqual(core.plan(VERSION, COMMIT, False), ("skip", ""))
            with patch.object(core, "package_key", return_value="c"*64):
                self.assertEqual(core.plan(VERSION, COMMIT, False), ("reuse", TAG))
            dest = self.base / "restored"
            core.restore(TAG, dest)
            self.assertEqual({p.relative_to(dest).as_posix() for p in dest.rglob("*") if p.is_file()},
                             set(core.CORE) | {"BUILD.json"})
            self.assertFalse((self.base / "unexpected").exists())
            for name in ("app/Zed.exe", *core.SOURCES):
                path = dest / name
                path.write_bytes(b"damaged")
                with self.assertRaisesRegex(ValueError, "checksum"):
                    core.verify(dest, self.info)
                shutil.copyfile(self.stage / name, path)
            assets[1]["digest"] = "sha256:" + "0"*64
            with self.assertRaisesRegex(ValueError, "digest"):
                core.restore(TAG, self.base / "bad")


if __name__ == "__main__":
    unittest.main()

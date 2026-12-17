"""Exercise the Git/release checks with isolated fixtures and no installations."""
from contextlib import redirect_stdout
from io import StringIO
import hashlib
import json
from pathlib import Path
import shutil
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import check


class WorkflowTests(unittest.TestCase):
    def setUp(self):
        tmp = TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.current = json.loads((check.ROOT / "package.json").read_bytes())["version"]

    def test_version_detects_drift_in_nested_lock_entry_and_guide(self):
        files = ["package.json", "package-lock.json", "Cargo.toml", "Cargo.lock", "src-tauri/Cargo.toml",
                 "src-tauri/tauri.conf.json", "docs/使用说明.txt", "docs/通话测试.txt"]
        files.extend(path.relative_to(check.ROOT) for path in check.ROOT.glob("crates/*/Cargo.toml"))
        for name in files:
            (self.root / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(check.ROOT / name, self.root / name)
        self.assertEqual(check.version(self.root), self.current)
        lock = self.root / "package-lock.json"
        data = json.loads(lock.read_bytes())
        data["packages"][""]["version"] = "0.0.0"
        lock.write_text(json.dumps(data), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "package-lock.json"):
            check.version(self.root)
        shutil.copyfile(check.ROOT / lock.name, lock)
        (self.root / "docs/通话测试.txt").write_bytes(b"")
        with self.assertRaisesRegex(ValueError, "通话测试.txt"):
            check.version(self.root)

    def test_modified_packages_fail_with_or_without_a_rewritten_sidecar(self):
        stem = f"SameHear-v{self.current}"
        app = self.root / "artifacts" / (stem + "-win-x64")
        app.mkdir(parents=True)
        for name in ("SameHear.exe", "使用说明.txt", "ThirdPartyNotices.txt"):
            (app / name).write_bytes(b"fixture")

        def write_checksum(path):
            digest = hashlib.sha256(path.read_bytes()).hexdigest()
            line = f"{digest}  {path.name}"
            path.with_name(path.name + ".sha256").write_text(line, encoding="ascii")
            return line

        notes = []
        for suffix in ("-win-x64.zip", "-CallCheck-win-x64.zip"):
            path = app.parent / (stem + suffix)
            with ZipFile(path, "w") as archive:
                for item in app.iterdir():
                    archive.write(item, path.stem + "/" + item.name)
            notes.append(write_checksum(path))
        installer = app.parent / (app.name + ".msi")
        installer.write_bytes(b"fixture")
        notes.append(write_checksum(installer))
        (self.root / ".git").mkdir()
        with patch("check.subprocess.check_output", return_value="\n".join(notes)), redirect_stdout(StringIO()):
            check.packages(self.root, self.current)
            installer.write_bytes(b"changed")
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                check.packages(self.root, self.current)
            write_checksum(installer)
            with self.assertRaisesRegex(ValueError, "tag"):
                check.packages(self.root, self.current)


if __name__ == "__main__":
    unittest.main()

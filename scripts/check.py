"""Local checks for SameHear. No installation, microphone or loopback tests."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
PY = (sys.executable, "-B", "-X", "utf8")
# These suites use fake Tauri IPC. Desktop, hardware and installer tests are opt-in.
UI = ("guard", "meter", "station", "duo", "cable_hint", "player", "audition",
      "sound", "beta", "route", "cable_setup")


def run(*command):
    print("\n>", *command, flush=True)
    subprocess.run(command, cwd=ROOT, check=True)


def version(root):
    package = json.loads((root / "package.json").read_bytes())
    current = package["version"]
    npm = json.loads((root / "package-lock.json").read_bytes())
    cargo = tomllib.loads((root / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]
    lock = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    versions = {
        "package-lock.json": npm["version"],
        "package-lock.json (root)": npm["packages"][""]["version"],
        "src-tauri/tauri.conf.json": json.loads((root / "src-tauri/tauri.conf.json").read_bytes())["version"],
        "Cargo.toml": cargo["package"]["version"],
    }
    for member in cargo["members"]:
        info = tomllib.loads((root / member / "Cargo.toml").read_text(encoding="utf-8"))["package"]
        entry = next((p for p in lock if p["name"] == info["name"] and "source" not in p), {})
        versions[f"Cargo.lock ({info['name']})"] = entry.get("version")
    for name in ("使用说明.txt", "通话测试.txt"):
        fields = (root / "docs" / name).read_text(encoding="utf-8-sig").split(maxsplit=2)
        versions[name] = fields[1] if len(fields) > 1 and fields[0] == "SameHear" else None
    bad = [f"{file} = {value}" for file, value in versions.items() if value != current]
    if bad:
        raise ValueError(f"Expected SameHear {current} in " + ", ".join(bad))
    return current


def packages(root, current):
    """Read the exact files for this version. Never install or rebuild them."""
    base = root / "artifacts"
    stem = f"SameHear-v{current}"
    folder = base / f"{stem}-win-x64"
    files = {"SameHear.exe", "使用说明.txt", "ThirdPartyNotices.txt"}
    if (folder / "WebView2Loader.dll").is_file():
        files.add("WebView2Loader.dll")
    if {item.name for item in folder.iterdir()} != files:
        raise ValueError(f"Missing or unexpected portable files in {folder}")
    paths = (base / f"{stem}-win-x64.zip", base / f"{stem}-CallCheck-win-x64.zip",
             base / f"{stem}-win-x64.msi")
    notes = subprocess.check_output(
        ["git", "tag", "--list", "--format=%(contents)", f"v{current}"],
        cwd=root, encoding="utf-8") if (root / ".git").exists() else ""
    for path in paths:
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        expected = f"{digest}  {path.name}"
        if path.with_name(path.name + ".sha256").read_text(encoding="ascii").strip() != expected:
            raise ValueError(f"SHA-256 mismatch for {path.name}")
        if notes and expected not in notes.splitlines():
            raise ValueError(f"Package does not match the v{current} tag: {path.name}")
        if path.suffix == ".zip":
            with zipfile.ZipFile(path) as archive:
                if archive.testzip() is not None:
                    raise ValueError(f"Damaged ZIP: {path.name}")
                for name in files:
                    if archive.read(f"{path.stem}/{name}") != (folder / name).read_bytes():
                        raise ValueError(f"Portable files differ: {path.name} / {name}")
        print(expected)
    if notes:
        print(f"Verified against local tag v{current}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", nargs="?", default="dev", choices=("dev", "ui", "all", "release"))
    mode = parser.parse_args().mode
    current = version(ROOT)
    print(f"SameHear {current} / {mode}", flush=True)
    if mode == "release":
        packages(ROOT, current)
        run(*PY, "tests/installer_check.py")
        return

    if mode in ("dev", "all"):
        if not shutil.which("cargo"):
            rust = Path(os.environ.get("CARGO_HOME", Path.home() / ".cargo")) / "bin"
            os.environ["PATH"] = str(rust) + os.pathsep + os.environ["PATH"]
        if (ROOT / ".git").exists():
            run("git", "diff", "--check")
            run("git", "diff", "--cached", "--check")
        run("npm.cmd", "test")
        run(*PY, "-m", "unittest", "discover", "-s", "tests", "-p", "test_*.py")
        run("cargo", "fmt", "--all", "--check")

    # Build first: a clean checkout has no dist/ for Tauri to embed.
    run("npm.cmd", "run", "build")
    if mode in ("dev", "all"):
        options = ("--locked", "--release", "--workspace", "--features", "custom-protocol")
        run("cargo", "test", *options)
        run("cargo", "test", "--locked", "--release", "-p", "samehear-audio",
            "--example", "ducking", "--example", "call_music", "--example", "music_modes")
        run("cargo", "clippy", *options, "--all-targets", "--", "-D", "warnings")
    if mode in ("ui", "all"):
        (ROOT / "target/screens").mkdir(exist_ok=True, parents=True)
        for suite in UI:
            run(*PY, f"tests/{suite}_ui.py")
    print(f"\nPASS SameHear {current} / {mode}")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(exc.returncode)
    except (OSError, ValueError, KeyError, zipfile.BadZipFile) as exc:
        sys.exit(f"Check failed: {exc}")

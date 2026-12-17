"""Build, validate and package the isolated Windows x64 APO experiment.

No system registration, driver setup, capture, playback or external downloads.
"""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TITLE = "SameHear-APO-Offline-win-x64"
HOST = "samehear-apo-check.exe"
SDK = "samehear-apo-sdk.exe"
DLL = "samehear_apo.dll"
LAB = "samehear_offline.dll"
RUN = "一键自检.cmd"
FLAGS = ["--locked", "--offline"]
FEATURES = ["-p", "samehear-apo", "--features", "offline-host"]
PREVIEWS = {"SameHear-apo-call.wav": "通话.wav", "SameHear-apo-recording.wav": "原声.wav"}


def run(args, **kwargs):
    subprocess.run(args, check=True, cwd=ROOT, timeout=600, **kwargs)


def output(args):
    return subprocess.check_output(args, cwd=ROOT, timeout=90).decode("utf-8").strip()


def compiler_environment():
    if os.environ.get("VSCMD_ARG_TGT_ARCH") == "x64" and shutil.which("cl"):
        return os.environ.copy()
    vswhere = Path(os.environ["ProgramFiles(x86)"]) / "Microsoft Visual Studio/Installer/vswhere.exe"
    vs = output([vswhere, "-latest", "-products", "*", "-utf8", "-requires",
                 "Microsoft.VisualStudio.Component.VC.Tools.x86.x64", "-property", "installationPath"])
    setup = Path(vs) / "VC/Auxiliary/Build/vcvars64.bat"
    if not vs or not setup.is_file():
        raise RuntimeError("Windows x64 MSVC build tools and Windows 11 SDK required")
    command = f'call "{setup}" >nul && set'
    data = subprocess.check_output(command, cwd=ROOT, shell=True, timeout=60)
    env = {}
    for line in data.decode("mbcs", errors="replace").splitlines():
        if line and not line.startswith("=") and "=" in line:
            key, value = line.split("=", 1)
            env[key] = value
    return env


def build_sdk(dest):
    env = compiler_environment()
    compiler = shutil.which("cl.exe", path=next(v for k, v in env.items() if k.lower() == "path"))
    if not compiler:
        raise RuntimeError("MSVC x64 cl.exe missing")
    run([compiler, "/nologo", "/std:c++17", "/utf-8", "/W4", "/WX", "/O2", "/MT", "/EHsc",
         f"/Fo{dest.parent / 'sdk.obj'}", f"/Fe{dest / SDK}", "tests/apo_sdk.cpp",
         "ole32.lib", "/link", "/MANIFEST:EMBED", "/MANIFESTINPUT:tests/apo_sdk.manifest"], env=env)


def pe_exports(path):
    """Read PE64 headers independently. No toolchain utilities needed."""
    data = path.read_bytes()
    pe = struct.unpack_from("<I", data, 60)[0]
    machine, count = struct.unpack_from("<HH", data, pe + 4)
    optional = pe + 24
    if (data[pe:pe + 4] != b"PE\0\0" or machine != 0x8664
            or struct.unpack_from("<H", data, optional)[0] != 0x20B):
        raise ValueError(f"{path.name} is not a Windows x64 PE")
    sections = optional + struct.unpack_from("<H", data, pe + 20)[0]

    def offset(rva):
        for i in range(count):
            _, start, length, raw = struct.unpack_from("<IIII", data, sections + i * 40 + 8)
            if start <= rva < start + length:
                return raw + rva - start
        raise ValueError("RVA outside mapped data")

    export = offset(struct.unpack_from("<I", data, optional + 112)[0])
    total, names, _, pointers = struct.unpack_from("<IIII", data, export + 20)
    if names != total or names != 2:
        raise ValueError(f"Unexpected number of exports in {path.name}")
    result = set()
    for i in range(names):
        address = struct.unpack_from("<I", data, offset(pointers) + 4 * i)[0]
        pos = offset(address)
        result.add(data[pos:data.index(b"\0", pos)].decode("ascii"))
    return result


def notices(metadata):
    tree = output(["cargo", "tree", *FLAGS, *FEATURES, "--prefix", "none",
                   "--format", "{p}", "--no-dedupe"])
    ids = {tuple(row.split()[:2]) for row in tree.splitlines()}
    parts = ["SameHear offline APO and validation host · third-party components"]
    for p in metadata["packages"]:
        if p["source"] and (p["name"], "v" + p["version"]) in ids:
            parts.append(f'\n{p["name"]} {p["version"]} | {p["license"]} | {p["repository"]}')
            folder = Path(p["manifest_path"]).parent
            for path in sorted(folder.iterdir()):
                if path.is_file() and path.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE")):
                    parts.append(path.read_text(encoding="utf-8-sig").strip())
    return "\n".join(parts) + "\n"


def check_and_render(stage):
    for name in (DLL, LAB):
        if pe_exports(stage / name) != {"DllCanUnloadNow", "DllGetClassObject"}:
            raise RuntimeError(f"Unexpected export list in {name}")
    run([stage / SDK])
    rendered = stage.parent / "rendered"
    run([stage / HOST, "--render", rendered])
    for name, local in PREVIEWS.items():
        if (rendered / name).read_bytes() != (ROOT / "docs" / name).read_bytes():
            raise RuntimeError(f"Offline DLL audio mismatch: {name}")
        shutil.copyfile(rendered / name, stage / local)


def package(stage):
    dest = ROOT / "artifacts" / TITLE
    dest.mkdir(exist_ok=True, parents=True)
    archive = dest.with_suffix(".zip")
    files = sorted(stage.iterdir())
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for path in files:
            z.write(path, f"{TITLE}/{path.name}")
    with zipfile.ZipFile(archive) as z:
        if len(z.namelist()) != len(files) or z.testzip() is not None:
            raise RuntimeError("Corrupt archive")
        for path in files:
            if z.read(f"{TITLE}/{path.name}") != path.read_bytes():
                raise RuntimeError(f"Archive mismatch for {path.name}")
            shutil.copyfile(path, dest / path.name)
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    archive.with_suffix(".zip.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
    print(f"PASS {archive.name} | SHA256 {digest}")


def main():
    host = next(s.split()[1] for s in output(["rustc", "-vV"]).splitlines() if s.startswith("host:"))
    if host not in {"x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"}:
        raise RuntimeError("Expected Windows x64 native Rust toolchain")
    metadata = json.loads(output(["cargo", "metadata", *FLAGS, "--filter-platform", host,
                                  "--features", "samehear-apo/offline-host", "--format-version", "1"]))
    target = Path(metadata["target_directory"])
    release = target / "release"
    target.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="apo-build-", dir=target) as tmp:
        stage = Path(tmp) / TITLE
        stage.mkdir()
        build = ["cargo", "build", *FLAGS, "--release"]
        run([*build, *FEATURES, "--lib", "--bin", "samehear-apo-check"])
        shutil.copyfile(release / DLL, stage / LAB)
        shutil.copyfile(release / HOST, stage / HOST)
        # Always leave the normal, no-transport build in target/release.
        run([*build, "-p", "samehear-apo", "--lib"])
        shutil.copyfile(release / DLL, stage / DLL)
        build_sdk(stage)
        check_and_render(stage)
        script = """@echo off
setlocal
"%~dp0samehear-apo-sdk.exe"
if errorlevel 1 goto failed
"%~dp0samehear-apo-check.exe"
if errorlevel 1 goto failed
echo PASS
if not "%1"=="--batch" pause
exit /b 0
:failed
echo FAILED
if not "%1"=="--batch" pause
exit /b 1
"""
        (stage / RUN).write_text(script, encoding="ascii")
        (stage / "使用说明.txt").write_text((ROOT / "docs/apo-使用说明.txt").read_text(encoding="utf-8"),
                                        encoding="utf-8-sig")
        (stage / "ThirdPartyNotices.txt").write_text(notices(metadata), encoding="utf-8-sig")
        run([stage / RUN, "--batch"])
        package(stage)


if __name__ == "__main__":
    main()

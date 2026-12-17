"""Build a Windows x64 portable folder, then verify the zip byte for byte."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def cargo_info():
    host = next(line.split()[1] for line in subprocess.check_output(
        ["rustc", "-vV"], text=True).splitlines() if line.startswith("host: "))
    if host not in {"x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"}:
        raise RuntimeError(f"Expected a native Windows x64 Rust toolchain, got {host}")
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", host, "--features", "custom-protocol",
    ], cwd=ROOT))
    return host, metadata


def notices(metadata):
    # Include build dependencies too. Repeated license bodies are stored only once.
    parts = ["SameHear • Third-party components and build dependencies",
             "Optional, separately downloaded driver • VB-CABLE by VB-Audio / Vincent Burel",
             "VB-CABLE is donationware. Contributions are welcome.",
             "https://www.vb-cable.com/  |  https://vb-audio.com/Cable/",
             "Licensing: https://vb-audio.com/Services/licensing.htm",
             "This package contains no VB-CABLE installer or driver files.",
             "Microsoft Edge WebView2 Loader • Microsoft Corporation",
             "https://developer.microsoft.com/microsoft-edge/webview2/"]
    texts = {}

    def component(name, version, license_id, source, folder):
        title = f"{name} {version}"
        parts.append(f"{title}  |  {license_id}  |  {source or ''}")
        for path in sorted(folder.iterdir()):
            if path.is_file() and path.name.lower().startswith(("license", "licence", "copying", "notice")):
                body = path.read_text(encoding="utf-8-sig").strip()
                if body:
                    texts.setdefault(body, []).append(title)

    for package in metadata["packages"]:
        if package["source"]:
            component(package["name"], package["version"], package["license"],
                      package["repository"] or f'https://crates.io/crates/{package["name"]}',
                      Path(package["manifest_path"]).parent)
    for name in ["@tauri-apps/api", "lucide-vue-next", "vue", "@vue/runtime-dom",
                 "@vue/runtime-core", "@vue/shared", "@vue/reactivity"]:
        folder = ROOT / "node_modules" / name
        pkg = json.loads((folder / "package.json").read_bytes())
        component(name, pkg["version"], pkg["license"], f"https://www.npmjs.com/package/{name}", folder)
    for text, names in texts.items():
        parts.extend(["", "-" * 72, ", ".join(names), "", text])
    return "\n".join(parts) + "\n"


def write_bundle(folder, contents):
    archive = folder.parent / f"{folder.name}.zip"
    with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in contents.items():
            z.writestr(f"{folder.name}/{name}", data)
    with zipfile.ZipFile(archive) as z:
        if len(z.namelist()) != len(contents) or z.testzip() is not None:
            raise RuntimeError("Invalid ZIP contents")
        for name, data in contents.items():
            if z.read(f"{folder.name}/{name}") != data:
                raise RuntimeError(f"Archive mismatch: {name}")
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (archive.parent / f"{archive.name}.sha256").write_text(f"{digest}  {archive.name}\n", encoding="ascii")
    print(archive, f"SHA-256 {digest}", sep="\n")


def ducking_comparison(docs):
    """Identical unprocessed takes prove both versions used the same input."""
    previous = (docs / "SameHear-ducking-20s.wav").read_bytes()
    current = (docs / "SameHear-Beta5-ducking-20s.wav").read_bytes()
    mid = 44 + 48000 * 2 * 10
    if (len(current) != 44 + 48000 * 2 * 20 or len(current) != len(previous)
            or previous[:mid] != current[:mid] or previous[mid:] == current[mid:]):
        raise RuntimeError("Mismatched listening comparison")
    return current[:44] + previous[mid:] + current[mid:]


def main():
    subprocess.run(["npm.cmd", "run", "build"], check=True, cwd=ROOT)
    host, info = cargo_info()
    subprocess.run(["cargo", "build", "--release", "--workspace", "--locked",
                    "--features", "custom-protocol", "-j", "6"], check=True, cwd=ROOT)
    release = Path(info["target_directory"]) / "release"
    version = next(p["version"] for p in info["packages"] if p["name"] == "samehear")
    for manifest in ["package.json", "src-tauri/tauri.conf.json"]:
        if json.loads((ROOT / manifest).read_bytes())["version"] != version:
            raise RuntimeError(f"Version mismatch in {manifest}")
    folder = ROOT / "artifacts" / f"SameHear-v{version}-win-x64"
    folder.mkdir(parents=True, exist_ok=True)
    app = folder / "SameHear.exe"
    guide = folder / "使用说明.txt"
    attribution = folder / "ThirdPartyNotices.txt"
    shutil.copyfile(release / "samehear.exe", app)
    guide.write_text((ROOT / "docs" / guide.name).read_text(encoding="utf-8"), encoding="utf-8-sig")
    attribution.write_text(notices(info), encoding="utf-8-sig")
    files = [app, guide, attribution]
    if host.endswith("-gnu"):
        loader = folder / "WebView2Loader.dll"
        shutil.copyfile(release / loader.name, loader)
        files.append(loader)
    print(app)
    standard = {path.name: path.read_bytes() for path in files}
    write_bundle(folder, standard)
    docs = ROOT / "docs"
    duet = ducking_comparison(docs)
    (folder.parent / "SameHear-Beta4-Beta5-20s.wav").write_bytes(duet)
    write_bundle(folder.parent / f"SameHear-v{version}-CallCheck-win-x64", {
        "00-通话测试.txt": (docs / "通话测试.txt").read_text(encoding="utf-8-sig").encode("utf-8-sig"),
        **standard,
        "SameHear-call-60s.wav": (docs / "SameHear-call-60s.wav").read_bytes(),
        "SameHear-voice-30s.wav": (docs / "SameHear-voice-30s.wav").read_bytes(),
        "SameHear-balance-24s.wav": (docs / "SameHear-balance-24s.wav").read_bytes(),
        "SameHear-call-music-16s.wav": (docs / "SameHear-Beta5-call-music-16s.wav").read_bytes(),
        "SameHear-ducking-20s.wav": (docs / "SameHear-Beta5-ducking-20s.wav").read_bytes(),
        "SameHear-Beta4-Beta5-20s.wav": duet,
        "SameHear-modes-24s.wav": (docs / "SameHear-Beta5-modes-24s.wav").read_bytes(),
    })


if __name__ == "__main__":
    main()

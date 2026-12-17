"""Check the actual release payload and optionally a disposable per-user upgrade."""
from pathlib import Path
import ctypes as ct
import sys
import time
import os
import subprocess
import uuid
import winreg
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import installer as package  # noqa: E402


def payload(version):
    return ROOT / "artifacts" / f"SameHear-v{version}-win-x64"


def inspect(path):
    m = package.m
    db = m.OpenDatabase(str(path), m.MSIDBOPEN_READONLY)
    def rows(query, n=1):
        v = db.OpenView(query)
        v.Execute(None)
        result = []
        while r := v.Fetch():
            result.append(tuple(r.GetString(i + 1) for i in range(n)))
        v.Close()
        return result

    assert db.GetSummaryInformation(0).GetProperty(m.PID_TEMPLATE) == b"x64;2052"
    assert not rows("SELECT * FROM CustomAction")
    properties = dict(rows("SELECT Property, Value FROM Property", 2))
    assert properties["ProductCode"] == package.product_code(package.FAMILY, package.VERSION)
    assert properties["ProductLanguage"] == "2052" and "ALLUSERS" not in properties
    assert properties["REBOOT"] == "ReallySuppress"
    assert properties["ProductVersion"] == package.numeric_version(package.VERSION)
    assert len(rows("SELECT * FROM Upgrade")) == 2
    assert any("按需获取官方 VB-CABLE" in name for (name,) in rows("SELECT Text FROM Control"))
    assert {name.split("|")[-1] for (name,) in rows("SELECT FileName FROM File")} == {
        name for name in package.FILES if (payload(package.VERSION) / name).is_file()
    }
    assert not rows("SELECT * FROM ServiceInstall")
    assert not rows("SELECT * FROM ServiceControl")
    db.Close()
    print("PASS x64, localized UI, per-user scope, upgrade, no custom actions")


def run_msi(tmp, task, switch, path, *extra, expected=0):
    log = tmp / f"{task}.log"
    result = subprocess.run(["msiexec.exe", switch, str(path), "/qn", "/norestart",
                             "/L*v", str(log), *extra], timeout=150, creationflags=subprocess.CREATE_NO_WINDOW)
    if result.returncode != expected:
        lines = log.read_text(encoding="utf-16", errors="replace").splitlines() if log.exists() else []
        for i, text in enumerate(lines):
            if "Return value 3" in text:
                print("\n".join(lines[max(0, i - 6):i + 1]))
                break
        raise RuntimeError(f"{task}: msiexec {result.returncode} (expected {expected})")


def match(folder, version):
    source = payload(version)
    for filename in package.FILES:
        if (source / filename).exists():
            assert (folder / filename).read_bytes() == (source / filename).read_bytes(), filename


def interactive(tmp, path, name, action):
    # Only automate windows of this test's randomized package, created by
    # the exact installer process below. Never touch other installers.
    import win32con
    import win32gui
    import win32process
    log = tmp / ("ui-" + action + ".log")
    title = name + " " + package.VERSION
    proc = subprocess.Popen(["msiexec.exe", "/i", str(path), "/norestart", "/L*v", str(log)],
                            creationflags=subprocess.CREATE_NO_WINDOW)
    todo = [action, "完成"]
    until = time.monotonic() + 35
    try:
        while proc.poll() is None and time.monotonic() < until:
            hwnd = win32gui.FindWindow(None, title)
            if hwnd and win32process.GetWindowThreadProcessId(hwnd)[1] == proc.pid and todo:
                buttons = []
                win32gui.EnumChildWindows(hwnd, lambda h, _: buttons.append(h) or True, None)
                for b in buttons:
                    if not win32gui.IsWindow(b) or win32gui.GetClassName(b).lower() != 'button':
                        continue
                    label = ct.create_unicode_buffer(128)
                    ct.windll.user32.SendMessageW(ct.c_void_p(b), win32con.WM_GETTEXT, 128, label)
                    if label.value == todo[0] and win32gui.IsWindowEnabled(b):
                        win32gui.PostMessage(b, win32con.BM_CLICK, 0, 0)
                        todo.pop(0)
                        break
            time.sleep(0.12)
        if todo or proc.poll() != 0:
            lines = log.read_text(encoding="utf-16", errors="replace").splitlines()
            print([s for s in lines if "Dialog" in s or "Error " in s][-6:])
            raise RuntimeError(f"Unexpected UI state: remaining buttons {todo}, exit {proc.poll()}")
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(10)


def upgrade(tmp):
    fam = uuid.uuid4()
    name = "SameHearTest" + fam.hex[:12]
    versions = ["0.6.0", *[f"1.0.0-beta.{n}" for n in range(1, 11)], package.VERSION]
    codes = [package.product_code(fam, v) for v in versions]
    paths = [tmp / (v + ".msi") for v in versions]
    new = paths[-1]
    app_dir = Path(os.environ["LOCALAPPDATA"]) / "Programs" / name
    menu = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs" / (name + ".lnk")
    key = "Software\\" + name + "\\Installer"
    state = ct.windll.msi.MsiQueryProductStateW
    state.argtypes = [ct.c_wchar_p]
    assert all(state(code) == -1 for code in codes) and not app_dir.exists() and not menu.exists()
    for v, path in zip(versions, paths):
        package.build(payload(v), path, v, fam, name)
    try:
        for i, (version, path) in enumerate(zip(versions, paths)):
            run_msi(tmp, f"upgrade-{i}" if i else "install", "/i", path)
            assert state(codes[i]) == 5 and menu.is_file()
            assert all(state(previous) == -1 for previous in codes[:i])
            match(app_dir, version)
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as handle:
                assert winreg.QueryValueEx(handle, "Version")[0] == version
        for i, old in enumerate(paths[:-1]):
            run_msi(tmp, f"downgrade-{i}", "/i", old, expected=1603)
        match(app_dir, package.VERSION)
        if "--ui" in sys.argv:
            interactive(tmp, new, name, "卸载")
            assert state(codes[-1]) == -1 and not app_dir.exists()
            interactive(tmp, new, name, "安装")
            match(app_dir, package.VERSION)
            assert state(codes[-1]) == 5 and menu.is_file()
            print("PASS interactive install and removal with Chinese dialog buttons")
    finally:
        for i in reversed(range(len(codes))):
            if state(codes[i]) == 5:
                run_msi(tmp, f"uninstall-{i}", "/x", codes[i])
    assert all(state(code) == -1 for code in codes)
    assert not app_dir.exists() and not menu.exists()
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key):
            raise AssertionError("Registration left behind")
    except FileNotFoundError:
        pass
    print("PASS isolated current-user upgrade", " -> ".join(versions), "downgrades blocked, shortcut and app removed")


def main():
    filename = payload(package.VERSION).name + ".msi"
    release = ROOT / "artifacts" / filename
    inspect(release)
    if "--local-install" not in sys.argv:
        return
    with TemporaryDirectory(prefix="msi-check-", dir=ROOT / "target") as path:
        temp = Path(path)
        extract = temp / "image"
        run_msi(temp, "extract", "/a", release, f"TARGETDIR={extract}")
        app, = extract.rglob("SameHear.exe")
        match(app.parent, package.VERSION)
        print("PASS exact release MSI administrative extraction and byte comparison")
        upgrade(temp)


if __name__ == "__main__":
    main()

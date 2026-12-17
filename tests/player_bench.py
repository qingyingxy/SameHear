"""Local Windows performance test. Native UI Automation, synthetic audio, no debug port."""
import argparse
import json
import os
import statistics
import subprocess
import tempfile
from pathlib import Path
from time import monotonic, sleep
from types import SimpleNamespace

import psutil
from desktop_smoke import ROOT, app_window, tray_restore, window_close

VERSION = json.loads((ROOT / "package.json").read_bytes())["version"]
CORES = psutil.cpu_count(logical=True)


def sample(proc):
    parent = psutil.Process(proc.pid)
    readings = {}
    for p in [parent, *parent.children(recursive=True)]:
        try:
            with p.oneshot():
                cpu = p.cpu_times()
                readings[(p.pid, p.create_time())] = (cpu.user + cpu.system, p.memory_full_info().uss, p.num_handles())
        except psutil.NoSuchProcess:
            pass
    return monotonic(), readings


def measure(proc, mode, seconds):
    sleep(2)
    samples = [sample(proc)]
    for _ in range(seconds):
        sleep(1)
        samples.append(sample(proc))
    duration = samples[-1][0] - samples[0][0]
    cpu = sum(b[k][0] - a[k][0] for (_, a), (_, b) in zip(samples, samples[1:]) for k in a.keys() & b.keys())
    mem = [sum(v[1] for v in s.values()) / 1048576 for _, s in samples]
    handles = [sum(v[2] for v in s.values()) for _, s in samples]
    result = dict(mode=mode, seconds=round(duration, 2), cpu_pct=round(100 * cpu / duration / CORES, 3),
                  uss_mib=round(statistics.median(mem), 1), handles_range=[min(handles), max(handles)])
    print(result, flush=True)
    return result


def run(version, exe, seconds, idle_only):
    assert not any((p.info["name"] or "").lower() == "samehear.exe" for p in psutil.process_iter(["name"]))
    with tempfile.TemporaryDirectory(prefix="samehear-native-check-", ignore_cleanup_errors=True) as tmp:
        env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=tmp)
        env.pop("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", None)
        proc = subprocess.Popen([str(exe)], cwd=tmp, env=env)
        def drive(action):
            assert proc.poll() is None
            hwnd = app_window(proc)
            assert hwnd, "Test window is not visible"
            cmd = [os.path.join(os.environ["SystemRoot"], "System32", "WindowsPowerShell", "v1.0", "powershell.exe"),
                   "-NoProfile", "-NonInteractive", "-File", str(Path(__file__).with_suffix(".ps1").resolve()),
                   "-Instance", str(proc.pid), "-WindowId", str(hwnd.value), "-Step", action]
            if version in ("1.0.0-beta.3", "1.0.0-beta.4", "1.0.0-beta.5", "1.0.0-beta.6", "1.0.0-beta.7", "1.0.0-beta.8", "1.0.0-beta.9", "1.0.0-beta.10", VERSION):
                cmd.append("-Tabs")
            result = subprocess.run(cmd, creationflags=subprocess.CREATE_NO_WINDOW, timeout=30, capture_output=True)
            if result.returncode:
                raise RuntimeError((result.stdout + result.stderr).decode("utf8", "replace")[-1400:])
        try:
            start = monotonic()
            while not app_window(proc):
                assert proc.poll() is None and monotonic() - start < 15
                sleep(.1)
            if idle_only:
                sleep(10)  # Keep first-run WebView setup out of the steady idle sample.
            rows = [measure(proc, "idle", seconds)]
            if idle_only:
                drive("HideIdle")
            else:
                drive("Simulate")
                rows.append(measure(proc, "mix", seconds))
                drive("Hide")
            sleep(.6)
            assert not app_window(proc)
            rows.append(measure(proc, "tray_idle" if idle_only else "tray", seconds))
            tray_restore(proc, SimpleNamespace(exe=exe))
            if not idle_only:
                drive("Stop")
            window_close(proc)
            assert proc.wait(timeout=10) == 0
            sleep(.6)
            return rows
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(5)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--compare", action="store_true", help="Also run the previous release")
    parser.add_argument("--seconds", type=int, default=12)
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--local", action="store_true", help="Test the local release binary before packaging")
    parser.add_argument("--idle-only", action="store_true", help="Measure warmed-up idle view and tray, no mix")
    args = parser.parse_args()
    assert 5 <= args.seconds <= 300 and 1 <= args.rounds <= 5
    versions = ["1.0.0-beta.10", VERSION] if args.compare else [VERSION]
    results = {"logical_cpu": CORES, "samples": []}
    name = "player-bench" + ("-local" if args.local else "") + ("-idle" if args.idle_only else "")
    output = ROOT / "target" / (name + ".json")
    for repeat in range(args.rounds):
        for v in versions if repeat % 2 == 0 else reversed(versions):
            exe = ROOT / "artifacts" / f"SameHear-v{v}-win-x64" / "SameHear.exe"
            if args.local and v == VERSION:
                exe = ROOT / "target/release/samehear.exe"
            print("Measuring", v, flush=True)
            results["samples"].append({"version": v, "stages": run(v, exe, args.seconds, args.idle_only)})
            output.write_text(json.dumps(results, indent=2), encoding="utf-8")
    print("PASS isolated no-debug measurement, tray resume and exit", flush=True)


if __name__ == "__main__":
    main()

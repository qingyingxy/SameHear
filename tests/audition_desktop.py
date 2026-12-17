"""Windows-only smoke check. Use an isolated child writing ONLY zeroes to
a validated physical speaker. Never open a microphone or virtual output."""
import os
import argparse
import json
import ctypes as ct
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
from time import monotonic, sleep

import psutil
from playwright.sync_api import sync_playwright, expect
from desktop_smoke import app_window, ROOT
from upgrade_profile import desktop, VERSION


def exercise(page, child, exe, expiry=False, profile=False):
    page.set_default_timeout(9000)
    btn = lambda n: page.get_by_role("button",name=n,exact=True)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    status = lambda:page.evaluate("window.__TAURI_INTERNALS__.invoke('status')")
    dlg = page.locator("dialog")
    # Verify a metadata-only preflight on an already paired machine.
    if not expiry and "已找到虚拟麦克风" in page.locator(".monitor p").inner_text():
        btn("配置通话分享").click()
        btn("切到通话分享").click()
        expect(page.locator(".route-hint")).to_be_visible()
        assert not status()["cable"]
        print("Preflight class",page.locator(".route-hint").get_attribute("class"),flush=True)
    else:
        btn("先在本机试用").click()
    btn("设备与通话设置").click()
    if profile:
        btn("偏好").click()
        btn("按软件调整").click()
        btn("Discord").click()
        expect(btn("防抵消")).to_have_attribute("aria-pressed","true")
        btn("轻声增强").click()
        expect(btn("轻声增强")).to_have_attribute("aria-pressed","true")
        btn("本机试听").click()
        expect(dlg).to_contain_text("Discord · 轻声增强")
    else:
        btn("测试").click()
        btn("本机混音试听").click()
    selector=page.locator("#listen-source")
    for _ in range(12):
        assert child.poll() is None, "Silent child unavailable, no fallback permitted"
        ids = selector.locator("option").evaluate_all("opts=>opts.map(o=>o.value)")
        matches=[value for value in ids if value.startswith(str(child.pid)+"-")]
        if len(matches)==1:
            break
        dlg.get_by_role("button",name="刷新",exact=True).click()
        sleep(.25)
    assert len(matches)==1
    selector.select_option(value=matches[0])
    output=page.locator("#listen-output")
    assert output.input_value()
    def start():
        assert child.poll() is None and selector.input_value()==matches[0]
        expect(dlg.get_by_role("switch",name="本次加入麦克风")).to_have_attribute("aria-checked","false")
        btn("采集 5 秒").click()
        expect(dlg).to_contain_text("正在采集",timeout=18000)
        s=status()
        assert s["musicMode"]==("lift" if profile else "protect")
        assert s["musicClient"]==("discord" if profile else None)
        assert s["app"]["pid"]==child.pid and not s["mic"] and not s["cable"] and not s["audition"]["withMic"]
        return s["audition"]["ticket"]

    first=start()
    begin=monotonic()
    expect(btn("播放试听")).to_be_enabled(timeout=8200)
    captured=monotonic()-begin
    s=status()
    assert s["audition"]["elapsedMs"]==5000 and s["audition"]["ticket"]==first
    assert not s["app"] and not s["mic"] and not s["cable"] and not s["device"]
    assert not s["audition"]["musicHeard"] and not s["audition"]["voiceHeard"]
    if expiry:
        # Local-only mode. Ending the test source must not require a new
        # device session while a completed clip waits for confirmation.
        child.terminate()
        child.wait(timeout=5)
        ready_at = monotonic()
        expect(dlg.locator(".error")).to_contain_text("已过期",timeout=65000)
        lifetime = monotonic() - ready_at
        assert 57.0 < lifetime < 65.0, lifetime
        s = status()
        assert not any(s[k] for k in ("audition","checking","cable","mic","app","device"))
        expect(btn("播放试听")).to_have_count(0)
        expect(btn("采集 5 秒")).to_be_visible()
        btn("返回").click()
        if profile:
            btn("返回").click()
        btn("完成").click()
        assert not errors,errors
        print(f"PASS local-only mode, unplayed clip expired after {lifetime:.2f}s, no active streams")
        return
    btn("播放试听").click()
    expect(dlg).to_contain_text("正在本机播放",timeout=15000)
    begin=monotonic()
    expect(dlg).to_contain_text("片段已清除",timeout=8000)
    elapsed=monotonic()-begin
    assert 4.0<captured<7 and 4.0<elapsed<7
    s=status()
    assert not s["audition"] and not s["checking"] and not s["cable"] and not s["mic"]
    print(f"PASS native 5 s capture and local playback (UI {captured:.2f}s + {elapsed:.2f}s), signal exactly silent, sources released before playback",flush=True)
    assert start()!=first
    procs=[p for p in psutil.Process().children() if Path(p.exe()).resolve()==exe.resolve()]
    assert len(procs)==1
    hwnd=app_window(procs[0])
    assert hwnd
    ct.windll.user32.ShowWindowAsync(hwnd,6)
    try:
        expect(page.locator(".shell")).to_have_attribute("data-presented","false")
        page.wait_for_function("async()=>!(await window.__TAURI_INTERNALS__.invoke('status')).audition",timeout=3000)
    finally:
        ct.windll.user32.ShowWindowAsync(hwnd,9)
    expect(page.locator(".shell")).to_have_attribute("data-presented","true")
    expect(btn("采集 5 秒")).to_be_enabled()
    assert start()!=first
    child.terminate()
    child.wait(timeout=5)
    expect(dlg.locator(".error")).to_contain_text("试听来源已断开")
    assert not status()["audition"]
    assert not status()["mic"] and not status()["cable"]
    btn("返回").click()
    if profile:
        expect(btn("Discord")).to_have_attribute("aria-pressed","true")
        btn("返回").click()
    btn("完成").click()
    assert not errors,errors
    print("PASS native minimize cancels, player exit discards, no microphone or virtual stream",flush=True)


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--local",action="store_true")
    parser.add_argument("--profile",action="store_true",help="Use a local Discord profile override, without launching Discord")
    parser.add_argument("--expiry",action="store_true",help="Select local-only mode and verify actual 60-second expiry without playback")
    args=parser.parse_args()
    exe=ROOT/"target/release/samehear.exe" if args.local else ROOT/"artifacts"/f"SameHear-v{VERSION}-win-x64"/"SameHear.exe"
    build = subprocess.run(["cargo", "test", "--release", "--locked", "--offline",
                            "-p", "samehear-audio", "--lib", "--no-run", "--message-format=json"],
                           cwd=ROOT, stdout=subprocess.PIPE, check=True, creationflags=subprocess.CREATE_NO_WINDOW)
    binaries = [msg["executable"] for msg in map(json.loads,build.stdout.splitlines())
                if msg.get("executable") and msg["target"]["name"]=="samehear_audio" and msg["profile"]["test"]]
    assert len(binaries) == 1
    test=Path(binaries[0]).resolve()
    assert test.parent==(ROOT/"target/release/deps").resolve() and test.name.startswith("samehear_audio-") and test.suffix==".exe"
    assert not any((p.info["name"] or "").lower()=="samehear.exe" for p in psutil.process_iter(["name"]))
    with TemporaryDirectory(prefix="samehear-audition-",ignore_cleanup_errors=True) as folder,sync_playwright() as pw:
        child=subprocess.Popen([str(test),"--ignored","--exact","platform::audition::tests::silent_player"],
            cwd=folder,env=dict(os.environ,SAMEHEAR_SILENT_AUDITION_CHILD="1"),creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            with desktop(pw,Path(folder),VERSION,exe) as page:
                exercise(page,child,exe,args.expiry,args.profile)
        finally:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=5)


if __name__=="__main__":
    main()

"""Preflight the isolated local mic trial. No mic access without --live-once.

Run a live trial only with the participant's approval. No audio, device IDs,
screenshots or traces are written. The application owns the 12-second cutoff.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile
from time import monotonic

from playwright.sync_api import expect, sync_playwright
from desktop_smoke import ROOT, app_window, wait_port, window_close


def trial(page, proc, live):
    page.set_default_timeout(7000)

    def button(name):
        return page.get_by_role("button", name=name, exact=True)

    def status():
        return page.evaluate("""async () => {
            const s = await window.__TAURI_INTERNALS__.invoke("status")
            return { mic:!!s.mic && !s.micPending, pending:!!s.micPending, sending:!!s.cable, trial:s.voiceCheck, checking:s.checking,
                other:!!(s.app || s.device || s.call || s.test), error:!!s.error }
        }""")

    expect(button("模拟通话")).to_be_enabled()
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    button("设备与通话设置").click()
    expect(button("本机试麦")).to_be_enabled()
    expect(page.locator("#route")).to_have_value("")
    expect(page.get_by_role("switch", name="分享快捷键")).to_have_attribute("aria-checked", "false")
    mic = page.locator("#device option:checked").inner_text()
    if "realtek" not in mic.lower() or "麦克风" not in mic:
        raise RuntimeError("Skipped trial: expected the selected Realtek microphone")
    button("本机试麦").click()
    expect(page.locator("dialog")).to_contain_text("不发给通话软件")
    expect(button("开麦试 12 秒")).to_be_enabled()
    if any(status().values()):
        raise RuntimeError("Audio not idle")
    print("PASS Realtek selected, local-only, all endpoints idle", flush=True)
    if not live:
        button("返回").click()
        button("完成").click()
        return
    # The operator has already consented. Offer a visible preparation period
    # and let them cancel by closing, minimizing, or leaving the trial page.
    heading = page.locator("dialog h2")
    for n in range(10, 0, -1):
        if not app_window(proc) or not button("开麦试 12 秒").is_visible():
            raise RuntimeError("Preparation cancelled")
        heading.evaluate("(el, n) => {el.textContent = '本机试麦 · ' + n + ' 秒后开始'}", n)
        page.wait_for_timeout(1000)
    heading.evaluate("el => {el.textContent = '本机试麦'}")
    if any(status().values()) or page.evaluate("document.visibilityState !== 'visible'"):
        raise RuntimeError("Preparation interrupted")
    # Exactly one start attempt, never retry a failed or interrupted trial.
    began = monotonic()
    button("开麦试 12 秒").click(timeout=1500)
    connected = None
    while monotonic() - (connected or began) < 13:
        info = status()
        if info["sending"] or info["other"] or info["error"]:
            raise RuntimeError("Unexpected route or device error")
        if info["mic"]:
            connected = connected or monotonic()
            assert info["trial"] and info["checking"]
        elif connected and not info["checking"]:
            print("Mic closed, local aggregates:", info["trial"], flush=True)
            if info["trial"]:
                expect(page.locator("dialog")).to_contain_text("麦克风已关闭")
                print(page.locator("dialog .guide strong").inner_text(), flush=True)
                page.wait_for_timeout(2000)
            return
        page.wait_for_timeout(100)
    raise RuntimeError("Trial did not finish normally")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=ROOT / "target/release/samehear.exe")
    parser.add_argument("--live-once", action="store_true")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="samehear-trial-", ignore_cleanup_errors=True) as tmp:
        env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=tmp,
                   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-address=127.0.0.1 --remote-debugging-port=0")
        proc = subprocess.Popen([str(args.exe.resolve())], cwd=tmp, env=env)
        try:
            port = wait_port(Path(tmp), proc)
            with sync_playwright() as pw:
                browser = pw.chromium.connect_over_cdp(port)
                page, = browser.contexts[0].pages
                trial(page, proc, args.live_once)
                window_close(proc)
                assert proc.wait(timeout=6) == 0
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=5)


if __name__ == "__main__":
    main()

"""Open the previous releases and this build against one disposable WebView2 profile."""
from pathlib import Path
import json
import os
import subprocess
from tempfile import TemporaryDirectory
from time import sleep, monotonic
from contextlib import contextmanager

from playwright.sync_api import expect, sync_playwright
from desktop_smoke import ROOT, browser_endpoints, wait_port, window_close

VERSION = json.loads((ROOT / "package.json").read_bytes())["version"]


@contextmanager
def desktop(pw, folder, version, exe=None):
    exe = exe or ROOT / "artifacts" / f"SameHear-v{version}-win-x64" / "SameHear.exe"
    env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=str(folder),
               WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS="--remote-debugging-address=127.0.0.1 --remote-debugging-port=0")
    previous = set(browser_endpoints(folder))
    proc = subprocess.Popen([str(exe)], cwd=folder, env=env)
    try:
        port = wait_port(folder, proc, previous)
        until = monotonic() + 15
        while True:
            try:
                browser = pw.chromium.connect_over_cdp(port, timeout=3000)
                break
            except Exception:
                if monotonic() >= until:
                    raise
                sleep(0.15)
                port = wait_port(folder, proc, previous)
        pages = browser.contexts[0].pages
        assert len(pages) == 1
        page = pages[0]
        if version in ("1.0.0-beta.3", "1.0.0-beta.4", "1.0.0-beta.5", "1.0.0-beta.6", "1.0.0-beta.7", "1.0.0-beta.8", "1.0.0-beta.9", "1.0.0-beta.10", VERSION):
            expect(page.locator(".bottom .primary")).to_have_text("配置通话分享")
            expect(page.locator(".bottom .primary")).to_be_enabled()
        else:
            expect(page.locator("h1")).to_have_text("等待开始")
            expect(page.get_by_role("button", name="15 秒自测")).to_be_enabled()
        expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
        yield page
        assert not page.evaluate("document.querySelector('dialog').open")
        window_close(proc)
        assert proc.wait(timeout=8) == 0
        sleep(0.7)
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(5)


def main():
    with TemporaryDirectory(prefix="samehear-migration-", ignore_cleanup_errors=True) as tmp, sync_playwright() as pw:
        profile = Path(tmp)
        with desktop(pw, profile, "0.6.0") as page:
            page.locator("#music").fill("37")
            page.get_by_role("button", name="设备与通话设置").click()
            expect(page.locator("#route")).to_have_value("")
            page.get_by_role("switch", name="说话时降低音乐").click()
            page.get_by_role("switch", name="自动平衡分享音量").click()
            page.get_by_role("button", name="完成").click()
            page.wait_for_function("localStorage.getItem('samehear.enhanced')==='true' && localStorage.getItem('samehear.ducking')==='false'")
        with desktop(pw, profile, "1.0.0-beta.1") as page:
            expect(page.locator("#music")).to_have_value("37")
            page.locator("#music").fill("39")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='39'")
        with desktop(pw, profile, "1.0.0-beta.2") as page:
            expect(page.locator("#music")).to_have_value("39")
            page.locator("#music").fill("42")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='42'")
        with desktop(pw, profile, "1.0.0-beta.3") as page:
            expect(page.locator("#music")).to_have_value("42")
            page.locator("#music").fill("44")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='44'")
        with desktop(pw, profile, "1.0.0-beta.4") as page:
            expect(page.locator("#music")).to_have_value("44")
            page.locator("#music").fill("46")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='46'")
        with desktop(pw, profile, "1.0.0-beta.5") as page:
            expect(page.locator("#music")).to_have_value("46")
            page.locator("#music").fill("48")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='48'")
        with desktop(pw, profile, "1.0.0-beta.6") as page:
            expect(page.locator("#music")).to_have_value("48")
            page.locator("#music").fill("50")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='50'")
        with desktop(pw, profile, "1.0.0-beta.7") as page:
            expect(page.locator("#music")).to_have_value("50")
            page.locator("#music").fill("52")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='52'")
        with desktop(pw, profile, "1.0.0-beta.8") as page:
            expect(page.locator("#music")).to_have_value("52")
            page.locator("#music").fill("54")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='54'")
        with desktop(pw, profile, "1.0.0-beta.9") as page:
            expect(page.locator("#music")).to_have_value("54")
            page.locator("#music").fill("56")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='56'")
        with desktop(pw, profile, "1.0.0-beta.10") as page:
            expect(page.locator("#music")).to_have_value("56")
            page.locator("#music").fill("58")
            page.wait_for_function("localStorage.getItem('samehear.appVolume')==='58'")
        with desktop(pw, profile, VERSION) as page:
            expect(page.locator("#music")).to_have_value("58")
            expect(page.locator(".controls .record-meter")).to_have_count(2)
            expect(page.locator(".controls .silent")).to_have_count(2)
            expect(page.locator("dialog")).to_be_hidden()
            page.locator("header [aria-label='设备与通话设置']").click()
            expect(page.locator("#route")).to_have_value("")
            page.get_by_role("button", name="偏好", exact=True).click()
            expect(page.get_by_role("switch", name="说话时降低音乐")).to_have_attribute("aria-checked", "false")
            expect(page.get_by_role("switch", name="自动平衡分享音量")).to_have_attribute("aria-checked", "true")
            page.get_by_role("button", name="恢复默认设置").click()
            page.get_by_role("button", name="确认恢复").click()
            page.get_by_role("button", name="完成").click()
            expect(page.locator("#music")).to_have_value("40")
        with desktop(pw, profile, VERSION) as page:
            expect(page.locator("#music")).to_have_value("40")
            assert not page.evaluate("localStorage.getItem('samehear.lastApp')")
        print("PASS v0.6.0 through beta.1 to beta.10 then " + VERSION + " settings migration, safe restart, reset and normal exit")


if __name__ == "__main__":
    main()

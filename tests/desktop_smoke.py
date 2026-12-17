"""Windows-only smoke test for the built SameHear WebView2 application.

Needs Python 3.10+ and playwright. The default test uses in-memory signals only.
--loopback additionally selects this test's own synthetic child by PID, never
touches the microphone switch and never sends audio to a virtual cable.
--cable-test sends the four synthetic stages into one validated idle VB-CABLE
and reads its paired return. It leaves the real microphone switch alone.
"""
import argparse
import ctypes as ct
import os
from pathlib import Path
import subprocess
import tempfile
from time import monotonic, sleep
from ctypes import wintypes as wt

from playwright.sync_api import expect, sync_playwright


ROOT = Path(__file__).resolve().parents[1]
SHOTS = ROOT / "target" / "screens"


def browser_endpoints(profile):
    # A reused profile can still contain the last browser's port, and
    # WebView2 may hold an exclusive handle while replacing that file.
    try:
        for path in profile.rglob("DevToolsActivePort"):
            try:
                lines = path.read_text(encoding="ascii").splitlines()
            except (OSError, UnicodeError):
                continue
            if (len(lines) >= 2 and lines[0].isdigit() and len(lines[0]) <= 5
                    and 0 < int(lines[0]) <= 65535 and lines[1].startswith("/devtools/browser/")):
                yield int(lines[0]), lines[1]
    except OSError:
        # Chromium can remove temporary directories during enumeration.
        return


def wait_port(profile, proc, previous=()):
    start = monotonic()
    while monotonic() - start < 20:
        if proc.poll() is not None:
            raise RuntimeError(f"SameHear exited early (code {proc.returncode})")
        for endpoint in browser_endpoints(profile):
            if endpoint not in previous:
                return f"http://127.0.0.1:{endpoint[0]}"
        sleep(0.1)
    raise RuntimeError("The isolated WebView2 instance did not expose its test port")


def app_window(proc):
    user32 = ct.WinDLL("user32", use_last_error=True)
    windows = []

    @ct.WINFUNCTYPE(wt.BOOL, wt.HWND, wt.LPARAM)
    def visit(hwnd, param):
        pid = wt.DWORD()
        handle = wt.HWND(hwnd)
        user32.GetWindowThreadProcessId(handle, ct.byref(pid))
        if pid.value == proc.pid and user32.IsWindowVisible(handle):
            title = ct.create_unicode_buffer(256)
            user32.GetWindowTextW(handle, title, 256)
            if title.value == "SameHear":
                windows.append(handle)
        return True

    user32.EnumWindows(visit, 0)
    assert len(windows) <= 1, f"Expected at most one app window, got {len(windows)}"
    return windows[0] if windows else None


def window_close(proc):
    hwnd = app_window(proc)
    assert hwnd, "Expected a visible window"
    assert ct.WinDLL("user32", use_last_error=True).PostMessageW(hwnd, 0x0010, 0, 0)  # WM_CLOSE


def tray_restore(proc, opts):
    def wait_visible(expected):
        until = monotonic() + 6
        while monotonic() < until:
            assert proc.poll() is None, "Closing to tray unexpectedly terminated the process"
            if bool(app_window(proc)) is expected:
                return
            sleep(0.05)
        raise AssertionError(f"Expected SameHear window visible={expected}")

    wait_visible(False)
    with tempfile.TemporaryDirectory(prefix="samehear-second-", ignore_cleanup_errors=True) as tmp:
        env = dict(os.environ, WEBVIEW2_USER_DATA_FOLDER=tmp)
        duplicate = subprocess.Popen([str(opts.exe.resolve())], cwd=tmp, env=env)
        try:
            assert duplicate.wait(timeout=8) == 0
        finally:
            if duplicate.poll() is None:
                duplicate.terminate()
                duplicate.wait(timeout=5)
    wait_visible(True)


def screenshot(page, name):
    dims = page.evaluate("""() => ({
        width:innerWidth, height:innerHeight,
        horizontal:document.documentElement.scrollWidth - innerWidth,
        vertical:document.documentElement.scrollHeight - innerHeight,
        buttonBottom:Math.round(document.querySelector('.bottom .primary').getBoundingClientRect().bottom)
    })""")
    print(name, dims, flush=True)
    page.screenshot(path=SHOTS / f"{name}.png")
    assert dims["horizontal"] <= 1
    if name != 'settings':
        assert dims["buttonBottom"] <= dims["height"]
    if "test" in name or "rehearsal" in name:
        assert dims["vertical"] == 0


def settings_tab(page, section, *, open_sheet=False):
    if open_sheet:
        page.locator("header [aria-label='设备与通话设置']").click()
    page.get_by_role("button", name=section, exact=True).click()


def rehearsal(page, proc, opts):
    def btn(name):
        return page.get_by_role("button", name=name, exact=True)

    def silent():
        page.wait_for_function(r"""() => !/l2 -?[1-9]\d*/.test(
            document.querySelector('.wave .signal .cord')?.getAttribute('d') || '')""")

    def moving():
        page.wait_for_function(r"""() => document.querySelector('.wave .signal .cord')
            ?.getAttribute('d').match(/l2 -?[1-9]\d*/g)?.length >= 4""")

    heading = page.locator("h1")
    primary = page.locator(".bottom .primary")
    voice = page.get_by_role("switch", name="模拟人声")
    music = page.locator("#music")
    settings_tab(page, "测试", open_sheet=True)
    btn("模拟通话").click()
    expect(heading).to_have_text("等待模拟接通")
    expect(page.locator("#application")).to_have_count(0)
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_count(0)
    expect(btn("设备与通话设置")).to_be_disabled()
    expect(music).to_have_value("40")
    expect(primary).to_have_text("模拟接通")
    silent()
    screenshot(page, "rehearsal-waiting")
    primary.click()
    expect(heading).to_have_text("仅模拟人声")
    moving()
    primary.click()
    expect(heading).to_have_text("人声 + 音乐")
    expect(primary).to_have_text("停止分享音乐")
    expect(page.locator(".monitor p")).to_contain_text("音乐已自动降低")
    expect(page.locator(".controls [role=meter]")).to_have_count(2)
    expect(page.locator(".controls [role=meter] .arcs path")).to_have_count(4)
    music.press("End")
    expect(music).to_have_value("100")
    music.evaluate("node => node.blur()")
    # The illustrated cable has twelve peaks. Wait for a full set of
    # readings in addition to checking the individual channel meters.
    fill_start = monotonic()
    page.wait_for_function(r"""() => document.querySelector('.wave .signal .cord')?.getAttribute('d').match(/l2 -?[1-9]\d*/g)?.length === 12
        && [...document.querySelectorAll('.controls [role=meter]')].every(i => Number(i.ariaValueNow) >= 30)""", timeout=12000)
    print(f"PASS 12 active cable peaks with both channel meters in {monotonic()-fill_start:.2f}s", flush=True)
    screenshot(page, "rehearsal-mixed")
    cdp = page.context.new_cdp_session(page)
    cdp.send("Emulation.setDeviceMetricsOverride", dict(width=358, height=505, deviceScaleFactor=1, mobile=False))
    screenshot(page, "small-rehearsal")
    cdp.send("Emulation.clearDeviceMetricsOverride")
    # Test the new caption buttons only on this isolated app window.
    hwnd = app_window(proc)
    btn("最小化").click()
    expect(page.locator(".shell")).to_have_attribute("data-presented", "false")
    assert ct.windll.user32.IsIconic(hwnd)
    ct.windll.user32.ShowWindowAsync(hwnd, 9)  # SW_RESTORE
    expect(page.locator(".shell")).to_have_attribute("data-presented", "true")
    moving()
    window_close(proc)
    expect(page.locator(".shell")).to_have_attribute("data-presented", "false")
    signal = page.locator(".wave .signal .cord")
    frozen = signal.get_attribute("d")
    sleep(1)
    assert frozen and signal.get_attribute("d") == frozen
    tray_restore(proc, opts)
    expect(page.locator(".shell")).to_have_attribute("data-presented", "true")
    moving()
    page.wait_for_function("""d => document.querySelector('.wave .signal .cord').getAttribute('d') !== d""", arg=frozen)
    print("PASS minimize and restore, native tray freezes the SVG, fresh samples after restore", flush=True)
    expect(heading).to_have_text("人声 + 音乐")
    expect(music).to_have_value("100")
    print("PASS close to tray, second instance exits and first restores with original mix", flush=True)
    primary.click()
    expect(heading).to_have_text("仅模拟人声")
    expect(voice).to_have_attribute("aria-checked", "true")
    expect(page.locator(".controls [role=meter]")).to_have_count(2)
    expect(page.locator(".controls [role=meter]").first).to_have_attribute("aria-valuenow", "0")
    expect(page.locator(".controls .mic-slider .record-meter:not(.silent)")).to_be_visible()
    moving()
    primary.click()
    expect(heading).to_have_text("人声 + 音乐")
    voice.click()
    expect(heading).to_have_text("仅模拟音乐")
    expect(page.locator("#voice")).to_be_disabled()
    expect(page.locator(".controls .mic-slider .record-meter:not(.silent)")).to_have_count(0)
    moving()
    btn("模拟挂断").click()
    expect(heading).to_have_text("等待模拟接通")
    silent()
    primary.click()
    expect(heading).to_have_text("暂无声音")
    expect(voice).to_have_attribute("aria-checked", "false")
    expect(primary).to_have_text("开始分享")
    silent()
    voice.click()
    expect(heading).to_have_text("仅模拟人声")
    primary.click()
    expect(heading).to_have_text("人声 + 音乐")
    moving()
    btn("模拟第二个程序接入").click()
    expect(heading).to_have_text("已暂停转发")
    expect(primary).to_have_text("回到待机")
    silent()
    screenshot(page, "rehearsal-conflict")
    primary.click()
    expect(heading).to_have_text("等待模拟接通")
    btn("收起到托盘").click()
    tray_restore(proc, opts)
    expect(heading).to_have_text("等待模拟接通")
    primary.click()
    expect(heading).to_have_text("仅模拟人声")
    btn("结束演练").click()
    expect(heading).to_have_text("等待开始")
    expect(music).to_have_value("41")
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    print("PASS rehearsal, meters, stopping music, mute across redial, conflict recovery, volume isolation", flush=True)


def shortcut_rehearsal(page, proc, opts):
    """Only the test process receives WM_HOTKEY. Never generate desktop keystrokes."""
    import psutil
    kernel = ct.WinDLL("kernel32", use_last_error=True)
    user = ct.WinDLL("user32", use_last_error=True)
    kernel.OpenThread.restype = wt.HANDLE
    kernel.GetThreadDescription.argtypes = [wt.HANDLE, ct.POINTER(wt.LPWSTR)]
    kernel.GetProcessIdOfThread.argtypes = [wt.HANDLE]
    kernel.LocalFree.argtypes = [wt.LPVOID]
    kernel.CloseHandle.argtypes = [wt.HANDLE]

    def key():
        for entry in psutil.Process(proc.pid).threads():
            handle = kernel.OpenThread(0x0800, False, entry.id)  # THREAD_QUERY_LIMITED_INFORMATION
            if not handle:
                continue
            name = wt.LPWSTR()
            try:
                if (kernel.GetProcessIdOfThread(handle) == proc.pid and
                        kernel.GetThreadDescription(handle, ct.byref(name)) >= 0 and
                        name.value == "samehear-shortcut"):
                    assert user.PostThreadMessageW(entry.id, 0x0312, 0x5348, (0x77 << 16) | 6)
                    return
            finally:
                if name:
                    kernel.LocalFree(name)
                kernel.CloseHandle(handle)
        raise AssertionError("Cannot find shortcut worker belonging to test process")

    def btn(name):
        return page.get_by_role("button", name=name, exact=True)

    primary = page.locator(".bottom .primary")
    heading = page.locator("h1")
    switch = page.get_by_role("switch", name="分享快捷键")
    profile = page.get_by_role("switch", name="通话音乐优化")
    btn("设备与通话设置").click()
    expect(page.locator("#route")).to_have_value("")
    settings_tab(page, "偏好")
    expect(profile).to_have_attribute("aria-checked", "true")
    profile.click()
    expect(profile).to_have_attribute("aria-checked", "false")
    expect(switch).to_have_attribute("aria-checked", "false")
    # Exercise a real registration conflict using a reservation owned by the test.
    assert user.RegisterHotKey(None, 0x5354, 6, 0x77), "Ctrl+Shift+F8 already in use"
    try:
        switch.click()
        expect(page.locator("dialog [role=alert]")).to_contain_text("注册失败")
        expect(switch).to_have_attribute("aria-checked", "false")
    finally:
        assert user.UnregisterHotKey(None, 0x5354)
    switch.click()
    expect(switch).to_have_attribute("aria-checked", "true")
    assert not user.RegisterHotKey(None, 0x5354, 6, 0x77)
    btn("更改快捷键").click()
    page.get_by_label("按键", exact=True).select_option("F9")
    assert user.RegisterHotKey(None, 0x5354, 6, 0x78), "Ctrl+Shift+F9 already in use"
    try:
        btn("保存快捷键").click()
        expect(page.locator("dialog [role=alert]")).to_contain_text("注册失败")
        assert not user.RegisterHotKey(None, 0x5354, 6, 0x77)
    finally:
        assert user.UnregisterHotKey(None, 0x5354)
    btn("保存快捷键").click()
    expect(page.locator("dialog kbd")).to_contain_text("F9")
    assert not user.RegisterHotKey(None, 0x5354, 6, 0x78)
    assert user.RegisterHotKey(None, 0x5354, 6, 0x77)
    assert user.UnregisterHotKey(None, 0x5354)
    btn("更改快捷键").click()
    btn("恢复 Ctrl + Shift + F8").click()
    btn("保存快捷键").click()
    expect(page.locator("dialog kbd")).to_contain_text("F8")
    assert user.RegisterHotKey(None, 0x5354, 6, 0x78)
    assert user.UnregisterHotKey(None, 0x5354)
    print("PASS native hotkey rebind, atomic conflict and reset", flush=True)
    btn("完成").click()
    key()
    expect(page.locator("main > .error")).to_contain_text("未发送")
    expect(heading).to_have_text("等待开始")
    page.reload()
    expect(primary).to_have_text("开始检测")
    settings_tab(page, "偏好", open_sheet=True)
    expect(switch).to_have_attribute("aria-checked", "true")
    expect(profile).to_have_attribute("aria-checked", "false")
    profile.click()
    expect(profile).to_have_attribute("aria-checked", "true")
    settings_tab(page, "测试")
    btn("模拟通话").click()
    btn("模拟接通").click()
    expect(heading).to_have_text("仅模拟人声")
    expect(primary.locator("kbd")).to_be_visible()
    btn("收起到托盘").click()
    limit = monotonic() + 4
    while app_window(proc):
        assert monotonic() < limit
        sleep(0.03)
    key()
    expect(heading).to_have_text("人声 + 音乐")
    assert not app_window(proc)
    key()
    expect(heading).to_have_text("仅模拟人声")
    assert not app_window(proc)
    tray_restore(proc, opts)
    voice = page.get_by_role("switch", name="模拟人声")
    voice.click()
    expect(heading).to_have_text("暂无声音")
    key()
    expect(heading).to_have_text("仅模拟音乐")
    screenshot(page, "shortcut-rehearsal")
    key()
    expect(heading).to_have_text("暂无声音")
    expect(voice).to_have_attribute("aria-checked", "false")
    btn("结束演练").click()
    settings_tab(page, "偏好", open_sheet=True)
    switch.click()
    expect(switch).to_have_attribute("aria-checked", "false")
    assert user.RegisterHotKey(None, 0x5354, 6, 0x77)
    assert user.UnregisterHotKey(None, 0x5354)
    btn("完成").click()
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    print("PASS native shortcut conflict, restore, local guard, tray start/stop, voice independence and release", flush=True)


def smoke(page, proc, opts):
    page.set_default_timeout(6000)
    errors = []
    page.on("pageerror", lambda e: errors.append(str(e)))
    button = page.locator(".bottom .primary")
    test = page.get_by_role("button", name="15 秒自测")
    mic = page.get_by_role("switch", name="我的麦克风")
    heading = page.locator("h1")
    settings = page.get_by_role("button", name="设备与通话设置")
    expect(button).to_have_text("配置通话分享")
    expect(button).to_be_enabled(timeout=15000)
    expect(heading).to_have_text("准备分享音乐")
    expect(mic).to_have_attribute("aria-checked", "false")
    if opts.existing_cable:
        # Only open the passive route summary. Never activate setup or an audio stream.
        expect(page.locator(".monitor p")).to_contain_text("已找到虚拟麦克风", timeout=15000)
        page.locator(".foot").click()
        dialog = page.locator("dialog")
        expect(dialog.locator(".route-summary")).to_be_visible()
        expect(dialog.get_by_role("button", name="下载并安装 VB-CABLE")).to_have_count(0)
        expect(dialog.get_by_role("button", name="切到通话分享")).to_be_enabled(timeout=15000)
        dialog.get_by_role("button", name="先在本机试用").click()
        expect(dialog).to_be_hidden()
        expect(heading).to_have_text("等待开始")
        expect(mic).to_have_attribute("aria-checked", "false")
        print("PASS installed pair recognized with setup hidden, no automatic sharing", flush=True)
    else:
        page.get_by_role("button", name="先在本机试用").click()
    settings.click()
    expect(page.locator("dialog")).to_be_visible()
    page.locator("#route").select_option(value="")
    settings_tab(page, "偏好")
    ducking = page.get_by_role("switch", name="说话时降低音乐")
    expect(ducking).to_have_attribute("aria-checked", "true")
    ducking.click()
    expect(ducking).to_have_attribute("aria-checked", "false")
    ducking.click()
    expect(ducking).to_have_attribute("aria-checked", "true")
    settings_tab(page, "设备")
    page.get_by_role("button", name="本机试麦").click()
    expect(page.locator("dialog")).to_contain_text("不保存、不播放、不发给通话软件")
    expect(page.get_by_role("button", name="开麦试 12 秒")).to_be_enabled()
    # Stay on the consent screen. A normal smoke test must never open a mic.
    page.get_by_role("button", name="返回").click()
    expect(page.locator("#route")).to_be_enabled()
    screenshot(page, "settings")
    settings_tab(page, "偏好")
    boost = page.get_by_role("switch", name="自动平衡分享音量")
    expect(boost).to_have_attribute("aria-checked", "false")
    boost.click()
    expect(boost).to_have_attribute("aria-checked", "true")
    boost.click()
    expect(boost).to_have_attribute("aria-checked", "false")
    settings_tab(page, "测试")
    page.get_by_role("button", name="通话音频检测").click()
    expect(page.get_by_role("button", name="发送测试音")).to_have_count(0)
    page.get_by_role("button", name="开始模拟检测").click()
    expect(page.locator(".check-summary")).to_contain_text("模拟检测通过")
    expect(page.locator(".stages .ok")).to_have_count(4)
    expect(page.locator(".metrics")).to_contain_text("最长断音 0 ms")
    screenshot(page, "simulation")
    page.locator(".check-help summary").click()
    expect(page.locator(".check-help")).to_contain_text("语音激活")
    page.locator(".check-help summary").click()
    page.get_by_role("button", name="返回").click()
    if opts.cable_test:
        settings_tab(page, "设备")
        route = page.locator("#route")
        selected = route.locator('option:not([value=""])')
        expect(selected).to_have_count(1, timeout=12000)
        route.select_option(value=selected.get_attribute("value"))
        settings_tab(page, "测试")
        page.get_by_role("button", name="通话音频检测").click()
        send = page.get_by_role("button", name="发送测试音")
        send.click()
        stop = page.locator("dialog").get_by_role("button", name="停止检测")
        expect(stop).to_be_enabled(timeout=2000)
        expect(page.locator(".check-summary")).to_contain_text("真实麦克风")
        expect(page.locator(".microphone [role=switch]")).to_have_attribute("aria-checked", "false")
        expect(page.locator(".metrics")).to_be_visible(timeout=56000)
        expect(page.locator(".stages .ok")).to_have_count(4)
        expect(page.locator(".metrics")).to_contain_text("虚拟声卡回读")
        if not opts.continuity:
            expect(page.locator(".check-summary")).to_contain_text("虚拟麦克风已收到测试音")
            expect(page.locator(".metrics")).to_contain_text("最长断音 0 ms")
        print("VB-CABLE", page.locator(".metrics").inner_text(), flush=True)
        screenshot(page, "cable-return")
        if opts.continuity:
            page.get_by_role("button", name="发送 30 秒测试音").click()
            expect(stop).to_be_enabled(timeout=2000)
            expect(page.locator(".check-summary")).to_contain_text("正在检测连续性", timeout=50000)
            expect(page.locator(".check-summary")).to_contain_text("约剩")
            expect(page.locator(".microphone [role=switch]")).to_have_attribute("aria-checked", "false")
            screenshot(page, "continuity-running")
            expect(page.locator(".metrics")).to_contain_text("30 秒虚拟声卡回读", timeout=38000)
            expect(page.locator(".stages .ok")).to_have_count(4)
            results = page.locator(".metrics").inner_text()
            if "最长断音 0 ms" not in results or "设备中断" in results:
                expect(page.locator(".check-summary.failed")).to_be_visible()
            print("VB-CABLE continuity", results, flush=True)
            screenshot(page, "continuity-result")
        page.get_by_role("button", name="返回").click()
        settings_tab(page, "设备")
        route.select_option(value="")
    page.get_by_role("button", name="完成").click()
    expect(page.locator("dialog")).to_be_hidden()
    expect(button).to_have_text("开始检测")
    screenshot(page, "home")
    # Stop at the confirmation dialog. Never start an endpoint capture.
    picker = page.locator("#application")
    if picker.is_enabled():
        picker.click()
    playback_option = page.locator('#app-options [data-id="playback"]')
    if playback_option.count():
        playback_option.click()
        button.click()
        expect(page.locator("#playback")).to_be_enabled()
        expect(page.locator("dialog")).not_to_contain_text("正在检查通话回声风险")
        if page.locator(".guide.danger").count():
            expect(page.locator(".confirm-playback input")).to_have_count(0)
            expect(page.get_by_role("button", name="改用多选应用")).to_be_enabled()
        else:
            expect(page.locator(".confirm-playback input")).not_to_be_checked()
        expect(page.locator("dialog .primary")).to_be_disabled()
        page.keyboard.press("Escape")
        expect(page.locator("dialog")).to_be_hidden()
        expect(heading).to_have_text("等待开始")
        print("PASS real playback list and cancellation without opening the endpoint", flush=True)
    elif picker.get_attribute("aria-expanded") == "true":
        picker.press("Escape")
    page.locator("#music").press("ArrowRight")
    expect(page.locator("#music")).to_have_value("41")
    settings_tab(page, "测试", open_sheet=True)
    test.click()
    start = monotonic()
    expect(heading).to_have_text("混音自测中")
    expect(mic).to_have_count(0)
    expect(page.locator("#music")).to_have_value("40")
    page.wait_for_function(r"() => document.querySelector('.wave .signal .cord')?.getAttribute('d').match(/l2 -?[1-9]\d*/g)?.length >= 8 && Number(document.querySelector('.controls .mic-slider [role=meter]').ariaValueNow) >= 30")
    expect(page.locator(".countdown")).not_to_contain_text("15 秒")
    screenshot(page, "test")
    for field in ["music", "voice"]:
        page.locator("#" + field).press("Home")
        expect(page.locator("#" + field)).to_have_value("0")
    expect(page.locator(".controls [role=meter]")).to_have_count(2)
    expect(page.locator(".controls .record-meter:not(.silent)")).to_have_count(0)
    page.locator("#music").press("End")
    page.locator("#voice").press("End")
    expect(page.locator(".controls .record-meter:not(.silent)")).to_have_count(2)
    cdp = page.context.new_cdp_session(page)
    cdp.send("Emulation.setDeviceMetricsOverride", dict(width=358, height=505, deviceScaleFactor=1, mobile=False))
    screenshot(page, "small-test")
    cdp.send("Emulation.clearDeviceMetricsOverride")
    expect(heading).to_have_text("等待开始", timeout=18000)
    elapsed = monotonic() - start
    print(f"Automatic stop after {elapsed:.2f}s", flush=True)
    assert 14.5 <= elapsed <= 17.0
    expect(page.locator(".monitor p")).to_contain_text("本机混音自测通过")
    expect(page.locator("#music")).to_have_value("41")
    expect(mic).to_have_attribute("aria-checked", "false")
    settings_tab(page, "测试", open_sheet=True)
    test.click()
    expect(button).to_have_text("停止自测")
    expect(page.locator("#music")).to_have_value("40")
    button.click()
    expect(heading).to_have_text("等待开始")
    expect(page.locator("#music")).to_have_value("41")
    expect(page.locator(".monitor p")).not_to_contain_text("通过")
    rehearsal(page, proc, opts)
    if opts.shortcut:
        shortcut_rehearsal(page, proc, opts)
    assert not errors, errors
    if opts.loopback:
        child = subprocess.Popen([str(opts.check), "--child-a"])
        try:
            app = page.locator("#application")
            item = page.locator(f'#app-options [data-id^="{child.pid}-"]')
            for _ in range(20):
                if app.is_enabled():
                    app.click()
                    if item.count():
                        break
                    app.press("Escape")
                page.get_by_role("button", name="刷新").click()
                page.wait_for_timeout(150)
            expect(item).to_have_count(1)
            assert child.poll() is None and "samehear-check" in item.text_content().lower()
            item.click()
            assert app.get_attribute("data-selected").startswith(f"{child.pid}-")
            expect(button).to_have_text("开始检测")
            connecting = monotonic()
            button.click()
            expect(button).to_have_text("停止检测")
            expect(heading).to_have_text("仅应用声音", timeout=12000)
            print(f"PASS first connection after {monotonic()-connecting:.2f}s", flush=True)
            window_close(proc)
            expect(page.get_by_role("button", name="继续使用")).to_be_visible()
            page.get_by_role("button", name="继续使用").click()
            button.click()
            expect(heading).to_have_text("等待开始")
            assert app.get_attribute("data-selected").startswith(f"{child.pid}-") and child.poll() is None
            button.click()
            expect(button).to_have_text("停止检测")
            expect(mic).to_have_attribute("aria-checked", "false")
            window_close(proc)
            page.get_by_role("button", name="停止并退出").click()
        finally:
            child.terminate()
            child.wait(timeout=5)
    else:
        window_close(proc)
    assert proc.wait(timeout=8) == 0
    assert not errors, errors


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--exe", type=Path, default=ROOT / "target/release/samehear.exe")
    parser.add_argument("--check", type=Path, default=ROOT / "target/release/samehear-check.exe")
    parser.add_argument("--loopback", action="store_true")
    parser.add_argument("--existing-cable", action="store_true",
                        help="Read-only check that a previously installed pair hides the setup button")
    parser.add_argument("--shortcut", action="store_true",
                        help="Exercise Windows registration and the app's own message loop (requires psutil)")
    parser.add_argument("--cable-test", action="store_true",
                        help="Send synthetic tones through one idle VB-CABLE (no real microphone)")
    parser.add_argument("--continuity", action="store_true",
                        help="With --cable-test, also check the 30 s UI and report any actual gaps")
    opts = parser.parse_args()
    if opts.continuity and not opts.cable_test:
        parser.error("--continuity requires --cable-test")
    SHOTS.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="samehear-", ignore_cleanup_errors=True) as tmp:
        env = os.environ.copy()
        env["WEBVIEW2_USER_DATA_FOLDER"] = tmp
        env["WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS"] = (
            "--remote-debugging-address=127.0.0.1 --remote-debugging-port=0"
        )
        proc = subprocess.Popen([str(opts.exe.resolve())], env=env, cwd=tmp)
        try:
            port = wait_port(Path(tmp), proc)
            with sync_playwright() as pw:
                browser = pw.chromium.connect_over_cdp(port)
                pages = browser.contexts[0].pages
                assert len(pages) == 1
                page = pages[0]
                try:
                    smoke(page, proc, opts)
                except Exception:
                    if not page.is_closed():
                        page.screenshot(path=SHOTS / "failure.png")
                    raise
            print("PASS desktop controls, levels, self-test, shutdown", flush=True)
        finally:
            if proc.poll() is None:
                proc.terminate()
                proc.wait(timeout=5)


if __name__ == "__main__":
    main()

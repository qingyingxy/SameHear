"""Check optional VB-CABLE onboarding with fake IPC. Never opens an installer."""
from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets

SCRIPT = FAKE + """
const bridge = window.__TAURI_INTERNALS__
const original = bridge.invoke
const pair = inventory.cables[0]
window.installs = 0
window.opens = 0
window.setSupport = kind => {
  inventory.cableSupport = kind
  inventory.cables = kind === 'available' ? [pair] : []
}
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = {unregisterListener() {}}
bridge.unregisterCallback = () => {}
bridge.invoke = async (cmd, payload) => {
  if (cmd === 'scan' && window.scanFailed) throw Error('设备查询失败')
  if (cmd === 'plugin:event|listen' && payload.event === 'cable-progress') {
    window.progress = step => handlers[payload.handler - 1]({payload: step})
    if (window.delayListener) await new Promise(ok => window.resumeListener = ok)
    return 12
  }
  if (cmd === 'plugin:event|unlisten') return
  if (cmd === 'open_sound_settings') { opens++; return }
  if (cmd === 'cancel_cable') {
    if (window.startingWorker || !window.failInstall) return false
    window.failInstall('已取消安装。')
    return true
  }
  if (cmd === 'install_cable') {
    if (!payload.confirmed || Object.keys(payload).length !== 1 || inventory.cableSupport !== 'missing') throw Error('Unexpected attempt')
    installs++
    if (window.startingWorker) await new Promise(ok => window.startWorker = ok)
    return new Promise((ok,fail)=>{
      window.failInstall = fail
      window.finishInstall = kind => {setSupport(kind);ok(kind)}
      window.progress('check')
      window.progress('download')
    })
  }
  return original(cmd, payload)
}
"""


def main():
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(viewport={"width": 358, "height": 505}, permissions=[])
        page.set_default_timeout(5000)
        errors = []
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.route("**/*", assets)
        page.add_init_script(SCRIPT)
        page.goto("https://samehear.test/")
        dlg = page.locator("dialog")
        button = lambda label: dlg.get_by_role("button", name=label, exact=True)
        install = button("下载并安装 VB-CABLE")
        refresh = button("重新检查设备")

        def shot(name):
            assert dlg.evaluate("el => el.scrollWidth <= el.clientWidth")
            page.screenshot(path=SHOTS / ("cable-" + name + ".png"), animations="disabled")

        expect(page.locator(".bottom .primary")).to_be_enabled()
        page.locator(".foot").click()
        expect(dlg).to_contain_text("模拟通话输入")
        expect(install).to_have_count(0)
        expect(button("切到通话分享")).to_be_in_viewport(ratio=1)
        shot("ready")
        dlg.locator("details summary").click()
        expect(dlg.locator("details p")).to_be_visible()
        expect(dlg.locator("details p")).to_contain_text("模拟虚拟声卡")
        dlg.locator("details summary").click()
        for support, note in [("unknown", "暂时无法确认"), ("incomplete", "避免重复安装")]:
            page.evaluate("setSupport", support)
            refresh.click()
            expect(dlg).to_contain_text(note)
            expect(install).to_have_count(0)
        shot("partial")
        button("打开 Windows 声音设置").click()
        assert page.evaluate("opens===1 && installs===0")
        page.evaluate("setSupport('missing')")
        refresh.click()
        expect(install).to_be_enabled()
        expect(dlg).to_contain_text("管理员")
        expect(dlg).to_contain_text("默认设备")
        expect(dlg).to_contain_text("Remove Driver")
        expect(install).to_be_in_viewport(ratio=1)
        shot("missing")
        page.evaluate("window.scanFailed=true")
        refresh.click()
        expect(dlg).to_contain_text("设备查询失败")
        expect(install).to_have_count(0)
        page.evaluate("window.scanFailed=false")
        refresh.click()
        expect(install).to_be_enabled()
        button("先在本机试用").click()
        expect(dlg).to_be_hidden()
        assert page.evaluate("installs") == 0
        page.locator(".foot").click()
        page.evaluate("window.delayListener=true")
        install.click()
        button("取消下载").click()
        page.evaluate("window.delayListener=false; window.resumeListener()")
        expect(dlg).to_contain_text("已取消")
        assert page.evaluate("installs") == 0
        page.evaluate("window.startingWorker=true")
        install.click()
        page.wait_for_function("typeof window.startWorker==='function'")
        button("取消下载").click()
        page.evaluate("window.startingWorker=false; window.startWorker()")
        expect(dlg).to_contain_text("已取消")
        assert page.evaluate("installs") == 1
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        expect(install).to_have_count(0)
        button("取消下载").click()
        expect(dlg).to_contain_text("已取消")
        expect(install).to_be_enabled()
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        page.evaluate("window.progress('verify')")
        expect(dlg).to_contain_text("核验")
        page.keyboard.press("Escape")
        expect(dlg).to_contain_text("已取消")
        assert page.evaluate("installs") == 3
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        page.evaluate("window.failInstall('官网安装包与已核验的版本不一致，已停止安装。')")
        expect(dlg.locator('[role=alert]')).to_contain_text("版本不一致")
        expect(install).to_be_enabled()
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        page.evaluate("window.progress('installer')")
        expect(dlg).to_contain_text("Install Driver")
        expect(button("取消下载")).to_have_count(0)
        shot("confirmation")
        page.keyboard.press("Escape")
        expect(dlg).to_be_visible()
        page.evaluate("window.finishInstall('missing')")
        expect(dlg).to_contain_text("暂未发现新设备")
        expect(install).to_have_count(0)
        refresh.click()
        expect(install).to_be_enabled()
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        page.evaluate("window.finishInstall('incomplete')")
        expect(dlg).to_contain_text("重启电脑")
        expect(install).to_have_count(0)
        assert page.evaluate("installs") == 6
        page.evaluate("setSupport('available')")
        refresh.click()
        expect(dlg).to_contain_text("模拟通话输入")
        expect(dlg).not_to_contain_text("重启电脑")
        expect(install).to_have_count(0)
        button("切到通话分享").click()
        expect(dlg).to_be_hidden()
        assert page.evaluate("!stateSnapshot().mic && !stateSnapshot().app && !stateSnapshot().call")

        page.reload()
        expect(page.locator(".bottom .primary")).to_be_enabled()
        page.evaluate("setSupport('missing')")
        page.locator("header [aria-label='设备与通话设置']").click()
        refresh_settings = button("重新检测")
        refresh_settings.click()
        button("配置通话分享").click()
        install.click()
        expect(dlg).to_contain_text("正在从 VB-Audio 下载")
        page.evaluate("devices.warning='Windows 默认输入是虚拟线，请恢复原设备。'; finishInstall('available')")
        expect(dlg).to_contain_text("通话组件已就绪")
        expect(dlg).to_contain_text("默认输入是虚拟线")
        expect(button("打开 Windows 声音设置")).to_be_visible()
        expect(button("切到通话分享")).to_be_enabled()
        shot("defaults")
        page.evaluate("devices.warning=null;setSupport('incomplete')")
        refresh.click()
        expect(dlg).not_to_contain_text("通话组件已就绪")
        expect(install).to_have_count(0)
        page.evaluate("""
          setSupport('available')
          devices.microphones[0].name = '麦克风 (Realtek(R) Audio)'
          devices.playback[0].name = '耳机 (Realtek(R) Audio)'
          devices.cables[0].name = 'CABLE Input (VB-Audio Virtual Cable)'
          devices.cables[0].microphone = 'CABLE Output (VB-Audio Virtual Cable)'
        """)
        refresh.click()
        expect(dlg.locator(".route-summary")).to_contain_text("CABLE Output")
        expect(dlg.locator(".route-summary")).not_to_contain_text("CABLE Input")
        expect(button("切到通话分享")).to_be_in_viewport(ratio=1)
        shot("standard")
        assert not page.evaluate("actions.some(a => ['mic','share','standby','checkMic'].includes(a.type))")
        assert not errors, errors
        print("PASS simulated optional install, failures, cancellation, duplicate prevention, restart, default-device warning and no automatic audio")
        browser.close()


if __name__ == "__main__":
    main()

"""First-run cable hints. Device states and all native commands are simulated."""
from playwright.sync_api import expect, sync_playwright
from cable_setup_ui import SCRIPT
from route_ui import SHOTS, assets

BOOT = SCRIPT + """
devices.apps[0].name='网易云音乐'
devices.microphones[0].name='麦克风 (Realtek(R) Audio)'
devices.playback[0].name='耳机 (Realtek(R) Audio)'
pair.name='CABLE Input (VB-Audio Virtual Cable)'
pair.microphone='CABLE Output (VB-Audio Virtual Cable)'
window.modalOpens = 0
const show = HTMLDialogElement.prototype.showModal
HTMLDialogElement.prototype.showModal = function() { modalOpens++; return show.call(this) }
const mock = bridge.invoke
window.scans=0
window.holdScan=false
bridge.invoke=async (cmd,payload)=>{
  if (cmd==='scan') {
    scans++
    if (window.holdScan) await new Promise(resolve=>window.finishScan=resolve)
  }
  return mock(cmd,payload)
}
const kind=location.search.slice(1)
if(kind==='checking') window.holdScan=true
window.scanFailed=kind==='failed'
setSupport(kind==='checking'?'missing':kind)
"""


def main():
    SHOTS.mkdir(parents=True,exist_ok=True)
    with sync_playwright() as pw:
        browser=pw.chromium.launch(channel="msedge",headless=True)
        page=browser.new_page(viewport={"width":448,"height":662},permissions=[])
        page.set_default_timeout(5000)
        errors=[]
        page.on("pageerror",lambda e:errors.append(str(e)))
        page.on("dialog",lambda d:(errors.append(d.type),d.dismiss()))
        page.on("popup",lambda p:errors.append(p.url))
        page.route("**/*",assets)
        page.add_init_script(BOOT)
        hint=page.locator(".monitor .setup-hint")
        primary=page.locator(".bottom .primary")
        dialog=page.locator("dialog")
        btn=lambda name:page.get_by_role("button",name=name,exact=True)
        fresh=lambda state:page.goto("https://samehear.test/?"+state)

        def check(kind, text):
            expect(hint).to_have_class("setup-hint "+kind)
            expect(hint).to_contain_text(text)
            expect(hint).to_be_in_viewport(ratio=1)
            expect(dialog).to_be_hidden()
            expect(page.locator("[role=alert]")).to_have_count(0)
            assert page.evaluate("!modalOpens && !installs && !opens && !stateSnapshot().mic && !stateSnapshot().cable")
            assert not page.evaluate("actions.some(a=>['mic','share','standby','checkMic','audition'].includes(a.type))")
            assert page.evaluate("document.documentElement.scrollWidth <= innerWidth && document.documentElement.scrollHeight <= innerHeight")
            assert hint.evaluate("p=>p.offsetHeight <= Math.ceil(parseFloat(getComputedStyle(p).lineHeight))+1")
            assert not errors,errors

        fresh("checking")
        check("checking","正在检查")
        expect(primary).to_be_disabled()
        page.evaluate("window.holdScan=false; finishScan()")
        check("missing","未检测到 VB-CABLE")
        for state,kind,note in [
            ("missing","missing","下方配置"),("incomplete","incomplete","检查输入和输出"),
            ("unknown","unknown","无法确认"),("failed","unknown","无法确认"),("available","ready","已找到虚拟麦克风")
        ]:
            fresh(state)
            expect(primary).to_be_enabled()
            expect(primary).to_have_text("配置通话分享")
            check(kind,note)
            for width,height in [(448,662),(358,505)]:
                page.set_viewport_size({"width":width,"height":height})
                check(kind,note)
                expect(btn("先在本机试用")).to_be_in_viewport(ratio=1)
                if state!="failed":
                    page.screenshot(path=SHOTS/f"b6-{kind}-{width}.png",animations="disabled")
            page.set_viewport_size({"width":448,"height":662})
        fresh("missing")
        check("missing","未检测到 VB-CABLE")
        page.locator("#application").focus()
        original=page.locator("#application").get_attribute("data-selected")
        assert original
        for state,kind,note in [
            ("incomplete","incomplete","尚未就绪"),("available","ready","已找到虚拟麦克风"),
            ("failed","unknown","无法确认"),("missing","missing","未检测到")
        ]:
            page.evaluate("""s=>{window.scanFailed=s==='failed'; setSupport(s);
                window.dispatchEvent(new Event('focus'))}""",state)
            check(kind,note)
            expect(page.locator("#application")).to_be_focused()
            expect(page.locator("#application")).to_have_attribute("data-selected",original)
        btn("先在本机试用").click()
        expect(hint).to_have_count(0)
        page.reload()
        expect(page.locator(".monitor p")).to_contain_text("仅在本机")
        expect(hint).to_have_count(0)
        assert page.evaluate("!modalOpens && !installs && !opens && localStorage.getItem('samehear.cable')==='preview'")
        btn("设备与通话设置").click()
        expect(dialog).to_contain_text("未检测到 VB-CABLE")
        page.evaluate("setSupport('incomplete')")
        btn("重新检测").click()
        expect(dialog).to_contain_text("无需重复安装")
        dialog.get_by_role("button",name="配置通话分享",exact=True).click()
        expect(dialog).to_contain_text("避免重复安装")
        expect(btn("下载并安装 VB-CABLE")).to_have_count(0)
        assert page.evaluate("!opens && !installs")
        assert not errors, errors
        browser.close()
        print("PASS first-run hints, check in progress, missing, incomplete, unknown, failed, paired, focus recheck, compact layout, saved local-only choice, no popup or automatic actions")


if __name__ == "__main__":
    main()

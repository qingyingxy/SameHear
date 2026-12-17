"""Manual call transitions in the production renderer. Uses synthetic IPC only."""
from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets
from player_ui import EXAMPLE
from meter_ui import FIXTURE


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(viewport={"width": 432, "height": 568}, permissions=[])
        page.set_default_timeout(5000)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.route("**/*", assets)
        page.add_init_script(FAKE + EXAMPLE + FIXTURE)
        page.goto("https://samehear.test/")
        primary = page.locator(".bottom .primary")
        mic = page.get_by_role("switch", name="我的麦克风")
        stop = page.locator(".routes .end-all")
        mode = page.locator(".mode")
        hint = page.locator(".notices")
        source = page.locator("#application")
        dlg = page.locator("dialog")
        music, voice = page.locator("#music"), page.locator("#voice")

        def shot(name):
            page.mouse.move(0, 0)
            page.evaluate("document.activeElement.blur()")
            page.screenshot(path=SHOTS / f"b11-{name}.png", animations="disabled")

        def status(label, tone="ready"):
            expect(mode).to_have_text(label)
            expect(page.locator(".mode." + tone)).to_have_count(1)
            color = {"ready": "24, 119, 82", "neutral": "146, 158, 158", "alert": "239, 115, 65"}[tone]
            assert mode.locator("i").evaluate("n=>getComputedStyle(n).backgroundColor") == "rgb(" + color + ")"
            expect(dlg).to_be_hidden()
            assert page.evaluate("""() => {
              const bounds = q => document.querySelector(q).getBoundingClientRect()
              const b = document.querySelector('.bottom .primary')
              return document.documentElement.scrollWidth <= innerWidth &&
                document.documentElement.scrollHeight <= innerHeight &&
                b.scrollWidth <= b.clientWidth && b.scrollHeight <= b.clientHeight &&
                bounds('.source-choice').right <= bounds('.mode').left &&
                bounds('.mode').right < innerWidth && bounds('.voice-key').right < bounds('.primary').left
            }"""), label

        def suspended():
            expect(mic).to_have_attribute("aria-checked", "false")
            for node in (voice, mic, source):
                expect(node).to_be_disabled()
            expect(page.locator(".controls .silent")).to_have_count(2)
            expect(page.locator(".swap-source, .refresh, .bottom kbd")).to_have_count(0)
            expect(stop).to_be_enabled()
            assert not page.evaluate("stateSnapshot().mic")

        def hold_button():
            box = primary.bounding_box()
            page.mouse.move(box["x"] + box["width"]/2, box["y"] + box["height"]/2)
            page.mouse.down()

        expect(primary).to_have_text("开始分享")
        primary.click()
        page.evaluate("sample(.22,0)")
        status("仅分享音乐 · 微信")
        expect(primary).to_have_text("停止分享")
        mic.click()
        page.evaluate("sample(.31,.12)")
        status("正在分享 · 微信")
        expect(primary).to_have_text("停止分享音乐")
        page.wait_for_function("[...document.querySelectorAll('[role=meter]')].every(m=>Number(m.ariaValueNow)>0)")
        shot("duet")
        page.evaluate("sample(0,0)")
        music.fill("0")
        status("仅发送人声 · 微信")
        voice.fill("0")
        status("当前静音 · 微信", "neutral")
        expect(hint).to_contain_text("仍在采集")
        expect(mic).to_have_attribute("aria-checked","true")
        expect(primary).to_have_text("停止分享音乐")
        expect(page.locator(".signal .cord")).to_have_attribute("d", "M178 149h52")
        shot("muted")
        music.fill("40")
        status("仅分享音乐 · 微信")
        voice.fill("78")
        page.evaluate("sample(.26,.12)")
        status("正在分享 · 微信")
        # A click begun as Stop cannot be completed as consent to resume.
        hold_button()
        page.evaluate("pauseFor('recognized','QQ',81)")
        status("接入已变化", "alert")
        page.mouse.up()
        suspended()
        expect(primary).to_have_text("恢复并开麦")
        expect(hint).to_contain_text("QQ 已接入")
        shot("changed")
        # The same applies to a second recipient change during consent.
        hold_button()
        page.evaluate("pauseFor('recognized','Discord',82)")
        expect(hint).to_contain_text("Discord 已接入")
        page.mouse.up()
        assert not page.evaluate("actions.some(a=>a.type==='resumeManual')")
        suspended()
        primary.click()
        status("正在分享 · Discord")
        assert page.evaluate("actions.at(-1)") == {"type":"resumeManual", "ticket":82}
        expect(mic).to_have_attribute("aria-checked","true")
        primary.click()
        status("仅发送人声 · Discord")
        assert page.evaluate("actions.at(-1)") == {"type":"unshare"}
        expect(mic).to_have_attribute("aria-checked","true")
        expect(primary).to_have_text("开始分享")
        shot("voice")
        # A previously enabled mic is released in the tray and cannot wake itself.
        page.get_by_role("button",name="收起到托盘").click()
        expect(page.locator("main")).to_have_attribute("data-presented","false")
        page.evaluate("pauseFor('left','Discord')")
        page.evaluate("setPresented(true)")
        status("Discord已离开", "alert")
        suspended()
        expect(primary).to_be_disabled()
        expect(primary).to_have_text("等待接入")
        shot("left")
        page.evaluate("pauseFor('multiple')")
        status("接入已变化", "alert")
        suspended()
        expect(primary).to_be_disabled()
        expect(hint).to_contain_text("只保留一个")
        page.evaluate("pauseFor('recognized','微信',83)")
        expect(primary).to_have_text("恢复麦克风")
        suspended()
        primary.click()
        status("仅发送人声 · 微信")
        stop.click()
        expect(mic).to_have_attribute("aria-checked","false")
        expect(stop).to_have_count(0)
        print("PASS gain/voice status, manual client change, stale pointer, tray, private mic and explicit resume")

        # Pausing a share while editing closes the old editor, and one cannot
        # issue a delayed edit against the new recipient.
        primary.click()
        page.locator(".swap-source").click()
        expect(dlg).to_be_visible()
        page.evaluate("pauseFor('unknown',null,84)")
        status("接入已变化", "alert")
        expect(hint).to_contain_text("未识别")
        suspended()
        expect(primary).to_have_text("恢复分享")
        primary.click()
        status("仅分享音乐","alert")
        expect(mic).to_have_attribute("aria-checked","false")
        page.evaluate("patchState({app:{id:'group',name:'多应用'}, members:devices.apps.slice(0,2), tracks:[{muted:true,volume:50},{muted:false,volume:0}]}); window.lineInfo={kind:'recognized',client:'微信'}")
        status("当前静音 · 微信","neutral")
        expect(hint).to_contain_text("所有应用已静音")
        page.evaluate("sample(.5,0)")
        expect(page.locator(".controls .silent")).to_have_count(2)
        expect(page.locator(".signal .cord")).to_have_attribute("d", "M178 149h52")
        mic.click()
        status("仅发送人声 · 微信")
        stop.click()
        expect(stop).to_have_count(0)
        # The longest action and client name must fit with the shortcut on.
        page.evaluate("localStorage.setItem('samehear.shortcut','true')")
        page.reload()
        expect(primary.locator("kbd")).to_be_visible()
        mic.click()
        primary.click()
        page.evaluate("patchState({app:null,device:devices.playback[0]});window.lineInfo={kind:'recognized',client:'Discord'}")
        expect(primary).to_contain_text("停止分享系统声音")
        expect(primary).to_have_attribute("aria-keyshortcuts","Control+Shift+F8")
        for w,h in [(536,620),(432,568),(400,568),(358,505)]:
            page.set_viewport_size({"width":w,"height":h})
            status("正在分享 · Discord")
            if w == 358:
                shot("compact")
        page.evaluate("pauseFor('recognized','QQ',85)")
        status("接入已变化","alert")
        suspended()
        expect(hint).to_contain_text("系统声音")
        page.wait_for_function("!quickTarget")
        shot("compact-paused")
        # Reject a stale IPC action even when the UI has not seen a newer event.
        primary.evaluate("b=>{pauseFor('recognized','微信',86);b.click()}")
        expect(hint).to_contain_text("微信 已接入")
        expect(page.locator("main>.error")).to_contain_text("请重新确认")
        suspended()
        stop.click()
        expect(mic).to_have_attribute("aria-checked","false")
        expect(stop).to_have_count(0)
        assert not page.evaluate("stateSnapshot().manualPause")
        assert not errors, errors
        print("PASS editor invalidation, group mutes, unknown receiver, compact system share, stale confirmation and All Stop")
        browser.close()


if __name__ == "__main__":
    main()

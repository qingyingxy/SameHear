"""Verify the radio layout and the source picker without a native device."""
from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets
from player_ui import EXAMPLE
from source_menu import choose_source

RADIO = """
devices.apps=[app,{...app,id:'qq',pid:102,name:'QQ 音乐',active:false},
              {...app,id:'spotify',pid:103,name:'Spotify',active:false},browser]
devices.apps[3].name = 'Microsoft Edge'
localStorage.setItem('samehear.cable','pair')
"""

def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(viewport={"width":432,"height":568}, permissions=[])
        page.set_default_timeout(4000)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.route("**/*", assets)
        page.add_init_script(FAKE + EXAMPLE + RADIO)
        page.goto("https://samehear.test/")
        source = page.locator("#application")
        menu = page.locator("#app-options")
        primary = page.locator(".bottom .primary")
        mic = page.get_by_role("switch",name="我的麦克风")
        def shot(name):
            page.screenshot(path=SHOTS/f"b8-duo-{name}.png",animations="disabled")
            assert page.evaluate("""() => document.documentElement.scrollWidth<=innerWidth+1 &&
                document.documentElement.scrollHeight<=innerHeight+1"""), name

        def current(choice):
            item = menu.locator('[data-current=true]')
            expect(item).to_have_attribute("data-id", choice)
            expect(item).to_be_in_viewport(ratio=.98)
            assert source.get_attribute("aria-activedescendant") == item.get_attribute("id")

        def no_audio():
            assert not page.evaluate("""actions.some(a => ['mic', 'standby', 'share', 'shareMix',
                'shareGroup', 'shareDevice', 'callShare', 'switchSource'].includes(a.type))""")
            expect(mic).to_have_attribute("aria-checked","false")

        expect(primary).to_have_text("开始分享")
        expect(page.locator(".monitor .ready")).to_have_text("微信已接入")
        expect(source).to_have_attribute("data-selected","music")
        for w,h,name in [(432,568,"home"),(448,662,"tall"),(416,552,"small"),(358,505,"compact")]:
            page.set_viewport_size({"width":w,"height":h})
            page.mouse.move(0,0)
            shot(name)
            source.click()
            expect(menu).to_be_visible()
            expect(menu).to_be_in_viewport(ratio=.99)
            expect(menu.locator("[data-id=playback]")).to_be_in_viewport(ratio=.99)
            expect(menu.locator("[data-id=group]")).to_be_in_viewport(ratio=.99)
            assert menu.bounding_box()["y"] > source.bounding_box()["y"] + source.bounding_box()["height"]
            assert menu.evaluate("e=>e.scrollWidth<=e.clientWidth")
            shot(name+"-menu")
            source.press("Escape")
            expect(menu).to_have_count(0)
        source.press("ArrowDown")
        current("music")
        source.press("ArrowDown")
        current("qq")
        source.press("Escape")
        expect(source).to_be_focused()
        expect(source).to_have_attribute("data-selected","music")
        source.press("Space")
        source.press("s")
        current("spotify")
        source.press("Enter")
        expect(source).to_have_attribute("data-selected","spotify")
        source.press("End")
        current("playback")
        source.press("ArrowLeft")
        current("group")
        source.press("ArrowRight")
        current("playback")
        source.press("Tab")
        expect(menu).to_have_count(0)
        expect(source).to_have_attribute("data-selected","spotify")
        source.click()
        page.mouse.click(80,135)
        expect(menu).to_have_count(0)
        source.click()
        page.evaluate("setPresented(false)")
        expect(menu).to_have_count(0)
        page.evaluate("setPresented(true)")
        expect(page.locator(".shell")).to_have_attribute("data-presented","true")
        choose_source(source,"playback")
        no_audio()
        primary.click()
        expect(page.locator("#playback")).to_be_visible()
        expect(page.locator("dialog .primary")).to_be_disabled()
        page.keyboard.press("Escape")
        expect(page.locator("dialog")).to_be_hidden()
        no_audio()

        # Scrolling reaches the last duplicate, even next to the fixed bottom row.
        page.evaluate("""() => {
            window.original=[...devices.apps]
            for (let i=0;i<22;i++) devices.apps.push({...devices.apps[0],
                id:'extra-'+i, pid:9000+i, name:'另一个播放器'.repeat(10)})
        }""")
        page.get_by_role("button",name="刷新",exact=True).click()
        assert page.evaluate("devices.apps.length") == 26
        source.press("End")
        expect(menu.locator("[role=option]")).to_have_count(28)
        current("playback")
        source.press("ArrowUp")
        current("group")
        source.press("ArrowUp")
        current("extra-21")
        expect(menu.locator("[data-id=extra-21]")).to_contain_text("PID 9021")
        assert menu.locator(".pick-apps").evaluate("e=>e.scrollTop>0 && e.scrollWidth<=e.clientWidth")
        shot("long")
        source.press("Enter")
        expect(source).to_have_attribute("title","另一个播放器"*10+" (9021)")
        source.click()
        current("extra-21")
        source.press("Home")
        current("music")
        page.set_viewport_size({"width":432,"height":568})
        expect(menu.locator("[data-id=group]")).to_be_in_viewport(ratio=.99)
        source.press("Enter")
        page.evaluate("devices.apps=window.original")
        page.get_by_role("button",name="刷新",exact=True).click()
        choose_source(source,"browser")
        expect(page.locator(".monitor .warning")).to_contain_text("其他标签页")
        choose_source(source,"music")
        no_audio()
        expect(page.locator(".signal .cord")).to_have_attribute("d","M178 149h52")
        original_y = primary.bounding_box()["y"]
        primary.click()
        expect(primary).to_have_text("停止分享")
        mic.click()
        page.evaluate("""() => {
            window.lineInfo={kind:'recognized',client:'微信'}
            patchState({levels:{app:.5,mic:.08,mix:.51,limited:false}})
        }""")
        expect(page.locator(".mode")).to_contain_text("微信")
        page.wait_for_timeout(1800)
        expect(page.locator(".mode")).to_have_text("正在分享 · 微信")
        expect(source).to_be_disabled()
        assert abs(primary.bounding_box()["y"] - original_y) <= 1
        page.mouse.move(0,0)
        shot("active")
        page.set_viewport_size({"width":358,"height":505})
        shot("compact-live")
        page.evaluate("patchState({levels:{app:0,mic:0,mix:0,limited:false}})")
        page.wait_for_function("!(/l2 -?[1-9]/.test(document.querySelector('.signal .cord').getAttribute('d')))")
        expect(page.locator(".live-notice")).to_contain_text("暂时没有应用声")
        page.get_by_role("button",name="全部停止",exact=True).click()
        expect(page.locator(".signal .cord")).to_have_attribute("d","M178 149h52")
        expect(mic).to_have_attribute("aria-checked","false")
        assert not errors,errors
        print("PASS radio picker, keyboard, focus, 26 apps, duplicate PIDs, fixed actions, device consent, silence and stop")
        browser.close()

if __name__ == '__main__':
    main()

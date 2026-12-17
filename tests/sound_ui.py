"""Per-client choices and local-only auditions. All IPC and devices simulated."""
from playwright.sync_api import sync_playwright, expect
from route_ui import FAKE, SHOTS, assets
from player_ui import EXAMPLE
from audition_ui import MOCK


def main():
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel='msedge', headless=True)
        page = browser.new_page(viewport={'width':448,'height':662},permissions=[])
        page.set_default_timeout(5000)
        errors = []
        page.on("pageerror",lambda e:errors.append(str(e)))
        page.route('**/*',assets)
        page.add_init_script(FAKE+EXAMPLE+MOCK)
        page.goto('https://samehear.test/')
        dialog = page.locator('dialog')
        def btn(name):
            return page.get_by_role('button',name=name,exact=True)
        def checked(name):
            expect(btn(name)).to_have_attribute('aria-pressed','true')
        def preferences():
            btn("设备与通话设置").click()
            btn("偏好").click()
        def shot(name):
            page.mouse.move(2,2)
            page.screenshot(path=SHOTS / f'b5-{name}.png',animations="disabled")
            size = dialog.evaluate('d=>[d.scrollWidth-d.clientWidth,d.scrollHeight-d.clientHeight]')
            assert max(size)<=1,(name,size)
        btn('配置通话分享').click()
        btn('切到通话分享').click()
        expect(page.locator('.route-hint')).to_contain_text('微信')
        preferences()
        shot('preferences')
        btn('按软件调整').click()
        checked("微信")
        checked("轻声增强")
        shot('modes')
        btn("原声").click()
        checked('原声')
        for name in ['QQ','Discord','Oopz']:
            btn(name).click()
            checked('防抵消')
        btn('轻声增强').click()
        checked('轻声增强')
        assert page.evaluate("JSON.parse(localStorage.getItem('samehear.musicPreferences'))")=={'wechat':'original','oopz':'lift'}
        page.set_viewport_size({'width':358,'height':505})
        shot('compact')
        btn('本机试听').click()
        expect(dialog).to_contain_text("Oopz · 轻声增强")
        expect(page.get_by_role('switch',name='本次加入麦克风')).to_have_attribute("aria-checked","false")
        btn('采集 5 秒').click()
        assert page.evaluate("actions.at(-1).previewClient==='oopz'&&!actions.at(-1).mic&&!stateSnapshot().cable")
        btn('停止试听').click()
        btn('返回').click()
        checked('Oopz')
        checked('轻声增强')
        btn('返回').click()
        page.get_by_role('switch',name='自动平衡分享音量').click()
        btn('按软件调整').click()
        btn('Oopz').click()
        expect(dialog).to_contain_text('避免重复增强')
        btn('本机试听').click()
        expect(dialog).to_contain_text("Oopz · 防抵消")
        page.keyboard.press("Escape")
        checked('Oopz')
        btn('返回').click()
        page.get_by_role('switch',name='自动平衡分享音量').click()
        page.get_by_role('switch',name='通话音乐优化').click()
        expect(btn('按软件调整')).to_have_count(0)
        page.get_by_role('switch',name='通话音乐优化').click()
        btn('完成').click()
        page.reload()
        expect(page.locator('.route-hint')).to_contain_text("微信")
        assert page.evaluate("actions.find(a=>a.type==='musicPreferences').preferences")=={'wechat':'original','oopz':'lift'}
        page.set_viewport_size({'width':448,'height':662})
        btn('开始分享').click()
        page.evaluate("window.lineInfo={kind:'recognized',client:'Discord'}; patchState({musicClient:'discord',musicMode:'protect'})")
        preferences()
        expect(dialog).to_contain_text('Discord · 防抵消')
        btn('按软件调整').click()
        checked('Discord')
        btn('轻声增强').click()
        checked('轻声增强')
        expect(btn('本机试听')).to_be_disabled()
        shot('sharing')
        page.evaluate("patchState({musicClient:'wechat',musicMode:'original'})")
        btn('返回').click()
        expect(dialog).to_contain_text('微信 · 原声')
        btn('完成').click()
        btn('停止分享').click()
        preferences()
        btn('恢复默认设置').click()
        btn('确认恢复').click()
        btn('完成').click()
        assert not page.evaluate("localStorage.getItem('samehear.musicPreferences')")
        assert page.evaluate("actions.filter(a=>a.type==='musicPreferences').at(-1).preferences")=={}
        assert not page.evaluate("actions.some(a=>a.type==='mic'||a.type==='standby')")
        assert not errors,errors
        print('PASS profile persistence, master switch, balance exclusion, preview scope, live changes and reset')
        browser.close()


if __name__=='__main__':
    main()

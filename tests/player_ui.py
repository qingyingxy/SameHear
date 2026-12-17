"""Player layout, native visibility and safe onboarding with simulated IPC only."""
from source_menu import choose_source
from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets

EXAMPLE = """
devices.apps[0].name = '网易云音乐'
devices.microphones[0].name = '麦克风 (Realtek(R) Audio)'
devices.cables[0].name = 'CABLE Input (VB-Audio Virtual Cable)'
devices.cables[0].microphone = 'CABLE Output (VB-Audio Virtual Cable)'
devices.playback[0].name = '耳机 (Realtek(R) Audio)'
window.beforeInfo={kind:'recognized',client:'微信'}
"""

def main():
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(viewport={"width":448,"height":662},permissions=[])
        page.set_default_timeout(4800)
        errors=[]
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.route("**/*", assets)
        page.add_init_script(FAKE + EXAMPLE)
        page.goto("https://samehear.test/")
        btn=lambda n: page.get_by_role("button",name=n,exact=True)
        primary=page.locator(".bottom .primary")
        heading=page.locator("h1")
        dlg=page.locator("dialog")
        ready=page.locator(".shell")
        mic=page.get_by_role("switch",name="我的麦克风")

        def shot(name):
            page.screenshot(path=SHOTS/f"player-{name}.png",animations="disabled")
            size=page.evaluate("""() => [document.documentElement.scrollWidth - innerWidth, document.documentElement.scrollHeight - innerHeight]""")
            assert max(size)<=1, (name,size)

        expect(primary).to_have_text("配置通话分享")
        expect(primary).to_be_enabled()
        shot("first")
        primary.click()
        expect(dlg.locator(".route-summary")).to_be_visible()
        shot("setup")
        btn("切到通话分享").click()
        expect(primary).to_have_text("开始分享")
        expect(page.locator(".monitor .ready")).to_contain_text("微信")
        shot("ready")
        page.reload()
        expect(primary).to_have_text("开始分享")
        expect(mic).to_have_attribute("aria-checked","false")
        assert not page.evaluate("actions.some(x=>['mic','share','standby'].includes(x.type))")
        btn("设备与通话设置").click()
        shot("settings")
        btn("偏好").click()
        shot("preferences")
        btn("测试").click()
        shot("tools")
        btn("完成").click()
        primary.click()
        expect(primary).to_have_text("停止分享")
        mic.click()
        expect(heading).to_have_text("应用声 + 麦克风")
        page.evaluate("""() => {
          window.lineInfo={kind:'recognized',client:'微信'}
          window.waveId=setInterval(()=>{
            const v=performance.now()/110
            const m=Math.pow((1+Math.sin(v))*.5,2) * .55 + .002
            patchState({levels:{app:m,mic:.08,mix:m,limited:false}})
          },65)
        }""")
        expect(page.locator('.mode')).to_contain_text("微信")
        page.wait_for_function(r"document.querySelector('.signal .cord')?.getAttribute('d').match(/l2 -?[1-9]\d*/g)?.length >= 8")
        page.emulate_media(reduced_motion="reduce")
        page.wait_for_timeout(300)
        assert page.locator('.signal').evaluate("svg=>!svg.getAnimations({subtree:true}).length")
        page.emulate_media(reduced_motion="no-preference")
        page.wait_for_timeout(3750)
        shot("active")
        page.set_viewport_size({"width":358,"height":505})
        shot("compact")
        btn("收起到托盘").click()
        expect(ready).to_have_attribute("data-presented","false")
        path=page.locator('.signal .cord')
        frozen=path.get_attribute("d")
        n=page.evaluate("readCount")
        page.wait_for_timeout(580)
        assert n==page.evaluate("readCount")
        assert path.get_attribute("d")==frozen
        page.evaluate("clearInterval(waveId);trayStop();setPresented(true)")
        expect(heading).to_have_text("等待开始")
        expect(primary).to_have_text("开始分享")
        expect(mic).to_have_attribute("aria-checked","false")
        expect(path).to_have_attribute("d","M178 149h52")

        # Compact layout with no audio sessions, long hardware, and browser warnings.
        page.evaluate("""() => {
          window.again=devices.apps[1]
          devices.microphones[0].name='Realtek USB Audio Device '.repeat(7)
          devices.cables[0].microphone='CABLE Output (VB-Audio Virtual Cable) '.repeat(4)
          window.beforeInfo={kind:'idle'}
          clearApps()
        }""")
        btn("刷新").click()
        expect(page.locator(".source-desc strong")).to_have_text("请先播放音乐")
        expect(page.locator(".route-hint")).to_contain_text("暂无接入")
        expect(page.locator(".route-hint")).to_contain_text("刷新来源")
        expect(primary).to_be_disabled()
        shot("empty")
        page.evaluate("""() => {
          again.active=true
          again.name='Microsoft Edge · '.repeat(12)
          devices.apps.push(again)
        }""")
        btn("刷新").click()
        source=page.locator("#application")
        choose_source(source, "browser")
        expect(source).to_have_attribute("title","Microsoft Edge · " * 12)
        expect(page.locator(".monitor .warning")).to_contain_text("其他标签页")
        primary.click()
        mic.click()
        expect(heading).to_have_text("应用声 + 麦克风")
        shot("browser")
        page.evaluate("pauseFor('left','Discord')")
        expect(page.locator(".monitor.unattended p")).to_contain_text("已暂停")
        shot("left")
        page.evaluate("patchState({error:'播放设备已断开，请检查耳机连接或改用其他播放设备。'})")
        expect(page.locator("main>.error")).to_be_visible()
        shot("warning")
        overflow=[]
        for height in (505,581,621,651,662,681):
            for width in (358,389,390,448):
                page.set_viewport_size({"width":width,"height":height})
                size=page.evaluate("[document.documentElement.scrollWidth-innerWidth,document.documentElement.scrollHeight-innerHeight]")
                if max(size)>1:
                    overflow.append((width,height,size))
        assert not overflow, overflow
        page.evaluate("window.lineInfo={kind:'recognized',client:'Discord'};patchState({error:null,manualPause:{ticket:79,withMic:true}})")
        expect(primary).to_have_text("恢复并开麦")
        primary.click()
        expect(mic).to_have_attribute("aria-checked","true")
        for _ in range(20):
            page.evaluate("setPresented(false)")
            expect(ready).to_have_attribute("data-presented","false")
            page.evaluate("setPresented(true)")
            expect(ready).to_have_attribute("data-presented","true")
        # One poller per visible window, even after repeated restoration.
        n=page.evaluate("readCount")
        page.wait_for_timeout(600)
        assert 1<=page.evaluate("readCount")-n<=10
        page.evaluate("""() => {
          devices.apps.splice(0,1,{...again,name:'重启的播放器',id:'new-pid',pid:145})
          patchState({app:null,error:'应用声音已停止。应用已关闭'})
        }""")
        expect(btn('重选来源')).to_be_visible()
        expect(source).to_have_attribute("data-selected", '')
        expect(mic).to_have_attribute("aria-checked","true")
        btn('重选来源').click()
        expect(page.locator('#replacement')).to_have_value('')
        page.locator('#replacement').select_option('new-pid')
        dlg.locator('button.primary').click()
        expect(source).to_have_attribute("data-selected", 'new-pid')
        expect(mic).to_have_attribute("aria-checked","true")
        btn("全部停止").click()
        expect(heading).to_have_text("等待开始")
        assert not errors,errors
        print("PASS first setup, saved selection, simulated mixed levels, compact warnings, hidden freeze, tray stop and 20 restore cycles.")
        browser.close()

if __name__=="__main__":
    main()

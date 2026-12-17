"""Compare the actual SVG transform across the same route changes as the desktop.
Uses only the local renderer and synthetic IPC. Never opens any audio device.
"""
import sys

from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets
from player_ui import EXAMPLE
from source_menu import choose_source


FIXTURE = """
localStorage.setItem('samehear.cable','pair')
devices.apps[1].name = 'Microsoft Edge'
devices.apps[1].active = true
window.beforeInfo = {kind:'idle'}
"""

def main():
    baseline = '--baseline' in sys.argv
    SHOTS.mkdir(parents=True,exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel='msedge', headless=True)
        page = browser.new_page(viewport={"width":432,"height":568}, permissions=[])
        page.set_default_timeout(4000)
        errors = []
        page.on('pageerror',lambda e:errors.append(str(e)))
        page.route("**/*",assets)
        page.add_init_script(FAKE + EXAMPLE + FIXTURE)
        page.goto("https://samehear.test/")
        source = page.locator('#application')
        primary = page.locator('.bottom .primary')
        mic = page.get_by_role("switch",name="我的麦克风")
        dialog = page.locator('dialog')
        def btn(name):
            return page.get_by_role('button', name=name, exact=True)

        def shot(name):
            page.mouse.move(1,1)
            page.screenshot(path=SHOTS/('b8-'+('before-' if baseline else '')+name+'.png'),animations='disabled')

        def shape():
            return page.evaluate("""() => {
                const m=document.querySelector('svg.signal').getScreenCTM()
                const box=s=>document.querySelector(s).getBoundingClientRect()
                return [m.a*408, m.d*198, m.e, m.f, box('.bottom .primary').y]
                    .map(x=>Math.round(x*100)/100)
            }""")

        def check_size(state):
            before = page.viewport_size
            for w,h in [(432,568),(358,505),(399,550),(400,551),(448,662),(580,568)]:
                page.set_viewport_size({'width':w,'height':h})
                size = shape()
                if not baseline:
                    assert size == original.setdefault((w,h),size),(w,h,state,size,original[(w,h)])
                    check_bounds(state)
                if (w,h)==(432,568):
                    print(state, size)
            page.set_viewport_size(before)

        def check_bounds(state):
            collisions = page.evaluate("""() => {
                const rect=s=>document.querySelector(s)?.getBoundingClientRect()
                const bottom=s=>rect(s)?.bottom ?? 0
                const top=s=>rect(s)?.top ?? innerHeight
                const errors=[]
                if(document.documentElement.scrollHeight>innerHeight+1 ||
                   document.documentElement.scrollWidth>innerWidth+1) errors.push('document')
                if (bottom('.wave') > top('.source-row')+1) errors.push('art')
                if (bottom('.source-row') > top('.controls')+1) errors.push('source')
                if (bottom('.monitor .warning') > Math.min(top('.controls'),top('main > .error'))+1) errors.push('warning')
                if (bottom('main > .error') > top('.controls')+1) errors.push('error')
                if (bottom('.bottom') > innerHeight+1) errors.push('footer')
                if ((rect('.routes .end-all')?.height ?? 0)>34) errors.push('stop')
                return errors
            }""")
            assert not collisions,(page.viewport_size,state,collisions)

        original={}
        expect(primary).to_have_text("开始分享")
        choose_source(source,"browser")
        expect(page.locator('.route-hint')).to_contain_text('暂无接入')
        page.locator('#music').fill('100')
        page.locator('#music').evaluate('node=>node.blur()')
        page.emulate_media(reduced_motion="no-preference")
        page.evaluate("""() => {
          window.blinks=0
          document.addEventListener('animationstart', e=>{
              if (e.target.matches('.wave .eyes')) ++window.blinks
          })
        }""")
        shot('edge')
        check_size('Edge idle')
        primary.click()
        expect(primary).to_have_text('停止分享')
        expect(page.locator('.mode')).to_contain_text("暂无接入")
        assert page.evaluate("blinks") == 0
        page.evaluate("patchState({levels:{app:.16,mic:0,mix:.16,limited:false}})")
        page.wait_for_timeout(1150)
        shot('edge-on')
        check_size('Edge sharing')
        if baseline:
            browser.close()
            return
        assert page.evaluate("blinks")==1
        page.evaluate("patchState({levels:{app:0,mic:0,mix:0,limited:false}})")
        page.wait_for_timeout(450)
        mic.click()
        expect(mic).to_have_attribute("aria-checked","true")
        check_size('Edge with mic')
        page.evaluate("""() => {
          window.lineInfo={kind:'recognized',client:'微信'}
          patchState({levels:{app:.13,mic:.04,mix:.18,limited:false}})
        }""")
        expect(page.locator('.mode')).to_contain_text("微信")
        assert page.evaluate("blinks")==1
        shot('edge-live')
        check_size('WeChat')
        page.evaluate("pauseFor('left','Discord')")
        expect(page.locator('.monitor.unattended')).to_contain_text('已暂停')
        check_size('Disconnected')
        page.evaluate("patchState({error:'播放设备已断开，请检查耳机连接或改用其他播放设备。'})")
        expect(page.locator("main>.error")).to_be_visible()
        check_size('Device error')
        btn('全部停止').click()
        expect(primary).to_have_text('开始分享')
        check_size('Edge stopped')
        page.evaluate("window.beforeInfo={kind:'recognized',client:'微信'}")
        btn('刷新').click()
        choose_source(source,'music')
        page.locator('#music').fill('40')
        page.locator('#music').evaluate('node=>node.blur()')
        expect(page.locator('.monitor .ready')).to_contain_text('微信')
        check_size('Player idle')
        shot('home')
        page.emulate_media(reduced_motion="reduce")
        page.evaluate("window.lineInfo={kind:'recognized',client:'微信'}")
        mic.click()
        expect(mic).to_have_attribute('aria-checked','true')
        page.evaluate("patchState({levels:{app:0,mic:.16,mix:.16,limited:false}})")
        expect(page.locator('.mode')).to_have_text("仅发送人声 · 微信")
        expect(page.locator('.wave.greeted')).to_have_count(0)
        primary.click()
        page.evaluate("patchState({levels:{app:.21,mic:0,mix:.21,limited:false}})")
        expect(page.locator('.wave.greeted')).to_have_count(1)
        page.wait_for_timeout(350)
        assert page.evaluate("blinks===1 && !document.querySelector('.wave').getAnimations({subtree:true}).length")
        btn('全部停止').click()
        expect(primary).to_have_text('开始分享')
        for compact in (False, True):
            page.set_viewport_size({'width':358,'height':505} if compact else {'width':432,'height':568})
            btn('设备与通话设置').click()
            looks=[]
            for tab,slug in [('设备','devices'),('偏好','preferences'),('测试','tools')]:
                btn(tab).click()
                expect(dialog).to_be_visible()
                shot(('small-' if compact else '')+slug)
                result = dialog.evaluate("""d=>{
                    const panel=d.querySelector('.settings-panel')
                    return [d.scrollWidth-d.clientWidth, d.scrollHeight-d.clientHeight,
                            panel.scrollWidth-panel.clientWidth,panel.scrollHeight-panel.clientHeight]
                }""")
                print(slug,result)
                assert max(result)<=1,result
                looks.append(dialog.locator('.pupils').evaluate("e=>new DOMMatrix(getComputedStyle(e).transform).e"))
                expect(btn('完成')).to_be_in_viewport(ratio=.99)
            assert looks[0]<looks[1]<looks[2],looks
            btn('完成').click()
        assert not errors,errors
        print("PASS stable art in 6 sizes, first-signal greeting, reduced motion, sharing, device errors, gaze and settings")
        browser.close()


if __name__=='__main__':
    main()

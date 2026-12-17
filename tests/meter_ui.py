"""Production renderer with simulated IPC only. No audio devices or calls."""
from playwright.sync_api import expect, sync_playwright
from route_ui import FAKE, SHOTS, assets
from player_ui import EXAMPLE

FIXTURE = """
localStorage.setItem('samehear.cable','pair')
localStorage.setItem('samehear.micVolume','78')
window.lineInfo={kind:'recognized',client:'微信'}
window.sample = (app,mic) => patchState({
    levels:{app,mic,mix:Math.min(0.96, Math.hypot(app,mic)),limited:false}
})
"""


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel='msedge', headless=True)
        page = browser.new_page(viewport={"width":432, "height":568}, permissions=[])
        page.set_default_timeout(4800)
        errors = []
        page.on("pageerror", lambda error: errors.append(str(error)))
        page.route("**/*", assets)
        page.add_init_script(FAKE + EXAMPLE + FIXTURE)
        page.goto("https://samehear.test/")
        primary = page.locator(".bottom .primary")
        mic = page.get_by_role("switch", name="我的麦克风")
        controls = page.locator(".controls")
        music, voice = [page.locator("#" + name) for name in ("music","voice")]
        music_out, voice_out = [controls.locator(f"output[for={name}]") for name in ("music","voice")]
        rows = controls.get_by_role("meter")

        def check(app, mic):
            # Retain the original signal bands for readable fixture checks.
            for index, band in enumerate((app, mic)):
                row = rows.nth(index)
                low, high = [(0,0),(10,29),(30,50),(51,71),(72,91),(100,100)][band]
                page.wait_for_function("""([index, low, high])=>{
                  const node=document.querySelectorAll('.controls [role=meter]')[index]
                  const value=Number(node.ariaValueNow)
                  return value>=low && value<=high &&
                    node.querySelector('.arcs').getAttribute('stroke-dasharray')===value+' 101' &&
                    node.classList.contains('silent')===(value===0)
                }""", arg=[index,low,high])
                expect(row.locator(".arcs path")).to_have_count(2)
                expect(row.locator(".peak")).to_have_count(1 if band==5 else 0)

        def shot(name):
            page.mouse.move(1,1)
            page.screenshot(path=SHOTS/f"b10-{name}.png", animations="disabled")

        def layout():
            return controls.evaluate("""node => {
              const boxes = [...node.querySelectorAll('label, input, output')]
                .map(el => el.getBoundingClientRect())
              if (document.documentElement.scrollHeight > innerHeight + 1 ||
                  document.documentElement.scrollWidth > innerWidth + 1)
                throw Error('page overflow')
              for (let i=0; i<3; ++i) {
                if(boxes[i].x !== boxes[i+3].x || boxes[i].width !== boxes[i+3].width ||
                    boxes[i].bottom > boxes[i+3].top) throw Error('rows not aligned')
                if(i>0 && boxes[i-1].right >= boxes[i].left) throw Error('columns overlap')
              }
              for(const row of node.querySelectorAll('.slider')) {
                const input=row.querySelector('input'), m=row.querySelector('[role=meter]')
                const b=input.getBoundingClientRect(), r=m.getBoundingClientRect()
                const x=b.left+10.5+(b.width-21)*Number(input.value)/100
                if (r.width!==34 || r.height!==34 || Math.abs(x-r.left-17)>.05 ||
                    Math.abs(b.top+b.height/2-r.top-17)>.05) throw Error('ring displaced')
                if(r.x <= row.querySelector('label').getBoundingClientRect().right ||
                   r.right >= row.querySelector('output').getBoundingClientRect().left)
                   throw Error('record text collision')
              }
              if (boxes[1].width < 155) throw Error('slider too short')
              return boxes.map(b=>[b.x,b.y,b.width,b.height])
            }""")

        expect(primary).to_have_text("开始分享")
        expect(rows).to_have_count(2)
        expect(voice).to_be_disabled()
        expect(voice).to_have_value("78")
        expect(voice_out).to_have_text("已关")
        expect(music_out).to_have_text("40%")
        check(0, 0)
        initial = layout()
        shot("idle")
        voice.dispatch_event("wheel", {"deltaY":-100})
        voice_out.dblclick()
        expect(voice).to_have_value("78")
        primary.click()
        expect(primary).to_have_text("停止分享")
        expect(page.locator(".mode")).to_have_text("仅分享音乐 · 微信")
        page.evaluate("sample(.38,.91)")
        check(4,0)
        assert layout() == initial
        shot("music")
        mic.click()
        expect(voice).to_be_enabled()
        expect(voice_out).to_have_text("78%")
        page.evaluate("sample(0,0)")
        check(0,0)
        for app, speech, a, v in [(.006,.04,1,2),(.04,.15,2,3),(.18,.38,3,4)]:
            page.evaluate(f"sample({app},{speech})")
            check(a,v)
        assert layout() == initial
        page.wait_for_timeout(500)
        shot("duet")

        def drag(control, reduced=False):
            rect=control.bounding_box()
            def move(gain):
                page.mouse.move(rect['x']+10.5+(rect['width']-21)*gain/100, rect['y']+rect['height']/2)
                page.wait_for_timeout(140)
            def transform(node):
                return page.locator(node).evaluate("el=>getComputedStyle(el).transform")
            pupils=".wave .pupils"
            reflection="#"+control.get_attribute("id")+" + .record-meter .glint"
            start=int(control.input_value())
            move(start)
            page.mouse.down()
            try:
                move(0)
                expect(control).to_have_value("0")
                glance=transform(pupils)
                shine=transform(reflection)
                layout()
                if not reduced:
                    page.screenshot(path=SHOTS/"b10-glance.png")
                move(100)
                expect(control).to_have_value("100")
                layout()
                if reduced:
                    assert glance==transform(pupils)=="none"
                    assert shine==transform(reflection)=="none"
                else:
                    assert glance!="none" and transform(pupils)!=glance, (glance,transform(pupils))
                    assert transform(reflection)!=shine
                move(start)
            finally:
                page.mouse.up()
            page.wait_for_timeout(300)
            assert transform(pupils)=="none"
            expect(control).to_have_value(str(start))

        drag(music)
        drag(voice)
        check(3,4)
        for size in [(358,505), (399,550), (400,551), (448,662), (580,568)]:
            page.set_viewport_size(dict(zip(("width","height"), size)))
            layout()
            if size[0] == 358:
                shot("compact")
        page.set_viewport_size({"width":432,"height":568})
        assert layout() == initial

        # Peak feed and slider setting are independent. Do not multiply by
        # the slider a second time or fake activity from the percentage.
        music.press("End")
        voice.press("End")
        expect(music_out).to_have_text("100%")
        expect(voice_out).to_have_text("100%")
        check(3,4)
        page.evaluate("sample(.94,.4)")
        check(5,4)
        expect(rows.first.locator(".peak")).to_have_css("stroke","rgb(239, 115, 65)")
        expect(rows.last.locator(".arcs")).to_have_css("stroke","rgb(24, 119, 82)")
        page.evaluate("sample(.17,.89)")
        check(3,5)
        expect(rows.first.locator(".arcs")).to_have_css("stroke","rgb(55, 79, 206)")
        expect(rows.last.locator(".peak")).to_have_css("stroke","rgb(239, 115, 65)")
        expect(rows.last).to_have_attribute("aria-valuetext", "峰值偏高")
        shot("peak")
        page.emulate_media(forced_colors="active")
        expect(rows.first.locator(".arcs")).to_have_css("opacity", "1")
        expect(rows.first.locator(".rim")).to_have_css("opacity", "0.45")
        shot("contrast")
        page.emulate_media(forced_colors="none")
        # Suppress stale native samples while either gain is at zero.
        voice.press("Home")
        check(3,0)
        music.press("Home")
        check(0,0)
        page.wait_for_timeout(240)
        check(0,0)
        page.evaluate("sample(0,0)")
        page.wait_for_timeout(180)
        music_out.dblclick()
        voice_out.dblclick()
        expect(music).to_have_value("40")
        expect(voice).to_have_value("100")
        voice.dispatch_event("wheel", {"deltaY":90, "shiftKey":True})
        expect(voice).to_have_value("95")
        music.dispatch_event("wheel", {"deltaY":-100})
        expect(music).to_have_value("41")
        check(0,0)
        page.evaluate("sample(.33,.88)")
        check(4,5)
        page.evaluate("sample(0,0)")
        expect(controls.locator(".record-meter:not(.silent)")).to_have_count(0, timeout=1050)

        page.evaluate("sample(.34,.19)")
        check(4,3)
        page.evaluate("patchState({micPending:true})")
        check(4,0)
        page.evaluate("patchState({micPending:false})")
        check(4,3)
        page.evaluate("setPresented(false)")
        check(0,0)
        frozen = page.evaluate("readCount")
        page.wait_for_timeout(330)
        assert page.evaluate("readCount") == frozen
        page.evaluate("sample(0,0); setPresented(true)")
        page.wait_for_function(f"readCount > {frozen}")
        check(0,0)
        page.emulate_media(reduced_motion="reduce")
        expect(rows.first.locator(".arcs")).to_have_css("transition-duration","0s")
        drag(music, reduced=True)
        page.evaluate("sample(.14,.36)")
        check(3,4)
        mic.click()
        check(3,0)
        expect(voice).to_be_disabled()
        expect(voice_out).to_have_text("已关")
        assert layout() == initial
        page.evaluate("sample(.14,0)")
        mic.click()
        expect(voice).to_have_value("95")
        check(3,0)
        page.evaluate("sample(.16,.2)")
        check(3,3)
        primary.click()
        check(0,3)
        mic.click()
        check(0,0)
        assert layout() == initial
        assert not errors, errors
        print("PASS twin arcs, endpoint alignment, glint and glance, release, mute, tray, reduced motion and six layouts")
        browser.close()


if __name__ == "__main__":
    main()

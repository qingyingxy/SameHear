"""Check local listening comparisons on a silent Web Audio sink, never the speakers."""
from pathlib import Path
from time import monotonic
from playwright.sync_api import expect, sync_playwright

ROOT = Path(__file__).resolve().parents[1]
HTML = ROOT / "artifacts" / "SameHear-Beta5-离线试听.html"
SHOTS = ROOT / "target/screens"


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge", headless=True, args=["--mute-audio", "--disable-audio-output"])
        page = browser.new_page(offline=True, viewport={"width": 900, "height": 840})
        page.set_default_timeout(5000)
        errors = []
        page.on("pageerror", lambda e: errors.append(str(e)))
        page.on("request", lambda r: errors.append(r.url[:50]) if r.url.startswith(("https:", "http:")) else None)
        page.add_init_script("""
            const RealContext = window.AudioContext
            window.AudioContext = class extends RealContext {
              constructor() {
                super({sinkId:{type:'none'}})
                if(this.sinkId?.type !== 'none') throw Error('No silent output')
              }
            }
        """)
        def wait_for(condition):
            until = monotonic() + 5
            while not page.evaluate(condition):
                assert not errors and monotonic() < until, (condition, errors, page.evaluate("[position,context.state]"))
                page.wait_for_timeout(25)

        page.goto(HTML.as_uri())
        play = page.locator("#play")
        options = page.locator("#takes button")
        scenes = page.locator("#scenes button")
        cues = page.locator("#cues button")
        expect(play).to_have_text("播放")
        assert page.evaluate("!context && !active")
        for idx in [0, 1]:
            scenes.nth(idx).click()
            assert page.evaluate("scene.tracks.every(a=>a.length===48000*scene.duration)")
            assert page.evaluate("document.querySelector('#bars').getAttribute('d').split('M').length===101")
            for w in (900, 358, 320, 460, 680):
                page.set_viewport_size({"width": w, "height": 840})
                assert page.evaluate("document.documentElement.scrollWidth<=innerWidth")
                assert page.locator("button").evaluate_all("nodes=>nodes.every(b=>b.scrollWidth<=b.clientWidth+1)")
                if w in (900, 358):
                    page.screenshot(path=SHOTS / f"listen-{idx}-{w}.png", full_page=True)
            cues.nth(1).click()
            expect(play).to_have_text("暂停")
            assert page.evaluate("context.sinkId.type==='none'")
            wait_for("position > scene.cues[1][0] + .25")
            start = page.evaluate("active.start")
            for i in [0, 2, 1, 2]:
                options.nth(i).click()
                expect(options.nth(i)).to_have_attribute("aria-pressed", "true")
                wait_for("active.nodes.every((n,j)=>Math.abs(n.weight.gain.value-Number(j===scene.selected))<1e-5)")
                assert start == page.evaluate("active.start")
            play.click()
            expect(play).to_have_text("播放")
            elapsed = page.evaluate("position")
            page.wait_for_timeout(100)
            assert page.evaluate("position") == elapsed
            page.locator("#loop").click()
            page.locator("#position").fill("7.75" if idx else "9.75")
            play.click()
            wait_for("active && position < 1")
            page.locator("#loop").click()
            page.locator("#position").fill("7.75" if idx else "9.75")
            expect(play).to_have_text("播放")
            assert page.evaluate("!active && position===scene.duration")
            page.locator("#reset").click()
            expect(play).to_have_text("暂停")
            assert page.evaluate("position<1")
            scenes.nth(1-idx).click()
            assert page.evaluate("!active && position===0")
        assert not errors, errors
        browser.close()
        print("PASS local file, no network, silent sink, all six variants, phase-aligned switching, seek, pause, loop, end and resize")


if __name__ == "__main__":
    main()

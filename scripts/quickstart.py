"""Export a self-contained help page and a shareable screenshot of its three steps."""
from base64 import b64encode
from pathlib import Path
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / 'docs/首次通话分享.html'
OUT = ROOT / 'artifacts/SameHear-首次通话分享'


def player_preview(browser, items, filename):
    """Display both walkthrough screenshots at their original logical window size."""
    page = browser.new_page(viewport={'width': 964, 'height': 636}, offline=True)
    panels = []
    for state, label in items:
        data = b64encode((SOURCE.parent / f'beta8-{state}.png').read_bytes()).decode('ascii')
        panels.append(f'<img src="data:image/png;base64,{data}" alt="{label}">')
    page.set_content("""<!doctype html><html lang="zh-CN"><meta charset="utf-8">
        <style>
        body {margin:0;height:100vh;display:flex;gap:28px;align-items:center;justify-content:center;
              background:#efede7}
        img {border-radius:13px;box-shadow:0 9px 24px #303b821c,0 1px 3px #28347818}
        </style>""" + ''.join(panels))
    page.evaluate('Promise.all([...document.images].map(img=>img.decode()))')
    assert page.evaluate('[...document.images].every(i=>i.naturalWidth===432 && i.naturalHeight===568)')
    page.screenshot(path=ROOT / 'artifacts' / filename)
    page.close()


def build():
    html = SOURCE.read_text(encoding='utf-8')
    for path, mime in (('beta8-duo-home-menu.png', 'png'), ('beta8-cable-missing.png', 'png'), ('beta8-cable-standard.png', 'png')):
        data = b64encode((SOURCE.parent / path).read_bytes()).decode('ascii')
        html = html.replace(f'src="{path}"', f'src="data:image/{mime};base64,{data}"')
    assert html.count('src="data:image/') == 3
    OUT.parent.mkdir(exist_ok=True)
    page_file = OUT.with_suffix('.html')
    page_file.write_text(html, encoding='utf-8')
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(channel='msedge', headless=True)
        page = browser.new_page(viewport={'width': 570, 'height': 1500}, device_scale_factor=2, offline=True)
        errors = []
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.goto(page_file.as_uri())
        page.evaluate('Promise.all([...document.images].map(img=>img.decode()))')
        page.evaluate('document.fonts.ready')
        assert page.locator('section').count() == 3
        assert page.locator('script').count() == 0
        page.locator('article').screenshot(path=OUT.with_suffix('.png'))
        page.locator('summary').click()
        assert page.locator('details').get_attribute('open') is not None
        for width in (320, 358, 390, 520, 521, 570, 768, 1280):
            page.set_viewport_size({'width': width, 'height': 900})
            assert page.evaluate('document.documentElement.scrollWidth <= innerWidth'), width
            assert page.locator('p, h1, h2, aside, footer, .devices').evaluate_all(
                'nodes => nodes.every(node => node.scrollWidth <= node.clientWidth + 1)'), width
        assert not errors, errors
        player_preview(browser, [('edge-live', '分享浏览器声音'), ('devices', '设置与设备')], 'SameHear-Beta8-界面预览.png')
        player_preview(browser, [('edge', '分享前'), ('edge-on', '开始分享后')], 'SameHear-Beta8-分享对比.png')
        browser.close()
    for file in (page_file, OUT.with_suffix('.png')):
        print(file, file.stat().st_size, 'bytes')


if __name__ == '__main__':
    build()

"""Exercise the call controls in a browser with a fake IPC bridge and no audio devices."""
from pathlib import Path
from urllib.parse import urlsplit
from source_menu import choose_source
from playwright.sync_api import expect, sync_playwright

DIST = Path(__file__).resolve().parents[1] / "dist"
SHOTS = DIST.parent / "target/screens"
FAKE = """
window.isTauri = true
const app = { id: 'music', pid: 100, active: true, name: '播放器', browser: false, player: true }
const second = { id: 'other', pid: 102, active: true, name: '独立应用', browser: false }
const browser = { id: 'browser', pid: 101, active: false, name: '浏览器', browser: true }
const inventory = {
  cableSupport: 'available',
  apps: [app, browser, second],
  playback: [{id:'phones', name:'模拟耳机', recommended:true}, {id:'speaker',name:'模拟扬声器'}],
  microphones: [{ id: 'mic', name: '模拟输入设备'.repeat(10), recommended: true }],
  cables: [{ id: 'pair', recordingId: 'recording', name: '模拟虚拟声卡', microphone: '模拟通话输入' }]
}
const off = { manualPause:null, manualLine:null, revision:0, tracks:[], manualSession:0, outputPending:false, micPending:false, call: null, mic: null, app: null, device: null, cable: null, test: false, connecting: false, members: [], checking: false, duckingDb:0, voiceCheck:null,
  levels: { mic: 0, mix: 0, app: 0, limited: false }, dropped: 0, gaps: 0, appUnderruns:0, adjustmentDb:0, error: null }
let state = { ...off }
let next = 0, revision = 0
window.devices = inventory
const snapshot = () => structuredClone({...state,
  manualLine:state.cable && !state.call && !state.checking ? window.lineInfo : null})
window.stateSnapshot = snapshot
window.pauseFor = (kind, client, ticket=null) => {
  window.lineInfo = client ? {kind,client} : {kind}
  Object.assign(state, {manualPause:{ticket, withMic:state.manualPause?.withMic ?? !!state.mic},
    mic:null, revision:0, levels:off.levels, outputPending:false, micPending:false, connecting:false})
}
window.patchState = changes => Object.assign(state, changes)
window.echoRisk = false
const resetSource = () => Object.assign(state, {device:null, app:null, tracks:[], members:[], revision:0})
const receive = source => {
  resetSource()
  if (source.type === 'player') state.app = inventory.apps.find(x=>x.id===source.id)
  else if (source.type === 'group' || source.type === 'mix') {
    state.tracks = source.tracks || source.ids.map(id=>({id,volume:100,muted:false}))
    state.members = inventory.apps.filter(a=>state.tracks.some(t=>t.id===a.id))
    state.app = {id:'group', name:'多应用'}
  } else if (source.type === 'device' && source.confirmed) state.device = inventory.playback.find(x=>x.id===source.id)
  else throw Error('Unexpected source')
  state.revision = ++revision
  state.error = null
}
window.hiddenCount = 0
window.presented = true
window.readCount = 0
window.setPresented = current => {
  window.presented = current
  window.onPresented?.({payload:null})
}
window.phase = phase => {
  const call = state.call
  Object.assign(call, { phase, client:phase==='ready'?'微信':null, ticket:++next, demoMusic:false })
  Object.assign(state, { mic:phase==='ready' && call.voiceEnabled?'mic':null, app:null,
      device:null, members:[], tracks:[], revision:0, error:null })
}
window.trayStop = () => { state = {...off} }
window.probeBusy = () => { state = {...off, error:'虚拟线正在使用，请先结束通话、录制和其他音频转发'} }
window.probeReady = () => { state.connecting = false }
window.probeDone = extended => { state = {...off, report: {
  simulated:false, extended, music:true, voice:true, together:true, afterVoice:true,
  longestGapMs:extended ? 11 : 0, gainDb:0, discontinuities:0, timingShiftMs:0,
  problem:null, quietRuns:extended ? 1 : 0
}} }
window.setMetrics = (appUnderruns, adjustmentDb) => Object.assign(state, {appUnderruns, adjustmentDb})
window.actions = []
window.trialProgress = elapsedMs => {
  state.voiceCheck.elapsedMs = elapsedMs
  state.checkRemaining = Math.ceil((12000 - elapsedMs)/1000)
  state.duckingDb = elapsedMs < 8000 ? 6.02 : 0
  if (elapsedMs >= 12000) {
    Object.assign(state.voiceCheck, {togetherMs:4700, duckedMs:4300, recoveredMs:3120, longestRecoveryMs:3120, lateInputMs:0, maxReductionDb:6.02})
    Object.assign(state, {mic:null, checking:false})
  }
}
window.stopForEcho = () => Object.assign(state, {device:null,error:'系统声音已停止。检测到通话软件。'})
window.clearApps = () => { inventory.apps.length = 0 }
let handlers = []
window.quickEnabled = false
window.lineInfo = {kind:'idle'}
window.checks = []
window.beforeInfo = {kind:'idle'}
window.quickTarget = null
window.simulateKey = (message = null) => {
  if (!quickEnabled) throw Error("shortcut disabled")
  if (!message) {
    if (state.app || state.device) Object.assign(state, {app:null, device:null, members:[]})
    else if (quickTarget) Object.assign(state, {app, cable:quickTarget.cable, levels:{...off.levels, app:0.22, mix:0.22}})
    else throw Error("missing target")
    if (!state.mic && !state.app && !state.call) state.cable = null
  }
  window.onShortcut({payload:message})
}
window.__TAURI_INTERNALS__ = {
  metadata: { currentWindow: { label: 'main' } },
  transformCallback: fn => handlers.push(fn),
  async invoke(command, payload) {
    if (command === 'plugin:event|listen') {
      if (payload.event === 'share-shortcut') window.onShortcut = handlers[payload.handler - 1]
      if (payload.event === 'presentation-changed') window.onPresented = handlers[payload.handler - 1]
      return 1
    }
    if (command === 'set_share_shortcut') {
      if (payload.enabled && window.conflict) throw Error("快捷键已被占用")
      window.quickBinding = payload.binding
      window.quickEnabled = payload.enabled
      if (!payload.enabled) window.quickTarget = null
      return
    }
    if (command === 'share_target') { window.quickTarget = payload.target; return }
    if (command === 'check_playback') {
      if (window.echoRisk) throw Error('这个设备上有通话或混音软件在播放。')
      return
    }
    if (command === 'scan') return structuredClone(inventory)
    if (command === 'app_icon') return new ArrayBuffer(0)
    if (command === 'inspect_line') {
      checks.push({...payload})
      return window.lateCheck ? new Promise(resolve=>window.finishCheck=resolve) : structuredClone(window.beforeInfo)
    }
    if (command === 'window_presented') return window.presented
    if (command === 'status') { readCount++; return snapshot() }
    if (command === 'hide_to_tray') { hiddenCount++; setPresented(false); return }
    if (command !== 'control') throw Error(command)
    const a = payload.action
    actions.push(a)
    if (a.type === 'stop') state = { ...off }
    else if (a.type === 'resumeManual') {
      if (!a.ticket || state.manualPause?.ticket !== a.ticket || !window.presented) throw Error("接入已变化，请重新确认")
      if (state.manualPause.withMic) state.mic = 'mic'
      state.manualPause = null
      if (state.app || state.device) state.revision = ++revision
    }
    else if (a.type === 'checkMic' && a.confirmed && a.mic==='mic' && !a.cable) {
      state = {...off, checking:true, mic:a.mic, checkRemaining:12, voiceCheck:{
        elapsedMs:0, togetherMs:0, duckedMs:0, maxReductionDb:0, recoveredMs:0, earlyNoiseMs:0, peak:0.3
      }}
    }
    else if (a.type === 'standby' && a.confirmed && a.recordingId === inventory.cables[0].recordingId) {
      state = { ...off, cable:a.cable, call:{ simulated:false, voiceEnabled:true } }
      phase('waiting')
    } else if (a.type === 'voice' && a.ticket === state.call.ticket) {
      Object.assign(state.call, {voiceEnabled:a.enabled, ticket:++next})
      state.mic = a.enabled && state.call.phase==='ready'?'mic':null
    } else if (a.type === 'callShare' && state.call.phase==='ready' && a.ticket === state.call.ticket) {
      receive(a.source)
    } else if (a.type === 'switchSource' || a.type === 'setTrack') {
      if (!a.revision || a.revision !== state.revision || a.ticket !== (state.call?.ticket ?? null)) throw Error('分享已变化')
      if (window.failSwitch) { resetSource(); state.error = '原分享已停止。请重新选择来源'; throw Error(state.error) }
      if (a.type === 'setTrack') state.tracks = state.tracks.map(t=>t.id === a.track.id ? a.track : t)
      else receive(a.source)
    }
    else if (a.type === 'diagnose') state = {...off, checking:true, connecting:true, cable:a.cable}
    else if (a.type === 'checkContinuity') state = {...off, checking:true, connecting:true, cable:a.cable, checkRemaining:31}
    else if (a.type === 'shareGroup' || a.type === 'shareMix' || a.type === 'shareDevice' || a.type === 'share') {
      receive({...a, type:({share:'player', shareGroup:'group', shareMix:'mix', shareDevice:'device'})[a.type]})
      state.cable = a.cable
    }
    else if (a.type === 'mic') Object.assign(state, { mic: a.id, cable: a.cable })

    else if (a.type === 'mute') state.mic = null
    else if (a.type === 'unshare') resetSource()
    else if (!['gains','enhance','callMusic','musicPreferences','ducking'].includes(a.type)) throw Error(a.type)
    if (!state.mic) state.micPending = false
    if (!state.mic && !state.app && !state.manualPause && !state.checking && !state.device && !state.call) {
      state.cable = null
      state.outputPending = false
    }
    return snapshot()
  }
}
"""


def assets(route):
    url = urlsplit(route.request.url)
    file = (DIST / (url.path.lstrip("/") or "index.html")).resolve()
    if url.hostname == "samehear.test" and file.is_relative_to(DIST) and file.is_file():
        types = {".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml",
                 ".html": "text/html; charset=utf-8"}
        route.fulfill(path=file, content_type=types[file.suffix])
    else:
        route.abort()


def shortcut_controls(page):
    settings = page.get_by_role("button", name="设备与通话设置")
    done = page.get_by_role("button", name="完成")
    key = page.get_by_role("switch", name="分享快捷键")
    profile = page.get_by_role("switch", name="通话音乐优化")
    heading = page.locator("h1")
    primary = page.locator(".bottom .primary")
    source = page.locator("#application")
    expect(source).to_have_attribute("data-selected", "music")
    settings.click()
    page.get_by_role("button", name="偏好", exact=True).click()
    expect(key).to_have_attribute("aria-checked", "false")
    expect(profile).to_have_attribute("aria-checked", "true")
    profile.click()
    assert page.evaluate("actions.at(-1)") == {"type": "callMusic", "enabled": False}
    page.evaluate("window.conflict = true")
    key.click()
    expect(page.locator("dialog [role=alert]")).to_contain_text("占用")
    expect(key).to_have_attribute("aria-checked", "false")
    page.evaluate("window.conflict = false")
    key.click()
    expect(key).to_have_attribute("aria-checked", "true")
    assert page.evaluate("quickEnabled && !quickTarget")
    page.get_by_role("button", name="设备", exact=True).click()
    page.locator("#route").select_option("pair")
    done.click()
    expect(primary.locator("kbd")).to_be_visible()
    assert page.evaluate("quickTarget") == dict(cable="pair", selected="music", standby=False, demo=False, last="", suggest=True)
    page.reload()
    expect(primary.locator("kbd")).to_be_visible()
    expect(heading).to_have_text("等待开始")
    assert page.evaluate("actions.findLast(a=>a.type==='callMusic')") == {"type":"callMusic", "enabled":False}
    page.evaluate("simulateKey()")
    expect(heading).to_have_text("仅应用声音")
    expect(page.locator(".mode")).to_contain_text("暂无接入")
    for client in ["微信", "QQ", "Discord", "Oopz"]:
        page.evaluate("client => window.lineInfo = {kind:'recognized', client}", client)
        expect(page.locator(".mode")).to_contain_text(client)
        expect(page.locator(".monitor .mode")).to_have_text("仅分享音乐 · " + client)
        expect(page.locator(".monitor .mode")).to_have_attribute("title", "检测到程序正在使用虚拟麦克风，试麦时也会显示接入。")
    page.evaluate("window.lineInfo = {kind:'multiple'}")
    expect(page.locator(".monitor p")).to_contain_text("多个录音会话")
    page.evaluate("window.lineInfo = {kind:'unknown'}")
    expect(page.locator(".monitor p")).to_contain_text("其他程序")
    page.evaluate("window.lineInfo = {kind:'idle'}")
    assert page.evaluate("localStorage.getItem('samehear.lastApp')") == "播放器"
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    settings.click()
    page.get_by_role("button", name="偏好", exact=True).click()
    expect(profile).to_have_attribute("aria-checked", "false")
    profile.click()
    expect(profile).to_have_attribute("aria-checked", "true")
    page.wait_for_function("!quickTarget")
    page.evaluate("simulateKey()")
    expect(heading).to_have_text("等待开始")
    page.set_viewport_size({"width":436, "height":632})
    page.locator("dialog").evaluate("e => e.scrollTop = 0")
    page.screenshot(path=SHOTS / "shortcut-settings.png")
    done.click()
    page.evaluate("simulateKey('有多个播放器正在播放，请先选中一个。')")
    expect(page.locator("main > .error")).to_contain_text("多个播放器")
    expect(heading).to_have_text("等待开始")
    choose_source(source, "browser")
    expect(primary.locator("kbd")).to_have_count(0)
    choose_source(source, "music")
    page.evaluate("simulateKey()")
    expect(heading).to_have_text("仅应用声音")
    page.screenshot(path=SHOTS / "shortcut-sharing.png")
    page.evaluate("simulateKey()")
    expect(heading).to_have_text("等待开始")
    settings.click()
    page.get_by_role("button", name="偏好", exact=True).click()
    key.click()
    expect(key).to_have_attribute("aria-checked", "false")
    assert page.evaluate("!quickEnabled && !quickTarget")
    page.get_by_role("button", name="设备", exact=True).click()
    page.locator("#route").select_option("")
    done.click()
    page.set_viewport_size({"width":358, "height":505})
    print("PASS shortcut conflict, background sync, no automatic start, and preference restore")


def trial_controls(page):
    def btn(name):
        return page.get_by_role("button", name=name, exact=True)

    dialog = page.locator("dialog")
    duck = page.get_by_role("switch", name="说话时降低音乐")
    btn("设备与通话设置").click()
    btn("偏好").click()
    expect(duck).to_have_attribute("aria-checked", "true")
    duck.click()
    assert page.evaluate("actions.at(-1)") == {"type":"ducking", "enabled":False}
    btn("设备").click()
    page.locator("#route").select_option("pair")
    btn("本机试麦").click()
    expect(dialog).to_contain_text("不发给通话软件")
    assert not page.evaluate("actions.some(a=>a.type==='checkMic')")
    btn("返回").click()
    btn("本机试麦").click()
    btn("开麦试 12 秒").click()
    assert page.evaluate("actions.at(-1)") == dict(type="checkMic", mic="mic", confirmed=True)
    expect(dialog).to_contain_text("先保持安静")
    page.evaluate("trialProgress(3300)")
    expect(dialog).to_contain_text("慢慢数到六")
    expect(dialog).to_contain_text("已降低 6.0 dB")
    assert dialog.evaluate("d=>d.scrollWidth <= d.clientWidth && d.scrollHeight <= d.clientHeight")
    page.screenshot(path=SHOTS / "voice-check-active.png")
    page.evaluate("trialProgress(9000)")
    expect(dialog).to_contain_text("请停下")
    page.evaluate("trialProgress(12000)")
    expect(dialog).to_contain_text("两路混音正常")
    expect(dialog).to_contain_text("麦克风已关闭")
    page.screenshot(path=SHOTS / "voice-check-result.png")
    btn("返回").click()
    btn("偏好").click()
    expect(duck).to_have_attribute("aria-checked", "false")
    btn("设备").click()
    expect(page.locator("#route")).to_have_value("pair")
    btn("本机试麦").click()
    expect(dialog).not_to_contain_text("两路混音正常")
    btn("开麦试 12 秒").click()
    btn("停止试麦").click()
    expect(btn("完成")).to_be_visible()
    assert page.evaluate("actions.at(-1)") == {"type":"stop"}
    btn("偏好").click()
    duck.click()
    btn("设备").click()
    page.locator("#route").select_option("")
    btn("完成").click()
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    assert not page.evaluate("actions.some(a=>['share','standby','mic','diagnose'].includes(a.type))")
    print("PASS explicit local-only mic check, timing, metrics, stop and restoring settings")


def standby_controls(page):
    def btn(name):
        return page.get_by_role("button", name=name, exact=True)

    def change(phase):
        page.evaluate("p => window.phase(p)", phase)

    def last():
        return page.evaluate("actions.at(-1)")

    def fit(name):
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        assert page.locator(".bottom .primary").evaluate("b => b.getBoundingClientRect().bottom <= innerHeight")
        page.screenshot(path=SHOTS / (name + ".png"))

    primary = page.locator(".bottom .primary")
    heading = page.locator("h1")
    dialog = page.locator("dialog")
    source = page.locator("#application")
    switch = page.get_by_role("switch", name="按需开麦")
    expect(btn("按需开麦")).to_be_enabled()
    btn("按需开麦").click()
    expect(dialog).to_contain_text("允许按需开麦")
    expect(dialog).to_contain_text("模拟通话输入")
    expect(dialog).to_contain_text("试麦也可能触发")
    assert dialog.evaluate("d => d.scrollWidth <= d.clientWidth")
    assert dialog.evaluate("d => d.scrollHeight <= d.clientHeight")
    assert not page.evaluate("actions.some(a=>a.type==='standby')")
    page.screenshot(path=SHOTS / "standby-consent-small.png")
    btn("取消").click()
    expect(dialog).to_be_hidden()
    assert not page.evaluate("actions.some(a=>a.type==='standby')")
    btn("设备与通话设置").click()
    page.locator("dialog .check-link").filter(has_text="按需开麦").click()
    btn("本次允许").click()
    expect(heading).to_have_text("等待通话")
    assert last() == {"type": "standby", "mic": "mic", "cable": "pair",
                      "recordingId": "recording", "confirmed": True}
    expect(primary).to_be_disabled()
    expect(page.locator(".monitor p")).to_contain_text("未开麦")
    expect(switch).to_contain_text("待机")
    fit("standby-waiting")
    btn("设备与通话设置").click()
    for field in ["#route", "#device"]:
        expect(page.locator(field)).to_be_disabled()
    btn("测试").click()
    expect(btn("通话音频检测")).to_be_disabled()
    btn("完成").click()
    change("connecting")
    expect(heading).to_have_text("正在确认通话输入")
    expect(primary).to_be_disabled()
    change("ready")
    expect(heading).to_have_text("仅麦克风")
    expect(page.locator(".mode")).to_contain_text("微信")
    choose_source(source, "music")
    primary.click()
    expect(heading).to_have_text("应用声 + 麦克风")
    assert last() == {"type": "callShare", "ticket": 3, "source": {"type": "player", "id": "music"}}
    fit("standby-active-small")
    page.set_viewport_size({"width":436, "height":632})
    fit("standby-active")
    primary.click()
    expect(heading).to_have_text("仅麦克风")
    expect(switch).to_have_attribute("aria-checked", "true")
    switch.click()
    expect(heading).to_have_text("麦克风已关")
    assert last() == {"type":"voice","ticket":3,"enabled":False}
    primary.click()
    expect(heading).to_have_text("仅应用声音")
    change("conflict")
    expect(heading).to_have_text("已暂停转发")
    expect(primary).to_be_disabled()
    expect(switch).to_be_disabled()
    expect(page.locator(".monitor p")).to_contain_text("多个会话")
    fit("standby-conflict")
    for problem, text in [("unsupported", "无法识别"), ("changed", "接收方发生变化")]:
        change(problem)
        expect(page.locator(".monitor p")).to_contain_text(text)
        expect(primary).to_be_disabled()
    change("waiting")
    expect(heading).to_have_text("等待通话")
    change("ready")
    expect(heading).to_have_text("麦克风已关")
    expect(switch).to_have_attribute("aria-checked", "false")
    expect(primary).to_have_text("开始分享")
    switch.click()
    expect(heading).to_have_text("仅麦克风")
    assert last()["type"] == "voice" and last()["enabled"]
    choose_source(source, "group")
    primary.click()
    expect(dialog).to_be_visible()
    change("waiting")
    expect(dialog).to_be_hidden()
    change("ready")
    expect(heading).to_have_text("仅麦克风")
    primary.click()
    page.locator("dialog .primary").click()
    expect(heading).to_have_text("应用声 + 麦克风")
    assert last()["type"] == "callShare" and last()["source"] == {"type":"group","ids":["music"]}
    primary.click()
    choose_source(source, "playback")
    primary.click()
    page.locator(".confirm-playback input").check()
    change("waiting")
    expect(dialog).to_be_hidden()
    change("ready")
    expect(heading).to_have_text("仅麦克风")
    primary.click()
    expect(page.locator(".confirm-playback input")).not_to_be_checked()
    page.locator(".confirm-playback input").check()
    page.locator("dialog .primary").click()
    expect(heading).to_have_text("系统声 + 麦克风")
    assert last()["type"] == "callShare" and last()["source"] == {"type":"device","id":"phones","confirmed":True}
    change("waiting")
    expect(heading).to_have_text("等待通话")
    expect(source).to_have_attribute("data-selected", "")
    change("ready")
    expect(heading).to_have_text("仅麦克风")
    choose_source(source, "group")
    primary.click()
    expect(dialog).to_be_visible()
    page.evaluate("trayStop(); window.dispatchEvent(new Event('focus'))")
    expect(dialog).to_be_hidden()
    expect(heading).to_have_text("等待开始")
    assert not page.evaluate("actions.some(a=>['mic','share','shareGroup','shareDevice'].includes(a.type))")
    btn("按需开麦").click()
    btn("本次允许").click()
    expect(heading).to_have_text("等待通话")
    btn("收起到托盘").click()
    assert page.evaluate("hiddenCount") == 1
    page.evaluate("setPresented(true)")
    # Start a click on an armed switch. A tray stop between mouse-down and
    # mouse-up must not reinterpret it as turning on the real microphone.
    switch.click()
    expect(switch).to_have_attribute("aria-checked", "false")
    switch.hover()
    page.mouse.down()
    page.evaluate("trayStop(); window.dispatchEvent(new Event('focus'))")
    expect(heading).to_have_text("等待开始")
    page.mouse.up()
    expect(page.get_by_role("switch", name="我的麦克风")).to_have_attribute("aria-checked", "false")
    assert not page.evaluate("actions.some(a=>a.type==='mic')")
    btn("按需开麦").click()
    btn("本次允许").click()
    expect(heading).to_have_text("等待通话")
    page.reload()
    expect(heading).to_have_text("等待开始")
    expect(btn("按需开麦")).to_be_enabled()
    assert page.evaluate("actions.map(a=>a.type)") == ["stop", "gains", "callMusic", "ducking"]
    assert not page.evaluate("Object.keys(localStorage).some(k=>/standby|voiceEnabled|authorization/.test(k))")
    page.set_viewport_size({"width":358, "height":505})
    print("PASS mock standby consent, redial, tray stop, recipient changes and per-call confirmations")


def main():
    SHOTS.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as pw:
        browser = pw.chromium.launch(channel="msedge", headless=True)
        page = browser.new_page(viewport={"width": 358, "height": 505}, permissions=[])
        page.set_default_timeout(6000)
        errors = []
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.on("console", lambda msg: print("Console:", msg.text) if msg.type == "error" else None)
        page.route("**/*", assets)
        page.add_init_script(FAKE)
        page.goto("https://samehear.test/")
        primary = page.locator(".bottom .primary")
        heading = page.locator("h1")
        switch = page.get_by_role("switch", name="我的麦克风")
        settings = page.get_by_role("button", name="设备与通话设置")
        done = page.get_by_role("button", name="完成")
        expect(primary).to_be_enabled()
        expect(primary).to_have_text("配置通话分享")
        page.get_by_role("button", name="先在本机试用").click()
        expect(primary).to_have_text("开始检测")
        expect(switch).to_have_attribute("aria-checked", "false")
        assert page.evaluate("actions.map(a=>a.type)") == ["stop", "gains", "callMusic", "ducking"]
        trial_controls(page)
        shortcut_controls(page)
        settings.click()
        expect(page.locator("#route")).to_have_value("")
        page.locator("#route").select_option("pair")
        page.get_by_role("button", name="测试", exact=True).click()
        page.get_by_role("button", name="通话音频检测").click()
        expect(page.locator("dialog")).to_contain_text("请先结束通话")
        assert not page.evaluate("actions.some(a=>a.type==='diagnose')")
        page.get_by_role("button", name="发送测试音").click()
        expect(page.locator("dialog")).to_contain_text("正在连接虚拟声卡")
        assert page.evaluate("actions.at(-1)") == {"type":"diagnose","cable":"pair"}
        page.locator("dialog").get_by_role("button", name="停止检测").click()
        expect(page.locator("dialog")).to_contain_text("检测虚拟麦克风")
        assert page.evaluate("actions.at(-1)") == {"type":"stop"}
        page.get_by_role("button", name="发送测试音").click()
        page.evaluate("window.probeBusy()")
        expect(page.locator("dialog [role=alert]")).to_contain_text("虚拟线正在使用")
        expect(page.locator("dialog .stages .ok")).to_have_count(0)
        page.get_by_role("button", name="发送测试音").click()
        page.evaluate("window.probeReady()")
        expect(page.locator("dialog")).to_contain_text("正在检查虚拟声卡")
        expect(page.locator("dialog [role=alert]")).to_have_count(0)
        page.keyboard.press("Escape")
        page.get_by_role("button", name="设备", exact=True).click()
        expect(page.locator("#route")).to_be_enabled()
        assert page.evaluate("actions.at(-1)") == {"type":"stop"}
        page.get_by_role("button", name="测试", exact=True).click()
        page.get_by_role("button", name="通话音频检测").click()
        long_test = page.get_by_role("button", name="发送 30 秒测试音")
        expect(long_test).to_have_count(0)
        page.get_by_role("button", name="发送测试音").click()
        page.evaluate("probeDone(false)")
        expect(long_test).to_be_enabled()
        assert not page.evaluate("actions.some(a=>a.type==='checkContinuity')")
        long_test.click()
        assert page.evaluate("actions.at(-1)") == {"type":"checkContinuity","cable":"pair"}
        page.evaluate("probeReady()")
        expect(page.locator(".check-summary")).to_contain_text("约剩 31 秒")
        page.evaluate("probeDone(true)")
        expect(page.locator(".check-summary.failed")).to_contain_text("短暂断音")
        expect(page.locator(".metrics")).to_contain_text("最长断音 11 ms")
        expect(page.locator(".metrics")).to_contain_text("短静音 1 次")
        assert page.locator("dialog").evaluate("d=>d.scrollWidth <= d.clientWidth")
        page.set_viewport_size({"width":436, "height":632})
        page.screenshot(path=SHOTS / "continuity-warning.png")
        page.set_viewport_size({"width":358, "height":505})
        long_test.click()
        expect(page.locator("dialog")).to_contain_text("正在连接虚拟声卡")
        page.keyboard.press("Escape")
        page.get_by_role("button", name="设备", exact=True).click()
        expect(page.locator("#route")).to_be_enabled()
        assert page.evaluate("actions.at(-1)") == {"type":"stop"}
        done.click()
        expect(primary).to_have_text("开始分享")
        source = page.locator("#application")
        choose_source(source, "playback")
        expect(primary).to_have_text("选择播放设备")
        primary.click()
        expect(page.locator("#playback")).to_have_value("phones")
        confirm = page.locator(".confirm-playback input")
        start = page.locator("dialog .primary")
        expect(start).to_be_disabled()
        expect(page.locator("dialog")).to_contain_text("网页和游戏内通话可能漏检")
        assert page.locator("dialog").evaluate("d => d.scrollWidth <= d.clientWidth")
        page.screenshot(path=SHOTS / "device-confirmation.png")
        confirm.check()
        expect(start).to_be_enabled()
        page.locator("#playback").select_option("speaker")
        expect(confirm).not_to_be_checked()
        page.keyboard.press("Escape")
        expect(page.locator("dialog")).to_be_hidden()
        assert not page.evaluate("actions.some(a=>a.type==='shareDevice')")
        primary.click()
        page.get_by_role("button", name="改用多选应用", exact=False).click()
        expect(page.locator(".sources input[type=checkbox]")).to_have_count(2)
        expect(page.locator(".sources")).not_to_contain_text("浏览器")
        expect(page.locator(".sources input[type=checkbox]").first).to_be_checked()
        expect(page.locator(".sources input[type=checkbox]").last).not_to_be_checked()
        page.locator(".sources input[type=checkbox]").last.check()
        page.screenshot(path=SHOTS / "group-confirmation.png")
        assert not page.evaluate("actions.some(a=>a.type==='shareGroup')")
        page.locator(".sources input[type=checkbox]").last.uncheck()
        page.locator("dialog .primary").click()
        expect(primary).to_have_text("停止分享")
        assert page.evaluate("actions.at(-1)") == {"type":"shareGroup","ids":["music"],"cable":"pair"}
        settings.click()
        page.get_by_role("button", name="偏好", exact=True).click()
        balance = page.get_by_role("switch", name="自动平衡分享音量")
        expect(balance).to_have_attribute("aria-checked", "false")
        balance.click()
        expect(balance).to_have_attribute("aria-checked", "true")
        assert page.evaluate("actions.at(-1)") == {"type":"enhance", "enabled": True}
        page.evaluate("setMetrics(1, 7.7999)")
        expect(page.locator("dialog")).to_contain_text("当前调整 +7.8 dB")
        page.get_by_role("button", name="测试", exact=True).click()
        expect(page.locator("dialog")).to_contain_text("分享缓冲重填 1 次")
        page.get_by_role("button", name="偏好", exact=True).click()
        assert page.locator("dialog").evaluate("d => d.scrollWidth <= d.clientWidth")
        assert not page.evaluate("actions.some(a=>a.type==='mic')")
        page.evaluate("setMetrics(0, -5.966)")
        expect(page.locator("dialog")).to_contain_text("当前调整 -6.0 dB")
        page.set_viewport_size({"width":436, "height":632})
        page.screenshot(path=SHOTS / "balance.png")
        page.set_viewport_size({"width":358, "height":505})
        balance.click()
        expect(balance).to_have_attribute("aria-checked", "false")
        done.click()
        primary.click()
        expect(heading).to_have_text("等待开始")
        primary.click()
        page.locator(".sources input[type=checkbox]").last.check()
        start.click()
        expect(primary).to_have_text("停止分享")
        assert page.evaluate("actions.at(-1)") == {"type":"shareGroup","ids":["music","other"],"cable":"pair"}
        primary.click()
        choose_source(source, "music")
        switch.click()
        expect(heading).to_have_text("仅麦克风")
        assert page.evaluate("actions.at(-1)") == {"type": "mic", "id": "mic", "cable": "pair"}
        choose_source(source, "playback")
        primary.click()
        expect(confirm).not_to_be_checked()
        page.locator("#playback").select_option("speaker")
        confirm.check()
        start.click()
        expect(heading).to_have_text("系统声 + 麦克风")
        expect(primary).to_have_text("停止分享系统声音")
        expect(source).to_be_disabled()
        assert page.evaluate("actions.at(-1)") == {"type":"shareDevice","id":"speaker","cable":"pair","confirmed":True}
        primary.click()
        expect(heading).to_have_text("仅麦克风")
        expect(source).to_have_attribute("data-selected", "")
        expect(switch).to_have_attribute("aria-checked", "true")
        choose_source(source, "playback")
        primary.click()
        expect(confirm).not_to_be_checked()
        confirm.check()
        start.click()
        expect(heading).to_have_text("系统声 + 麦克风")
        page.evaluate("stopForEcho()")
        expect(heading).to_have_text("仅麦克风")
        expect(source).to_have_attribute("data-selected", "")
        expect(page.locator("main > .error")).to_contain_text("检测到通话软件")
        expect(primary).to_be_disabled()
        choose_source(source, "music")
        primary.click()
        expect(heading).to_have_text("应用声 + 麦克风")
        assert page.evaluate("actions.at(-1)") == {"type": "share", "id": "music", "cable": "pair"}
        expect(page.locator("#application")).to_be_disabled()
        settings.click()
        expect(page.locator("#route")).to_be_disabled()
        expect(page.locator("#device")).to_be_disabled()
        done.click()
        primary.click()
        expect(heading).to_have_text("仅麦克风")
        expect(switch).to_have_attribute("aria-checked", "true")
        choose_source(source, "browser")
        expect(page.locator(".warning")).to_contain_text("其他标签页")
        primary.click()
        expect(heading).to_have_text("应用声 + 麦克风")
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        switch.click()
        expect(heading).to_have_text("仅应用声音")
        expect(primary).to_have_text("停止分享")
        page.get_by_role("button", name="全部停止").click()
        expect(heading).to_have_text("等待开始")
        page.reload()
        expect(primary).to_be_enabled()
        expect(heading).to_have_text("等待开始")
        expect(switch).to_have_attribute("aria-checked", "false")
        assert page.evaluate("actions.map(a=>a.type)") == ["stop", "gains", "callMusic", "ducking"]
        standby_controls(page)
        page.evaluate("clearApps()")
        page.get_by_role("button", name="刷新").click()
        expect(source).to_have_attribute("data-selected", "")
        expect(source).to_be_enabled()
        settings.click()
        page.locator("#route").select_option("")
        done.click()
        choose_source(source, "playback")
        primary.click()
        expect(page.locator("dialog")).to_contain_text("本机检测，不会发送到通话")
        confirm.check()
        start.click()
        expect(heading).to_have_text("仅系统声音")
        assert page.evaluate("actions.at(-1)") == {"type":"shareDevice","id":"phones","cable":None,"confirmed":True}
        page.reload()
        expect(heading).to_have_text("等待开始")
        expect(primary).to_have_text("开始检测")
        expect(source).not_to_have_attribute("data-selected", "playback")
        assert page.evaluate("actions.map(a=>a.type)") == ["stop", "gains", "callMusic", "ducking"]
        assert not errors, errors
        browser.close()
        print("PASS simulated route, groups, device confirmation, echo stop, mute, local preview and safe restart")


if __name__ == "__main__":
    main()

import test from 'node:test'
import assert from 'node:assert/strict'
import { actionFor, adjustmentLabel, cableHint, deviceAction, emptyStatus, groupAction, labelFor, meter, percent, selectedCable, suggestApp, suggestedMic, voiceAction, voiceResult, routeSource } from '../src/policy.ts'

test('only a confirmed missing driver shows the first-run installation hint', () => {
  const hint = (cableSupport, cables=[], checked=true, restart=false) =>
    cableHint({cableSupport, cables}, checked, restart)
  assert.equal(hint('missing', [], false).state, 'checking')
  assert.equal(hint('missing').state, 'missing')
  assert.equal(hint('missing', [], true, true).state, 'restart')
  assert.equal(hint('incomplete', [], true, true).state, 'incomplete')
  for (const result of ['available', 'unknown', undefined]) {
    assert.equal(hint(result).state, 'unknown')
    assert.equal(hint(result, [], true, true).state, 'unknown')
  }
  assert.equal(hint('missing', [{}]).state, 'ready')
  assert.equal(hint('available', [{}], true, true).state, 'ready')
})

test('local mic trial only reports measured overlap, ducking and sustained recovery', () => {
  const report = {togetherMs:2010, duckedMs:1480, recoveredMs:800, longestRecoveryMs:800, peak:0.35, lateInputMs:10}
  assert.match(voiceResult(report), /混音正常/)
  assert.match(voiceResult({...report, togetherMs:0}), /不足/)
  assert.match(voiceResult({...report, gaps:2}), /中断/)
  assert.match(voiceResult({...report, earlyNoiseMs:1200}), /安静/)
  assert.match(voiceResult({...report, duckedMs:70}), /没有明显降低/)
  assert.match(voiceResult({...report, recoveredMs:0}), /随后又降低/)
  assert.match(voiceResult({...report, recoveredMs:0, longestRecoveryMs:300, lateInputMs:1200}), /仍有输入/)
  assert.match(voiceResult({...report, recoveredMs:0, longestRecoveryMs:90}), /未确认/)
  const s = {...emptyStatus(), checking:true, mic:"local", voiceCheck:report}
  assert.equal(labelFor(s, 40, 100), '正在本机试麦')
  assert.equal(voiceAction(s, 'mic', 'cable'), null)
  assert.deepEqual(actionFor(s, 'cable', 'music'), {type:'stop'})
})

test('the app correction has a sign, stable precision and no negative zero', () => {
  assert.equal(adjustmentLabel(-0.001), '0 dB')
  assert.equal(adjustmentLabel(7.799), '+7.8 dB')
  assert.equal(adjustmentLabel(-5.965), '-6.0 dB')
  assert.equal(emptyStatus().appUnderruns, 0)
})

const music = { id: '100-1', pid: 100, name: 'Music', active: true, browser: false }
const second = { ...music, id: '101-2', pid: 101, name: 'Player' }

test('a whole endpoint always requires an explicit, current confirmation and distinct route', () => {
  const devices = [{ id: 'headphones' }, { id: 'speakers' }]
  const s = emptyStatus()
  assert.equal(actionFor(s, null, 'playback'), null)
  for (const [id, confirmed] of [['headphones', false], ['missing', true], ['', true]]) {
    assert.equal(deviceAction(s, null, devices, id, confirmed), null)
  }
  assert.equal(deviceAction(s, 'speakers', devices, 'speakers', true), null)
  for (const active of [{ app: music }, { device: devices[0] }, { test: true }, { checking: true }]) {
    assert.equal(deviceAction({ ...s, ...active }, null, devices, 'headphones', true), null)
  }
  assert.deepEqual(deviceAction({ ...s, mic: 'open' }, 'cable', devices, 'headphones', true),
    { type: 'shareDevice', id: 'headphones', cable: null, confirmed: true })
})

test('a device has its own labels and stops independently of speech', () => {
  const s = { ...emptyStatus(), device: {id:'device'} }
  assert.equal(labelFor(s, 40, 100), '仅系统声音')
  s.mic = 'voice'
  assert.equal(labelFor(s, 40, 100), '系统声 + 麦克风')
  assert.equal(labelFor(s, 0, 100), '仅麦克风')
  assert.equal(labelFor(s, 0, 0), '音量为零')
  assert.deepEqual(actionFor(s, 'line', 'playback'), { type: 'unshare' })
  assert.equal(groupAction(s, 'line', [music], [music.id]), null)
})

test('group requires explicit non-browser IDs and never changes a live route', () => {
  const s = { ...emptyStatus(), mic: 'headset' }
  const apps = [music, second, { ...music, id: 'browser', browser: true }]
  assert.equal(actionFor(s, 'line', 'group'), null)
  for (const ids of [[], ['browser'], ['unknown'], [music.id, music.id], [music.id,'browser']]) {
    assert.equal(groupAction(s, 'line', apps, ids), null)
  }
  const ids = [music.id, second.id]
  assert.deepEqual(groupAction(s, 'line', apps, ids), { type: 'shareGroup', ids, cable: null })
})

test('prefer a single recognized player among competing active audio sessions', () => {
  const player = { ...music, player: true }
  assert.equal(suggestApp([second, player], ''), music.id)
  assert.equal(suggestApp([player, { ...second, player: true }], ''), '')
  assert.equal(suggestApp([player, second], second.name), second.id)
  assert.equal(suggestApp([player], 'gone'), '')
  assert.equal(suggestApp([{ ...player, active: false }, second], ''), second.id)
})

test('shortcut mode leaves room for a future player without guessing an unknown source', () => {
  const player = { ...music, player: true }
  const browser = { ...second, browser: true }
  assert.equal(suggestApp([browser], '', true), '')
  assert.equal(suggestApp([second], '', true), '')
  assert.equal(suggestApp([player, browser], '', true), player.id)
  assert.equal(suggestApp([player], 'different player', true), '')
  assert.equal(suggestApp([browser], browser.name, true), browser.id)
})

test('a diagnostic must stop before any real sharing can start', () => {
  const s = { ...emptyStatus(), checking: true, cable: 'pair' }
  assert.deepEqual(actionFor(s, 'pair', music.id), { type: 'stop' })
  assert.equal(labelFor(s, 40, 100), '正在检测虚拟麦克风')
})

test('a new or replaced cable cannot switch a user out of local detection', () => {
  const pairs = [{ id: 'line-a' }]
  for (const pref of [null, 'preview', 'line-b']) assert.equal(selectedCable(pairs, pref), '')
  assert.equal(selectedCable(pairs, 'line-a'), 'line-a')
  assert.equal(selectedCable([], 'line-a'), '')
})

test('only suggest an unambiguous source, never replace a remembered player', () => {
  assert.equal(suggestApp([music], ''), music.id)
  assert.equal(suggestApp([music, second], ''), '')
  assert.equal(suggestApp([music, second], music.name), music.id)
  assert.equal(suggestApp([second], music.name), '')
  assert.equal(suggestApp([music,{...second,name:music.name}], music.name), '')
})

test('a missing mic never silently changes to a different one', () => {
  const mics = [{ id: 'a', recommended: false },{ id: 'b', recommended: true }]
  assert.equal(suggestedMic(mics, ''), 'b')
  assert.equal(suggestedMic(mics, 'a'), 'a')
  assert.equal(suggestedMic(mics, 'disconnected'), '')
})

test('stop sharing preserves mic, local preview cannot escalate to a call', () => {
  const s = emptyStatus()
  assert.equal(actionFor(s, 'cable', ''), null)
  s.mic = 'headset'
  assert.deepEqual(actionFor(s, 'cable', music.id), { type: 'share', id: music.id, cable: null })
  s.app = music
  assert.deepEqual(actionFor(s, '', ''), { type: 'unshare' })
  assert.equal(labelFor(s, 40, 100), '应用声 + 麦克风')
  assert.equal(labelFor(s, 0, 100), '仅麦克风')
  assert.equal(labelFor(s, 40, 0), '仅应用声音')
  assert.equal(labelFor(s, 0, 0), '音量为零')
})

test('local self-test can only be stopped, never turned into live sharing', () => {
  assert.deepEqual(actionFor({ ...emptyStatus(), test: true }, 'cable', music.id), { type: 'stop' })
})

test('level display and persisted settings have sensible bounds', () => {
  assert.equal(percent('0', 50), 0)
  assert.equal(percent('120', 50), 100)
  for (const bad of [null, '', '-1', 'x']) assert.equal(percent(bad, 50), 50)
  assert.equal(meter(0), 0)
  assert.equal(meter(8), 1)
  assert.ok(meter(0.3) > meter(0.1))
})

function standby(phase = 'ready', simulated = false) {
  return {
    ...emptyStatus(), cable: simulated ? null : 'real-line',
    call: { phase, simulated, ticket: 12, voiceEnabled: true, demoMusic: false, client: null }
  }
}

test('standby shares are bound to the current call, including group and device requests', () => {
  const s = standby()
  const expected = source => ({ type: 'callShare', ticket: 12, source })
  assert.deepEqual(actionFor(s, 'different-line', music.id), expected({ type: 'player', id: music.id }))
  assert.deepEqual(groupAction(s, null, [music], [music.id]), expected({ type: 'group', ids: [music.id] }))
  assert.deepEqual(deviceAction(s, null, [{id:'headphones'}], 'headphones', true),
    expected({ type: 'device', id: 'headphones', confirmed: true }))
  assert.equal(deviceAction(s, null, [{id:s.cable}], s.cable, true), null)
  assert.equal(deviceAction(s, null, [{id:'headphones'}], 'headphones', false), null)
  assert.equal(routeSource(s, null, {type:'demo'}), null)
  assert.equal(actionFor({ ...s, cable: null }, 'line', music.id), null)
  s.call.ticket = 0
  assert.equal(actionFor(s, 'line', music.id), null)
})

test('no standby phase can fall back to manual streaming', () => {
  for (const phase of ['checking', 'waiting', 'connecting', 'conflict', 'changed', 'unsupported']) {
    const s = standby(phase)
    assert.equal(actionFor(s, 'line', music.id), null)
    assert.equal(groupAction(s, 'line', [music], [music.id]), null)
    assert.equal(deviceAction(s, 'line', [{id:'phones'}], 'phones', true), null)
    assert.deepEqual(voiceAction(s, 'real-mic', 'line'), { type: 'voice', enabled: false, ticket: 12 })
    s.call.voiceEnabled = false
    if (phase === 'waiting') {
      assert.deepEqual(voiceAction(s, 'real-mic', 'line'), { type: 'voice', enabled: true, ticket: 12 })
    } else {
      assert.equal(voiceAction(s, 'real-mic', 'line'), null)
    }
  }
})

test('demo uses only synthetic channels and cannot change the real output route', () => {
  const s = standby('waiting', true)
  assert.equal(labelFor(s, 40, 100), '等待模拟接通')
  assert.deepEqual(actionFor(s, 'real-line', music.id), { type: 'demoCall', event: 'connect' })
  s.call.phase = 'connecting'
  assert.equal(actionFor(s, 'real-line', music.id), null)
  s.call.phase = 'ready'
  assert.equal(labelFor(s, 40, 100), '仅模拟人声')
  assert.deepEqual(actionFor(s, 'real-line', music.id), { type: 'callShare', ticket: 12, source: { type: 'demo' } })
  assert.equal(groupAction(s, 'real-line', [music], [music.id]), null)
  assert.equal(deviceAction(s, 'real-line', [{id:'phones'}], 'phones', true), null)
  assert.deepEqual(voiceAction(s, 'real-mic', 'real-line'), { type: 'voice', enabled: false, ticket: 12 })
  s.call.demoMusic = true
  assert.equal(labelFor(s, 40, 100), '人声 + 音乐')
  assert.equal(labelFor(s, 40, 0), '仅模拟音乐')
  assert.equal(labelFor(s, 0, 0), '暂无声音')
  assert.deepEqual(actionFor(s, 'real-line', music.id), { type: 'unshare' })
  s.call.demoMusic = false
  s.call.phase = 'conflict'
  assert.equal(labelFor(s, 40, 100), '已暂停转发')
  assert.deepEqual(actionFor(s, 'real-line', ''), { type: 'demoCall', event: 'hangUp' })
})

test('manual voice controls respect the active output and never run during diagnostics', () => {
  const s = emptyStatus()
  assert.deepEqual(voiceAction(s, 'mic', 'pair'), {type:'mic', id:'mic', cable:'pair'})
  assert.equal(voiceAction(s, '', 'pair'), null)
  assert.equal(voiceAction({...s, test:true}, 'mic', 'pair'), null)
  assert.equal(voiceAction({...s, checking:true}, 'mic', 'pair'), null)
  assert.deepEqual(voiceAction({...s, app:music}, 'mic', 'pair'), { type:'mic', id:'mic', cable:null })
  assert.deepEqual(voiceAction({...s, mic:'mic'}, 'mic', 'pair'), {type:'mute'})
})

import test from 'node:test'
import assert from 'node:assert/strict'
import { editFor, emptyStatus, labelFor, sourceAction } from '../src/policy.ts'
import { defaultBinding, mixVolumes, safeBinding } from '../src/preferences.ts'
import { repair, reportText } from '../src/feedback.ts'

const app = { id: 'private-pid', pid: 8423, name: 'private-contact', active: true, browser: false, player: true }
const browser = { ...app, id: 'web', browser: true, player: false }
const second = { ...app, id: 'app-two' }
const data = { apps: [app, browser, second], playback: [{ id: 'speaker' }] }
const source = { type: 'player', id: second.id }
const active = () => ({ ...emptyStatus(), app, mic:'private-mic', cable:'private-line', revision:42 })
const standby = () => ({ ...active(), call:{ticket: 11, phase:'ready', client:'QQ', voiceEnabled:false, simulated:false} })

test('replacement is bound to exactly the original source and call', () => {
  for (const s of [active(), standby()]) {
    const op = editFor(s)
    assert.deepEqual(sourceAction(s, op, null, data, source), { type:'switchSource', ...op, source })
    for (const stale of [emptyStatus(), {...s,revision:43}, {...s,revision:0}, {...s, app:null},
      {...s, call:{ticket:15, phase:'ready'}}, {...s, test:true}, {...s, checking:true},
      {...s, call:{ticket:11,phase:'waiting'}}, {...s,call:{ticket:11,phase:'ready',simulated:true}}]) {
      assert.equal(sourceAction(stale, op, null, data, source), null)
    }
    assert.equal(sourceAction(s, op, null, data, {type:'player',id:'old-pid'}), null)
    assert.equal(sourceAction(s, op, null, data, {type:'device',id:'speaker',confirmed:false}), null)
    assert.equal(sourceAction(s, op, null, data, {type:'device',id:'old-speaker',confirmed:true}), null)
  }
})

test('only explicitly chosen live applications enter the mix', () => {
  const track = {id:app.id, volume:50, muted:false}
  const mix = tracks => sourceAction(emptyStatus(), null, 'pair', data, {type:'mix',tracks})
  assert.deepEqual(mix([track]), {type:'shareMix', tracks:[track], cable:'pair'})
  for (const tracks of [[], [track,track], [{...track,id:'web'}], [{...track,id:'stale'}],
    [{...track,volume:101}], [{...track,volume:0.1}], [{...track,volume:-1}]]) {
    assert.equal(mix(tracks), null)
  }
  const s = standby()
  s.app = null
  assert.deepEqual(sourceAction(s, null, null, data, {type:'mix', tracks:[track]}),
    {type:'callShare', ticket:11, source:{type:'mix',tracks:[track]}})
})

test('pending devices and muted tracks are never presented as live audio', () => {
  const s = active()
  assert.match(labelFor({...s, outputPending:true}, 40, 100), /连接虚拟/)
  assert.match(labelFor({...s, micPending:true}, 40, 100), /连接麦克风/)
  s.tracks = [{id:app.id,volume:99,muted:true}]
  assert.equal(labelFor(s, 40, 100), '仅麦克风')
  s.mic = null
  assert.equal(labelFor(s, 40, 100), '应用已静音')
})

test('stored data cannot inject an arbitrary shortcut or an invalid track gain', () => {
  for (const value of ['M', 'F7', 'Win+M', 'Ctrl+Shift+F12', 'Ctrl+Alt+F01', 'Ctrl+Shift+A+B']) {
    assert.equal(safeBinding(value), defaultBinding)
  }
  assert.equal(safeBinding('Ctrl+Alt+F11'),'Ctrl+Alt+F11')
  assert.equal(mixVolumes('malformed data').size, 0)
  assert.equal(mixVolumes(JSON.stringify(Array.from({length:88},(_,i)=>['app'+i,i]))).size,32)
  assert.deepEqual([...mixVolumes('[["__proto__",15],["a",101],["b",1.1],null,["z",0]]')],[['__proto__',15],['z',0]])
})

test('diagnostics only emit allowlisted categories and counters', () => {
  const s = { ...active(), error:'private-window', gaps:2, dropped:11, appUnderruns:4, duckingDb:5.99 }
  for (const line of [{kind:'recognized',client:'private-client'}, {kind:'multiple'}, {kind:'left',client:'private-client'}]) {
    const text = reportText('1', s, line, true, true)
    assert.doesNotMatch(text,/private|8423|window|pid|error|contact/)
    assert.match(text,/设备中断 2 次/)
    assert.match(text,/重填 4 次/)
    assert.match(text,/降低 6.0 dB/)
  }
  assert.match(reportText('1',standby(),null,false,true),/接入 QQ/)
})

test('each problem has one prioritized recovery action', () => {
  const s = active()
  assert.equal(repair(s, data, {kind:'left',client:'QQ'}, true,true,false).link, 'stop')
  assert.equal(repair(s, data, {kind:'multiple'}, true,true,false).link, 'stop')
  assert.equal(repair(s, data, {kind:'idle'}, true,true,false).link, 'input')
  assert.equal(repair(s, data, null, true,true,false).link, 'sources')
  assert.equal(repair(s, data, null, false,true,false).link, 'mic')
  assert.equal(repair(emptyStatus(), data, null, false,false,true).link, 'setup')
  assert.equal(repair(s, data, null, false,false,false), null)
})

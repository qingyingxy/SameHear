import test from 'node:test'
import assert from 'node:assert/strict'
import {
  actionFor, editFor, emptyStatus, labelFor, resumeTicket, routeSource, stopSharingLabel,
  transmission, voiceAction
} from '../src/policy.ts'
import { repair, reportText } from '../src/feedback.ts'

const music = { id:'music', name:'PRIVATE' }
const line = { kind:'recognized', client:'微信' }
const live = () => ({...emptyStatus(), app:music, mic:'private-mic', cable:'out', manualLine:line, manualSession:3, revision:17})

test('transmission status follows the two gains and source mutes, even during a quiet passage', () => {
  const s = live()
  for (const [app, mic, label] of [[20, 40, '正在分享'],[20, 0, '仅分享音乐'],[0, 20, '仅发送人声'],[0, 0, '当前静音']]) {
    assert.deepEqual(transmission(s, app, mic), {label:label + ' · 微信',tone:app || mic ? 'ready' : 'neutral'})
  }
  s.tracks = [{id:'music',muted:true,volume:100},{id:'podcast',muted:false,volume:0}]
  assert.equal(transmission(s,100,20).label, '仅发送人声 · 微信')
  assert.equal(transmission(s,100,0).tone, 'neutral')
  s.tracks[1].volume = 1
  assert.equal(transmission(s,100,0).label, '仅分享音乐 · 微信')
  s.app = null
  s.device = { id:'pc' }
  assert.equal(transmission(s,20,0).label, '仅系统声音 · 微信')
})

test('pending, idle, local, unknown and departed recipients do not claim a live call', () => {
  const s = live()
  for (const patch of [{outputPending:true}, {micPending:true}, {connecting:true}, {cable:null},
    {manualLine:null}, ...['idle','unknown','multiple','unavailable','disconnected'].map(kind=>({manualLine:{kind}}))]) {
    assert.notEqual(transmission({...s,...patch},100,100).tone, 'ready')
  }
  assert.deepEqual(transmission({...s,manualLine:{kind:'left',client:'QQ'}},100,100), {label:'QQ已离开',tone:'alert'})
  s.manualLine = null
  s.call = {phase:'ready',voiceEnabled:true,client:'Discord'}
  assert.deepEqual(transmission(s,0,100),{label:'仅发送人声 · Discord',tone:'ready'})
  assert.equal(transmission(s,0,0).tone, 'neutral')
  s.call.phase = 'changed'
  assert.equal(transmission(s,100,100).tone, 'alert')
  s.call.simulated = true
  assert.equal(transmission(s,100,100).label, '无声演练 · 不发送')
})

test('a paused manual route can only be resumed with a fresh single-client ticket', () => {
  const s = {...live(), mic:null, manualPause:{ticket:41,withMic:true}}
  assert.equal(labelFor(s,40,50),'接入已变化，已暂停送声')
  assert.deepEqual(transmission(s,40,100),{label:'接入已变化',tone:'alert'})
  assert.equal(voiceAction(s,'device','out'),null)
  assert.equal(editFor(s),null)
  assert.equal(routeSource({...s, app:null},'out',{type:'player',id:'other'}),null)
  assert.deepEqual(actionFor(s,'other','group'),{type:'resumeManual',ticket:41})
  for (const kind of ['idle','left','multiple','unavailable','disconnected']) {
    assert.equal(actionFor({...s, manualLine:{ kind }},'out','music'),null)
  }
  assert.equal(resumeTicket({...s,manualPause:{ticket:null,withMic:true}}),null)
  assert.equal(resumeTicket({...s,cable:null}),null)
  assert.equal(resumeTicket({...s,call:{phase:'ready'}}),null)
  assert.equal(resumeTicket({...s,manualLine:{kind:'unknown'}}),41)
  assert.equal(repair(s,{},line,true,true,false).link,'stop')
  const report = reportText('test',s,line,true,true)
  assert.match(report,/手动通话已暂停.*麦克风已关/)
  assert.doesNotMatch(report,/41|PRIVATE|private-mic/)
})

test('stopping a share names the affected route and never mutes voice', () => {
  const s = live()
  assert.equal(stopSharingLabel(s),'停止分享音乐')
  assert.deepEqual(actionFor(s,'out','music'),{type:'unshare'})
  s.app = null
  s.device = { id:'pc' }
  assert.equal(stopSharingLabel(s),'停止分享系统声音')
  assert.deepEqual(actionFor(s,'out','playback'),{type:'unshare'})
  s.mic = null
  assert.equal(stopSharingLabel(s),'停止分享')
  s.micPending = true
  assert.equal(stopSharingLabel(s),'停止分享系统声音')
})

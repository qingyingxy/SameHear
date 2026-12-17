import type { CallClient, MusicMode, MusicPreferences } from './sound'

export type App = { id: string; name: string; active: boolean; pid: number; browser: boolean; player?: boolean }
export const problems = {
  noSignal: '没有收到测试音。检查虚拟设备是否静音，或是否选错了通话输入。',
  incomplete: '只收到了部分测试音。检查设备连接后重试。',
  missingMusic: '音乐信号缺失。检查虚拟线两端和播放端音量。',
  missingVoice: '模拟人声缺失。检查虚拟麦克风的音量与音频增强设置。',
  musicFades: '没有人声时音乐明显减弱。检查降噪和语音激活设置。',
  tooQuiet: '返回音量明显偏低。检查虚拟线两端的系统音量。',
  interrupted: '检测到断音。请确认没有其他程序使用虚拟线，再测一次。',
  overload: '信号过强，可能失真。调低虚拟设备的增益后重试。',
  contaminated: '检测到额外信号。暂停其他写入虚拟线的程序后重试。'
}
export type Report = {
  extended: boolean; quietRuns: number
  simulated: boolean; music: boolean; voice: boolean; together: boolean; afterVoice: boolean
  gainDb: number | null; longestGapMs: number; timingShiftMs: number | null; discontinuities: number; problem: keyof typeof problems | null
}
export type Device = { id: string; name: string; recommended: boolean }
export type VoiceCheck = {
  elapsedMs: number; peak: number; togetherMs: number; duckedMs: number
  maxReductionDb: number; recoveredMs: number; longestRecoveryMs: number; lateInputMs: number; earlyNoiseMs: number
  gaps: number; dropped: number; limited: boolean
}
export type Cable = { id: string; name: string; microphone: string; recordingId: string }
export type LineUse = { kind: 'recognized' | 'left'; client: string } | { kind: 'idle' | 'unknown' | 'multiple' | 'unavailable' | 'disconnected' }
export type Audition = {
  phase: 'connecting' | 'recording' | 'ready' | 'opening' | 'playing'
  ticket: number; elapsedMs: number; withMic: boolean; musicHeard: boolean; voiceHeard: boolean
}
export type Call = {
  phase: 'checking' | 'waiting' | 'connecting' | 'ready' | 'unsupported' | 'conflict' | 'changed'
  simulated: boolean; voiceEnabled: boolean; client: string | null; ticket: number; demoMusic: boolean
}
export type Track = { id: string; volume: number; muted: boolean }
export type Edit = { revision: number; ticket: number | null }
export type CallSource =
  | { type: 'player'; id: string }
  | { type: 'group'; ids: string[] }
  | { type: 'mix'; tracks: Track[] }
  | { type: 'device'; id: string; confirmed: true }
  | { type: 'demo' }
export type CableSupport = 'available' | 'missing' | 'incomplete' | 'unknown'
export type InstallPhase = 'check' | 'download' | 'verify' | 'installer' | 'refresh' | 'cancelling'
export type Inventory = { apps: App[]; microphones: Device[]; playback: Device[]; cables: Cable[]; cableSupport: CableSupport; warning?: string | null }
export type Status = {
  musicClient: CallClient | null; musicMode: MusicMode | null
  manualLine: LineUse | null; manualPause: { ticket: number | null; withMic: boolean } | null
  audition: Audition | null
  call: Call | null
  app: App | null; device: Device | null; mic: string | null; cable: string | null
  members: App[]
  tracks: Track[]; revision: number; manualSession: number; outputPending: boolean; micPending: boolean
  connecting: boolean; test: boolean; testRemaining: number; testPassed: boolean | null
  checking: boolean; checkRemaining: number; report: Report | null
  duckingDb: number; voiceCheck: VoiceCheck | null
  levels: { app: number; mic: number; mix: number; limited: boolean }
  dropped: number; gaps: number; appUnderruns: number; adjustmentDb: number; error: string | null
}
export type Action =
  | { type: 'resumeManual'; ticket: number }
  | { type: 'audition'; source: Exclude<CallSource, {type: 'demo'}>; output: string; mic: string | null; confirmMic: boolean; previewClient?: CallClient | null }
  | { type: 'musicPreferences'; preferences: MusicPreferences }
  | { type: 'playAudition' | 'discardAudition'; ticket: number }
  | { type: 'standby'; mic: string; cable: string; recordingId: string; confirmed: true }
  | { type: 'rehearse' }
  | { type: 'demoCall'; event: 'connect' | 'hangUp' | 'conflict' }
  | { type: 'callShare'; ticket: number; source: CallSource }
  | { type: 'voice'; enabled: boolean; ticket: number }
  | { type: 'shareGroup'; ids: string[]; cable: string | null }
  | { type: 'shareMix'; tracks: Track[]; cable: string | null }
  | ({ type: 'switchSource'; source: CallSource } & Edit)
  | ({ type: 'setTrack'; track: Track } & Edit)
  | { type: 'shareDevice'; id: string; cable: string | null; confirmed: true }
  | { type: 'diagnose'; cable: string | null }
  | { type: 'checkContinuity'; cable: string }
  | { type: 'enhance' | 'callMusic' | 'ducking'; enabled: boolean }
  | { type: 'checkMic'; mic: string; confirmed: true }
  | { type: 'stop' | 'test' | 'mute' | 'unshare' }
  | { type: 'gains'; app: number; mic: number; test: boolean }
  | { type: 'share' | 'mic'; id: string; cable: string | null }

export const emptyStatus = (): Status => ({
  musicClient: null, musicMode: null,
  manualLine: null, manualPause: null,
  audition: null,
  call: null,
  app: null, device: null, members: [], mic: null, cable: null, connecting: false, test: false, testRemaining: 0, testPassed: null,
  tracks: [], revision: 0, manualSession: 0, outputPending: false, micPending: false,
  checking: false, checkRemaining: 0, report: null,
  duckingDb: 0, voiceCheck: null,
  levels: { app: 0, mic: 0, mix: 0, limited: false },
  dropped: 0, gaps: 0, appUnderruns: 0, adjustmentDb: 0, error: null
})

export function adjustmentLabel(db: number) {
  const rounded = Math.round(db * 10) / 10
  return rounded ? (rounded > 0 ? '+' : '') + rounded.toFixed(1) + ' dB' : '0 dB'
}

export function suggestApp(apps: App[], last: string, shortcut = false): string {
  const match = apps.filter(a => a.name === last)
  if (last) return match.length === 1 ? match[0].id : ''
  const playing = apps.filter(a => a.active)
  const players = playing.filter(a => a.player && !a.browser)
  if (players.length === 1) return players[0].id
  return !shortcut && playing.length === 1 ? playing[0].id : ''
}

export function groupCandidates(apps: App[]) {
  return apps.filter(app => !app.browser && app.id !== 'group' && app.id !== 'playback')
}

export function routeSource(s: Status, cable: string | null, source: CallSource): Action | null {
  if (s.manualPause || s.app || s.device || s.checking || s.test || s.call?.demoMusic) return null
  if (s.call) {
    if (s.call.phase !== 'ready' || !s.call.ticket || s.call.simulated !== (source.type === 'demo')) return null
    if (!s.call.simulated && !s.cable) return null
    return { type: 'callShare', ticket: s.call.ticket, source }
  }
  const output = s.mic ? s.cable : cable
  switch (source.type) {
    case 'player': return { type: 'share', id: source.id, cable: output }
    case 'group': return { type: 'shareGroup', ids: source.ids, cable: output }
    case 'mix': return { type: 'shareMix', tracks: source.tracks, cable: output }
    case 'device': return { type: 'shareDevice', id: source.id, cable: output, confirmed: true }
    case 'demo': return null
  }
}

export function editFor(s: Status): Edit | null {
  if (s.manualPause || !s.revision || !s.app && !s.device || s.test || s.checking ||
    s.call && (s.call.simulated || s.call.phase !== 'ready' || !s.call.ticket)) return null
  return { revision: s.revision, ticket: s.call?.ticket ?? null }
}

export function sourceAction(s: Status, edit: Edit | null, cable: string | null, inventory: Inventory, source: CallSource): Action | null {
  if (source.type === 'demo') return null
  if (source.type === 'player' && !inventory.apps.some(a => a.id === source.id)) return null
  if (source.type === 'device' && (!source.confirmed || source.id === (s.cable ?? cable) ||
    !inventory.playback.some(d => d.id === source.id))) return null
  if (source.type === 'mix' || source.type === 'group') {
    const ids = source.type === 'mix' ? source.tracks.map(t => t.id) : source.ids
    const allowed = groupCandidates(inventory.apps)
    if (!ids.length || ids.length > 12 || ids.length !== new Set(ids).size ||
      !ids.every(id => allowed.some(a => a.id === id))) return null
    if (source.type === 'mix') {
      if (source.tracks.some(t => !Number.isInteger(t.volume) || t.volume < 0 || t.volume > 100)) return null
      if (!edit && source.tracks.every(t => !t.muted && t.volume === 100)) return routeSource(s, cable, { type: 'group', ids })
    }
  }
  if (!edit) return routeSource(s, cable, source)
  const current = editFor(s)
  if (current?.revision !== edit.revision || current.ticket !== edit.ticket) return null
  return { type: 'switchSource', ...edit, source }
}

export function voiceAction(s: Status, mic: string, cable: string | null): Action | null {
  if (s.manualPause || s.test || s.checking) return null
  if (s.call) {
    const { phase, ticket, voiceEnabled } = s.call
    if (!voiceEnabled && (!ticket || (phase !== 'waiting' && phase !== 'ready'))) return null
    return { type: 'voice', ticket, enabled: !voiceEnabled }
  }
  if (s.mic) return { type: 'mute' }
  return mic ? { type: 'mic', id: mic, cable: s.app || s.device ? s.cable : cable } : null
}

export function groupAction(active: Status, cable: string | null, apps: App[], selected: string[]): Action | null {
  if (active.app || active.device || active.test || active.checking || !selected.length || selected.length > 12) return null
  const allowed = groupCandidates(apps).map(a => a.id)
  if (new Set(selected).size !== selected.length || selected.some(id => !allowed.includes(id))) return null
  return routeSource(active, cable, { type: 'group', ids: [...selected] })
}

export function deviceAction(active: Status, cable: string | null, devices: Device[], id: string, confirmed: boolean): Action | null {
  const output = active.mic || active.call ? active.cable : cable
  if (!confirmed || !id || id === output || !devices.some(d => d.id === id)) return null
  if (active.app || active.device || active.test || active.checking) return null
  return routeSource(active, cable, { type: 'device', id, confirmed: true })
}

export function suggestedMic(devices: Device[], last: string): string {
  if (last) return devices.find(d => d.id === last)?.id || ''
  return devices.find(d => d.recommended)?.id || devices[0]?.id || ''
}

export function selectedCable(cables: Cable[], saved: string | null): string {
  return cables.find(c => c.id === saved)?.id ?? ''
}

// A missing selection is normal on first run. Only a successful native
// check with no ports and no registered driver can suggest installation.
export function cableHint(data: Pick<Inventory, 'cables' | 'cableSupport'>, checked: boolean, awaitingRestart: boolean) {
  if (!checked) return { state:'checking', message:'正在检查虚拟麦克风…', guide:'正在检查通话设备…' }
  if (data.cables.length) return {
    state:'ready', message:'已找到虚拟麦克风，确认后就能分享',
    guide:'虚拟麦克风已就绪。选择上方的「通话分享」即可使用。'
  }
  if (data.cableSupport === 'incomplete') return {
    state:'incomplete', message:'VB-CABLE 尚未就绪，请检查输入和输出',
    guide:'已发现 VB-CABLE，请检查录音和播放设备是否都已启用，无需重复安装。'
  }
  if (data.cableSupport !== 'missing') return {
    state:'unknown', message:'暂时无法确认 VB-CABLE，请刷新',
    guide:'暂时无法确认 VB-CABLE 的状态。请点「重新检测」，本机试用不受影响。'
  }
  if (awaitingRestart) return {
    state:'restart', message:'暂未发现新设备，安装后请重启电脑',
    guide:'如果已安装 VB-CABLE，请先重启电脑再检查设备。'
  }
  return {
    state:'missing', message:'未检测到 VB-CABLE，可在下方配置',
    guide:'未检测到 VB-CABLE。通话分享需要安装这个虚拟麦克风，本机试用无需安装。'
  }
}

export function percent(raw: string | null, fallback: number) {
  if (!raw || !/^\d{1,3}$/.test(raw)) return fallback
  return Math.min(100, Number(raw))
}

export function resumeTicket(s: Status) {
  if (!s.cable || !s.manualPause || s.call || s.test || s.checking || s.audition) return null
  return s.manualLine?.kind === 'recognized' || s.manualLine?.kind === 'unknown' ? s.manualPause.ticket : null
}

export function stopSharingLabel(s: Status) {
  if (!(s.mic || s.micPending || s.call?.voiceEnabled)) return '停止分享'
  return s.device ? '停止分享系统声音' : '停止分享音乐'
}

// A pause in a song or conversation is not a mute. Show the user's
// effective routes here and leave instantaneous peaks to the two rings.
export function channels(s: Status, appVolume: number, micVolume: number) {
  const mutedGroup = !!s.tracks?.length && s.tracks.every(t => t.muted || !t.volume)
  const music = !!(s.app || s.device || s.call?.demoMusic) && appVolume > 0 && !mutedGroup
  const voice = !!(s.mic || (s.call?.simulated && s.call.voiceEnabled)) && micVolume > 0
  return { music, voice, mutedGroup }
}

export function transmission(s: Status, appVolume: number, micVolume: number) {
  const state = (label: string, tone: 'ready' | 'neutral' | 'alert' = 'neutral') => ({ label, tone })
  const line = s.manualLine
  if (s.call?.simulated) return state('无声演练 · 不发送')
  if (s.test) return state('本机自测')
  if (s.checking || s.audition) return state('本机检测')
  if (line?.kind === 'left') return state(line.client + '已离开', 'alert')
  if (s.manualPause) return state('接入已变化', 'alert')
  if (s.call && s.call.phase !== 'ready') {
    if (['conflict', 'unsupported', 'changed'].includes(s.call.phase)) return state('已暂停转发', 'alert')
    return state('按需待机')
  }
  if (!s.cable) return state('本机检测')
  if (line?.kind === 'multiple') return state('多个会话接入', 'alert')
  if (s.outputPending || s.micPending || s.connecting || (s.call?.voiceEnabled && !s.mic)) return state('正在连接')
  if (line?.kind === 'idle') return state('暂无接入')
  if (!s.call && (!line || line.kind === 'unavailable' || line.kind === 'disconnected')) return state('正在确认接入')
  const client = s.call?.client || (line?.kind === 'recognized' ? line.client : '')
  const { music, voice } = channels(s, appVolume, micVolume)
  const label = voice ? (music ? '正在分享' : '仅发送人声')
    : music ? (s.device ? '仅系统声音' : '仅分享音乐') : '当前静音'
  const tone = !music && !voice ? 'neutral' : client ? 'ready' : 'alert'
  return state(label + (client ? ' · ' + client : ''), tone)
}

export function labelFor(s: Status, appVolume: number, micVolume: number) {
  if (s.manualPause) return '接入已变化，已暂停送声'
  if (s.audition) return '本机试听'
  if (s.outputPending) return '正在连接虚拟声卡'
  if (s.micPending) return s.app || s.device ? '分享中，正在连接麦克风' : '正在连接麦克风'
  if (s.checking && s.voiceCheck) return '正在本机试麦'
  if (s.checking) return '正在检测虚拟麦克风'
  if (s.test) return '混音自测中'
  if (s.call) {
    const c = s.call
    if (c.phase === 'checking') return '正在检查通话设备'
    if (c.phase === 'waiting') return c.simulated ? '等待模拟接通' : '等待通话'
    if (c.phase === 'connecting') return c.simulated ? '模拟接通中' : '正在确认通话输入'
    if (c.phase !== 'ready') return '已暂停转发'
    if (c.simulated) {
      const music = c.demoMusic && appVolume > 0
      const voice = c.voiceEnabled && micVolume > 0
      if (voice) return music ? '人声 + 音乐' : '仅模拟人声'
      return music ? '仅模拟音乐' : '暂无声音'
    }
    if (!s.mic && !s.app && !s.device) return c.voiceEnabled ? '正在连接麦克风' : '麦克风已关'
  }
  const { music: app, voice: mic, mutedGroup } = channels(s, appVolume, micVolume)
  if (s.device && s.connecting) return mic ? '麦克风已开，检查系统声音' : '正在检查系统声音'
  if (s.connecting) return mic ? '麦克风已开，正在接入应用' : '正在连接应用'
  if (app && s.device) return mic ? '系统声 + 麦克风' : '仅系统声音'
  if (app && mic) return '应用声 + 麦克风'
  if (app) return '仅应用声音'
  if (mic) return '仅麦克风'
  if (mutedGroup) return '应用已静音'
  return s.app || s.device || s.mic ? '音量为零' : '等待开始'
}

export function voiceResult(check: VoiceCheck) {
  if (check.togetherMs < 200) return '麦克风信号不足，请检查输入设备和音量'
  if (check.gaps || check.dropped) return '两路已混合，检测到音频中断'
  if (check.limited || check.peak >= 0.97) return '两路已混合，麦克风音量偏高'
  if (check.earlyNoiseMs >= 500) return '开始时已有明显声音，请在安静处复测'
  if (check.duckedMs < 100) return '两路已混合，说话时音乐没有明显降低'
  if (check.longestRecoveryMs >= 400 && check.recoveredMs < 400) return '音乐已恢复，随后又降低了'
  if (check.recoveredMs < 400 && check.lateInputMs >= 800) return '停顿时仍有输入，未确认音乐恢复'
  if (check.recoveredMs < 400) return '音乐已降低，未确认停顿后恢复'
  return '两路混音正常，音乐已降低并恢复'
}

export function meter(value: number) {
  return value > 0 ? Math.min(1, Math.max(0, 1 + 20 * Math.log10(value) / 54)) : 0
}

export function actionFor(active: Status, cable: string | null, selected: string): Action | null {
  if (active.manualPause) {
    const ticket = resumeTicket(active)
    return ticket ? { type: 'resumeManual', ticket } : null
  }
  if (active.test || active.checking) return { type: 'stop' }
  if (active.app || active.device || active.call?.demoMusic) return { type: 'unshare' }
  if (active.call?.simulated) {
    if (active.call.phase === 'waiting') return { type: 'demoCall', event: 'connect' }
    if (active.call.phase === 'conflict') return { type: 'demoCall', event: 'hangUp' }
    return routeSource(active, null, { type: 'demo' })
  }
  if (!selected || selected === 'group' || selected === 'playback') return null
  return routeSource(active, cable, { type: 'player', id: selected })
}

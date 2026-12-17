import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { actionFor, channels, emptyStatus, groupCandidates, labelFor, meter, percent, resumeTicket, selectedCable, stopSharingLabel, suggestApp, suggestedMic, voiceAction } from './policy'
import type { Action, Inventory, Status, LineUse, CableSupport, InstallPhase } from './policy'

import { advanceLevel, silentLevel } from './level'
import { familyFor, parseMusicPreferences } from './sound'
import type { CallClient, MusicMode, MusicPreferences } from './sound'
import { defaultBinding, read, remember, safeBinding, resetPreferences } from './preferences'

export function useAudio() {
  const data = ref<Inventory>({ apps: [], playback: [], microphones: [], cables: [], cableSupport: 'unknown' })
  const installPhase = ref<InstallPhase | null>(null)
  const installNotice = ref('')
  const awaitingRestart = ref(false)
  // Native snapshots are immutable except when clearing a stale error.
  const status = shallowRef(emptyStatus())
  const presented = ref(true)
  const initialSetup = ref(read('cable') !== 'preview')
  const needsSetup = computed(() => initialSetup.value && !cable.value && !running.value)
  const call = computed(() => status.value.call)
  // Native reports the reader, consent token and audio together, even after a tray reveal.
  const lineUse = computed(() => status.value.manualLine ?? null)
  const paused = computed(() => !!status.value.manualPause)
  const approval = computed(() => resumeTicket(status.value))
  const demo = computed(() => !!call.value?.simulated)
  const simulated = computed(() => demo.value || status.value.test)
  const waiting = computed(() => paused.value || !!call.value && call.value.phase !== 'ready')
  const voiceEnabled = computed(() => call.value?.voiceEnabled ?? !!status.value.mic)
  const canToggleVoice = computed(() => !paused.value && (!call.value || !!voiceAction(status.value, mic.value, cable.value || null)))
  const selected = ref('')
  const mic = ref('')
  const cable = ref('')
  const normalApp = ref(percent(read('appVolume'), 40))
  const normalMic = ref(percent(read('micVolume'), 100))
  const testApp = ref(40)
  const testMic = ref(100)
  const volume = (normal: typeof normalApp, test: typeof testApp) => computed({
    get: () => simulated.value ? test.value : normal.value,
    set: (value: number) => {
      if (simulated.value) test.value = value
      else normal.value = value
    }
  })
  const appVolume = volume(normalApp, testApp)
  const micVolume = volume(normalMic, testMic)
  const page = ref<'settings' | 'setup' | 'reset' | 'hotkey' | 'quality' | 'trial' | 'audition' | 'sound' | 'sources' | 'exit' | 'standby' | null>(null)
  const pickerMode = ref<'single' | 'group' | 'playback'>('single')
  const binding = ref(safeBinding(read('binding')))
  const bindingDraft = ref(binding.value)
  const bindingText = computed(() => binding.value.replaceAll('+', ' + '))
  const candidates = computed(() => groupCandidates(data.value.apps))
  const enhanced = ref(false)
  const callMusic = ref(false)
  const musicPreferences = shallowRef<MusicPreferences>({})
  const soundClient = ref<CallClient>('wechat')
  const previewClient = ref<CallClient | null>(null)
  let idleClient: CallClient | null = null
  let idleAt = 0
  watch(cable, () => { idleClient = null })
  const ducking = ref(false)
  const trialStarted = ref(false)
  const trial = computed(() => status.value.checking && !!status.value.voiceCheck)
  const duckingActive = computed(() => sharing.value && !!appVolume.value && status.value.duckingDb >= 0.5)
  const shortcut = ref(false)
  const keyBusy = ref(false)
  const hasChecked = ref(false)
  const lastProblem = ref(0)
  const pending = ref(false)
  const scanning = ref(false)
  const checkedDevices = ref(false)
  const ready = ref(false)
  const error = ref('')
  const silent = () => Array<number>(12).fill(0)
  const history = shallowRef(silent())
  const lastHeard = ref(0)
  const lastVoice = ref(0)
  const reconnect = ref(false)
  const now = ref(Date.now())
  const app = computed(() => data.value.apps.find(a => a.id === selected.value))
  const cableInfo = computed(() => data.value.cables.find(c => c.id === cable.value))
  const sharing = computed(() => !status.value.audition && !!(status.value.app || status.value.device || call.value?.demoMusic))
  const running = computed(() => !!(paused.value || call.value || status.value.mic || sharing.value || status.value.test || status.value.checking))
  const mix = computed(() => channels(status.value, appVolume.value, micVolume.value))
  const mixEnabled = computed(() => status.value.test || mix.value.music || mix.value.voice)
  watch(mixEnabled, on => { if (!on) history.value = silent() })
  const metersVisible = computed(() => presented.value && !page.value && !waiting.value &&
    !status.value.checking && !status.value.audition && !status.value.outputPending)

  function channelMeter(channel: 'app' | 'mic', enabled: () => boolean) {
    let level = silentLevel
    const extent = ref(0)
    watch([status, enabled], ([s, on], [previous]) => {
      const changed = s.test !== previous.test || s.call?.ticket !== previous.call?.ticket ||
        s.manualSession !== previous.manualSession || (channel === 'app'
          ? s.revision !== previous.revision || s.app?.id !== previous.app?.id || s.device?.id !== previous.device?.id
          : s.mic !== previous.mic)
      if (!on || changed) level = silentLevel
      // A gain change or a window reveal alone is not a fresh audio sample.
      if (on && s.levels !== previous.levels) level = advanceLevel(level, s.levels[channel], performance.now())
      extent.value = Math.floor(level.extent)
    })
    return extent
  }
  const musicLevel = channelMeter('app', () => metersVisible.value && appVolume.value > 0 &&
    (status.value.test || (sharing.value && !mix.value.mutedGroup && !status.value.connecting)))
  const voiceLevel = channelMeter('mic', () => metersVisible.value && micVolume.value > 0 &&
    !status.value.micPending && (status.value.test || (voiceEnabled.value && (demo.value || !!status.value.mic))))

  const sending = computed(() => running.value ? !!status.value.cable : !!cable.value)
  const showKey = computed(() => shortcut.value && !waiting.value && !status.value.test &&
    !status.value.checking && (sharing.value || demo.value || (sending.value && app.value?.player)))
  const heading = computed(() => labelFor(status.value, appVolume.value, micVolume.value))
  const button = computed(() => {
    const s = status.value
    if (s.manualPause) {
      if (!approval.value) return lineUse.value?.kind === 'multiple' ? '等待单独接入' : '等待接入'
      if (s.manualPause.withMic) return sharing.value ? '恢复并开麦' : '恢复麦克风'
      return s.device ? '恢复系统声音' : '恢复分享'
    }
    if (status.value.checking) return '停止检测'
    if (status.value.test) return '停止自测'
    if (demo.value) {
      if (call.value?.phase === 'waiting') return '模拟接通'
      if (call.value?.phase === 'conflict') return '回到待机'
      if (waiting.value) return '正在接通'
      return sharing.value ? stopSharingLabel(s) : '开始分享'
    }
    if (waiting.value) return ['conflict', 'unsupported', 'changed'].includes(call.value!.phase) ? '等待虚拟麦克风空闲' : '等待通话接入'
    if (sharing.value) return sending.value ? stopSharingLabel(s) : '停止检测'
    if (selected.value === 'group') return '选择要加入的应用'
    if (selected.value === 'playback') return '选择播放设备'
    return sending.value ? '开始分享' : '开始检测'
  })
  const hint = computed(() => {
    const s = status.value
    if (s.manualPause) {
      const line = s.manualLine
      if (line?.kind === 'multiple') return '已暂停 · 请只保留一个使用虚拟麦克风的录音会话'
      if (line?.kind === 'left' || line?.kind === 'idle') return '已暂停 · 重新接入后，请手动恢复'
      if (!approval.value) return '已暂停 · 正在确认虚拟麦克风的接入情况'
      const who = line?.kind === 'recognized' ? line.client + ' 已接入' : '接入程序未识别'
      return who + (s.device ? ' · 请确认是否恢复系统声音' : ' · 确认后再恢复')
    }
    if (s.audition) return '只在本机试听，不发送到通话'
    if (s.outputPending) return '未送声 · 可随时点「全部停止」取消连接'
    if (s.micPending) return s.checking ? '正在连接，尚未开始计时' : '麦克风尚未接通 · 关闭开关可取消连接'
    if (s.checking && s.voiceCheck) return '真实麦克风已开 · 仅本机试麦，不发送'
    if (s.call) {
      const c = s.call
      if (c.phase === 'checking') return '正在核对虚拟麦克风，未开麦'
      if (c.phase === 'conflict') return c.simulated ? '模拟第二个程序接入，已停止两路声音' : '多个会话正在录音，请全部断开后再连接'
      if (c.phase === 'unsupported') return '接收程序无法识别。请断开后再试或改用手动'
      if (c.phase === 'changed') return '接收方发生变化，请断开后重新连接'
      if (c.phase === 'connecting') return c.simulated ? '正在模拟接通 · 真实麦克风未打开' : '正在确认通话软件是否使用虚拟麦克风'
      if (c.phase === 'waiting') {
        if (c.simulated) return '无声演练 · 不开麦、不采集、不发送'
        return c.voiceEnabled ? '未开麦 · 请在通话软件选择下方的输入设备' : '自动开麦已暂停 · 可随时重新开启'
      }
      if (c.simulated) {
        if (!c.demoMusic) return '点击开始分享，加入模拟音乐'
        if (duckingActive.value) return '模拟人声响起 · 音乐已自动降低'
        return c.voiceEnabled && micVolume.value ? '试试停止分享，观察人声是否继续' : '可随时打开模拟人声 · 不会打开真实麦克风'
      }
      if (c.voiceEnabled && !s.mic) return '正在连接真实麦克风'
      if (!sharing.value) {
        if (!s.mic) return '已停止人声 · 可以只分享音乐'
        return micVolume.value ? '人声送入虚拟麦克风 · 可随时加入音乐' : '人声音量为零 · 麦克风仍在采集'
      }
    }
    if (s.checking) return '仅检测虚拟声卡 · 未打开真实麦克风'
    if (s.test) return '拖动滑块观察变化 · 不播放或发送'
    if (s.testPassed === true) return '本机混音自测通过 · 未开麦，未发送'
    if (s.testPassed === false) return '未同时检测到两路信号，请重新自测'
    if (s.connecting) return '连接完成前可随时停止'
    if (!running.value) return sending.value ? '准备送入虚拟麦克风' : '只显示音量变化，不播放或发送'
    if (lineUse.value?.kind === 'idle') return '还没有程序使用虚拟麦克风，请检查通话输入'
    if (lineUse.value?.kind === 'unavailable') return '正在确认接入 · 暂未送声'
    if (lineUse.value?.kind === 'multiple') return '多个录音会话正在使用虚拟麦克风'
    if (lineUse.value?.kind === 'unknown') return '虚拟麦克风正被其他程序使用，请核对'
    if (now.value - lastProblem.value < 3500) return '检测到断音 · 请在设置里检查通话音频'
    if (s.mic && !micVolume.value) return '人声音量为零 · 麦克风仍在采集'
    if (mix.value.mutedGroup) return '所有应用已静音 · 在「管理」中恢复声音'
    if (sharing.value && !appVolume.value) return '分享音量为零 · 调高滑杆恢复'
    if (sharing.value && appVolume.value && now.value - lastHeard.value > 1600) return s.device ? '暂时没有声音，请确认播放设备' : '暂时没有应用声，请确认正在播放'
    if (s.mic && micVolume.value && now.value - lastVoice.value > 7000) return '麦克风暂时没有输入 · 说话时请看人声唱片外环'
    if (s.levels.limited) return '已限制峰值，可适当调低音量'
    if (duckingActive.value) return '检测到说话声 · 音乐已自动降低'
    // A recognized client is already shown next to the source. This line
    // is reserved for additional notices, e.g. ducking or lost signal.
    if (lineUse.value?.kind === 'recognized' || s.call?.client) return ''
    if (s.cable) return '正在写入虚拟声卡 · 请在通话中确认'
    return '正在本机检测 · 未发送到通话'
  })
  let generation = 0
  let latestRead = 0
  let unlisten: (() => void) | undefined
  let unlistenPresentation: (() => void) | undefined
  let presentationRequest = 0
  let pollId = 0
  let unlistenKey: (() => void) | undefined
  let later: number | undefined
  let closed = false
  let firstScan = true
  let allowSuggestion = true
  let allowMicSuggestion = true
  let nextRefresh = 0
  let gainChanged = false
  let gainRunning = false

  // Keep preflight separate from the live manual-session monitor. An idle
  // sample must never act like a hangup or grant permission to start audio.
  const preflight = shallowRef<LineUse | null>(null)
  const idlePair = computed(() => ready.value && presented.value && !page.value && !running.value &&
    !pending.value && cableInfo.value?.recordingId ? cableInfo.value : null)
  watch([() => idlePair.value?.id, () => idlePair.value?.recordingId], ([id, recordingId], _, cleanup) => {
    preflight.value = null
    if (!id || !recordingId) return
    let disposed = false
    let timer: number | undefined
    let timeout: number | undefined
    cleanup(() => {
      disposed = true
      window.clearTimeout(timer)
      window.clearTimeout(timeout)
    })
    const inspect = async () => {
      if (closed || disposed) return
      timeout = window.setTimeout(() => {
        if (!disposed) preflight.value = { kind: 'unavailable' }
      }, 3000)
      const info = await invoke<LineUse>('inspect_line', { cable: id, recordingId })
        .catch((): LineUse => ({ kind: 'unavailable' }))
      window.clearTimeout(timeout)
      if (closed || disposed || idlePair.value?.id !== id || idlePair.value.recordingId !== recordingId) return
      preflight.value = info
      idleClient = info.kind === 'recognized' ? familyFor(info.client) : null
      idleAt = Date.now()
      timer = window.setTimeout(inspect, info.kind === 'unavailable' || info.kind === 'disconnected' ? 5000 : 2000)
    }
    void inspect()
  }, { flush: 'sync' })

  function accept(s: Status) {
    const newCall = s.call?.ticket !== call.value?.ticket
    const endedDemo = demo.value && !s.call
    const previous = status.value
    if (s.audition || previous.audition) {
      // Auditions never update the user's usual route, source or consent.
      status.value = s
      if (!s.audition) history.value = silent()
      return
    }
    if (page.value === 'sources' && (s.manualPause || newCall || previous.revision !== s.revision ||
      previous.manualSession !== s.manualSession || !!previous.app !== !!s.app || !!previous.device !== !!s.device)) {
      page.value = null
    }
    if (s.error && !s.checking && !s.call && !s.app && !s.device && !s.mic && !previous.checking &&
        /虚拟|暂停过久|输出已断开/.test(s.error)) {
      reconnect.value = true
    } else if (s.app || s.device || s.call || s.mic || !s.error) reconnect.value = false
    const changed = !!s.manualPause !== !!previous.manualPause || newCall || s.call?.demoMusic !== call.value?.demoMusic || s.app?.id !== status.value.app?.id || s.device?.id !== status.value.device?.id || s.test !== status.value.test || s.mic !== status.value.mic
    if (s.manualPause || !running.value || !s.app && !s.device && !s.mic) lastProblem.value = 0
    else if (s.dropped > status.value.dropped || s.gaps > status.value.gaps) lastProblem.value = Date.now()
    if ((s.test || s.call?.simulated) && !simulated.value) {
      testApp.value = 40
      testMic.value = 100
    }
    if (!s.app && status.value.app && s.error && !newCall && !reconnect.value) {
      allowSuggestion = false
      data.value.apps = data.value.apps.filter(a => a.id !== status.value.app?.id)
      selected.value = ''
    }
    if (!s.device && status.value.device) {
      allowSuggestion = false
      selected.value = ''
    }
    if (s.device) selected.value = 'playback'
    if (s.app?.id === 'group') selected.value = 'group'
    if (!s.mic && previous.mic && s.error?.includes('麦克风') && !s.error.includes('虚拟')) {
      allowMicSuggestion = false
      mic.value = ''
    }
    // Native shortcuts can start a player that appeared while in the tray.
    if (s.app && s.app.id !== 'group' && s.app.id !== status.value.app?.id) {
      if (!data.value.apps.some(a => a.id === s.app?.id)) data.value.apps.unshift(s.app)
      selected.value = s.app.id
      remember('lastApp', s.app.name)
    }
    status.value = s
    now.value = Date.now()
    if (s.mic !== previous.mic || s.micPending || s.levels.mic > 0.003) lastVoice.value = now.value
    if (changed || s.levels.app > 0.0001) lastHeard.value = now.value
    if (changed || !running.value || waiting.value || !mixEnabled.value) history.value = silent()
    if (presented.value && !page.value && running.value && !waiting.value && mixEnabled.value) {
      const peak = meter(s.levels.mix)
      if (peak || history.value.some(Boolean)) history.value = [...history.value.slice(1), peak]
    }
    if (endedDemo && firstScan) nextRefresh = 0
  }

  // Refresh an unresolved first-run hint after returning from Windows sound
  // settings, even when a player is already selected. Never open a sheet,
  // change the source or start a stream in response to a focus event.
  function shouldRecheck() {
    return checkedDevices.value && presented.value && !running.value && !pending.value &&
      !installPhase.value && !cable.value &&
      (page.value === 'setup' || (!page.value && needsSetup.value && status.value.testPassed == null))
  }

  async function scan(reason: 'manual' | 'suggest' | 'resume' | 'recheck' = 'manual') {
    if (scanning.value || !isTauri() || status.value.checking || demo.value) return
    const automatic = reason === 'suggest' || reason === 'resume'
    scanning.value = true
    nextRefresh = Date.now() + 3500
    if (!automatic && !firstScan) error.value = ''
    try {
      const fresh = await invoke<Inventory>('scan')
      if (closed || demo.value || page.value === 'standby') return
      if (reason === 'resume') {
        if (!shouldRecheck()) return
        data.value = {...data.value, playback:fresh.playback, cables:fresh.cables, cableSupport:fresh.cableSupport, warning:fresh.warning}
        if (page.value === 'setup' && !fresh.cables.length) installNotice.value = ''
        if (fresh.cables.length) awaitingRestart.value = false
        return
      }
      if (automatic && (pending.value || (running.value && !call.value) || selected.value || (page.value && page.value !== 'setup'))) return
      if (status.value.app && status.value.app.id !== 'group' && !fresh.apps.some(a => a.id === status.value.app?.id)) fresh.apps.unshift(status.value.app)
      for (const current of status.value.members) if (!fresh.apps.some(a => a.id === current.id)) fresh.apps.push(current)
      if (status.value.device && !fresh.playback.some(d => d.id === status.value.device?.id)) fresh.playback.push(status.value.device)
      data.value = fresh
      checkedDevices.value = true
      if (page.value === 'setup' && !installPhase.value) {
        if (fresh.cables.length && awaitingRestart.value) installNotice.value = '设备已就绪。请核对通话软件的麦克风和扬声器。'
        else installNotice.value = ''
      }
      if (fresh.cables.length || reason === 'recheck') awaitingRestart.value = false
      const startup = firstScan
      if (selected.value !== 'group' && selected.value !== 'playback' && !fresh.apps.some(a => a.id === selected.value)) {
        // Never silently switch to a new PID when the selected process disappears.
        if (selected.value) allowSuggestion = false
        selected.value = allowSuggestion ? suggestApp(fresh.apps, read('lastApp') || '', shortcut.value) : ''
      }
      if (!paused.value && !call.value && !status.value.mic && !fresh.microphones.some(d => d.id === mic.value)) {
        if (mic.value) allowMicSuggestion = false
        mic.value = allowMicSuggestion ? suggestedMic(fresh.microphones, read('mic') || '') : ''
      }
      if (startup) {
        cable.value = selectedCable(fresh.cables, read('cable'))
      } else if (!running.value && !fresh.cables.some(c => c.id === cable.value)) {
        cable.value = ''
      }
      firstScan = false
      if (!automatic && !running.value) {
        if (status.value.error) status.value = { ...status.value, error: null }
        reconnect.value = false
      }
    } catch (e) {
      if (closed || (reason === 'resume' && !shouldRecheck())) return
      checkedDevices.value = true
      // Do not keep an obsolete ready or missing hint. Leave any active
      // stream alone and show detailed errors only in the requested view.
      if (!running.value && !cable.value) data.value = {...data.value, cables:[], cableSupport:'unknown'}
      if (reason !== 'resume' && (page.value || !needsSetup.value)) error.value = String(e)
      if (page.value === 'setup') installNotice.value = ''
    } finally { scanning.value = false }
  }

  async function send(action: Action) {
    if (pending.value || !isTauri()) return false
    const wasIdle = !running.value || waiting.value
    pending.value = true
    generation++
    error.value = ''
    try {
      let result = await invoke<Status>('control', { action })
      if (result.audition && (!presented.value || document.visibilityState === 'hidden' || page.value !== 'audition')) {
        result = await invoke<Status>('control', { action: { type: 'discardAudition', ticket: result.audition.ticket } })
      }
      accept(result)
      if (wasIdle && running.value && !waiting.value && presented.value && ready.value) {
        // Pick up the first meter snapshot without waiting out the idle interval.
        const id = ++pollId
        window.clearTimeout(later)
        later = window.setTimeout(() => poll(id), 55)
      }
      if (action.type === 'standby') remember('mic', action.mic)
      return true
    } catch (e) {
      error.value = String(e)
      if (action.type === 'switchSource' || action.type === 'resumeManual') {
        try {
          const fresh = await invoke<Status>('status')
          accept(fresh)
          if (fresh.error) error.value = fresh.error
        } catch { /* The regular poll retries. */ }
      }
      return false
    } finally { pending.value = false }
  }

  async function updateGains() {
    gainChanged = true
    if (gainRunning || !isTauri()) return
    gainRunning = true
    try {
      while (gainChanged) {
        gainChanged = false
        await invoke('control', { action: { type: 'gains', app: appVolume.value, mic: micVolume.value, test: simulated.value } })
      }
    } catch (e) { error.value = String(e) }
    finally { gainRunning = false }
  }

  watch(() => !status.value.micPending && !status.value.checking ? status.value.mic : null, id => {
    if (id) remember('mic', id)
  })

  watch([normalApp, normalMic], () => {
    remember('appVolume', String(normalApp.value))
    remember('micVolume', String(normalMic.value))
    void updateGains()
  })
  watch([testApp, testMic], () => { if (simulated.value) void updateGains() })

  function routeChanged() {
    initialSetup.value = !!cable.value
    remember('cable', cable.value || 'preview')
  }

  function preview() {
    if (pending.value || scanning.value || running.value || cable.value) return
    routeChanged()
    page.value = null
  }

  async function simulate(type: 'rehearse' | 'test') {
    if (page.value !== 'settings' || running.value || !ready.value || pending.value) return
    if (await send({ type })) page.value = null
  }

  function reviewStandby() {
    error.value = ''
    if (!mic.value || !cableInfo.value?.recordingId || !data.value.microphones.some(m => m.id === mic.value)) {
      page.value = 'settings'
      error.value = '请先选好真实麦克风和通话输出。'
      return
    }
    page.value = 'standby'
  }

  async function arm() {
    const pair = cableInfo.value
    if (page.value !== 'standby' || running.value || !pair || !mic.value || scanning.value) return
    if (await send({ type: 'standby', mic: mic.value, cable: pair.id, recordingId: pair.recordingId, confirmed: true })) page.value = null
  }

  async function background() {
    if (pending.value || status.value.checking || status.value.test) return
    try {
      page.value = null
      await invoke('hide_to_tray')
      void onVisible()
    } catch {
      error.value = '无法收起到托盘，窗口已保留。'
    }
  }

  async function enhance() {
    const enabled = !enhanced.value
    if (await send({ type: 'enhance', enabled })) {
      enhanced.value = enabled
      remember('enhanced', String(enabled))
    }
  }

  function openSound() {
    if (pending.value || simulated.value || status.value.checking || !callMusic.value) return
    const recent = !running.value && Date.now() - idleAt < 15000 ? idleClient : null
    soundClient.value = status.value.musicClient || recent || 'wechat'
    error.value = ''
    page.value = 'sound'
  }

  function auditionPage(client: CallClient | null = null) {
    if (pending.value || running.value || !ready.value || scanning.value) return
    previewClient.value = client
    error.value = ''
    page.value = 'audition'
  }

  async function changeMode(mode: MusicMode | null) {
    if (pending.value || simulated.value || !callMusic.value || page.value !== 'sound') return
    const client = soundClient.value
    const preferences = { ...musicPreferences.value }
    if (mode) preferences[client] = mode
    else delete preferences[client]
    if (await send({type:'musicPreferences', preferences})) {
      musicPreferences.value = preferences
      remember('musicPreferences', JSON.stringify(preferences))
    }
  }

  async function optimize() {
    const enabled = !callMusic.value
    if (await send({ type: 'callMusic', enabled })) {
      callMusic.value = enabled
      remember('callMusic', String(enabled))
    }
  }

  async function setDucking(enabled: boolean) {
    if (await send({ type: 'ducking', enabled })) {
      ducking.value = enabled
      remember('ducking', String(enabled))
    }
  }

  function trialPage() {
    if (running.value || pending.value || !mic.value) return
    error.value = ''
    trialStarted.value = false
    page.value = 'trial'
  }

  async function startTrial() {
    if (page.value !== 'trial' || pending.value || running.value || trialStarted.value
      || !mic.value || !data.value.microphones.some(d => d.id === mic.value)) return
    trialStarted.value = await send({ type: 'checkMic', mic: mic.value, confirmed: true })
    if (trial.value && (!presented.value || document.visibilityState === 'hidden')) await send({ type: 'stop' })
  }

  async function configureKey(enabled: boolean, next: string) {
    if (keyBusy.value) return false
    keyBusy.value = true
    error.value = ''
    try {
      if (enabled && !unlistenKey) {
        unlistenKey = await listen<string | null>('share-shortcut', event => {
          if (closed || !shortcut.value) return
          error.value = event.payload || ''
          void refreshStatus(true)
        })
      }
      await invoke('set_share_shortcut', { enabled, binding: next })
      shortcut.value = enabled
      binding.value = next
      remember('shortcut', String(enabled))
      remember('binding', next)
      return true
    } catch (e) {
      if (!shortcut.value) remember('shortcut', 'false')
      error.value = String(e)
      return false
    } finally { keyBusy.value = false }
  }

  function toggleShortcut() {
    return configureKey(!shortcut.value, binding.value)
  }

  function editKey() {
    bindingDraft.value = binding.value
    error.value = ''
    page.value = 'hotkey'
  }

  async function saveKey() {
    if (await configureKey(shortcut.value, safeBinding(bindingDraft.value))) page.value = 'settings'
  }

  async function restoreDefaults() {
    if (running.value || pending.value || scanning.value || keyBusy.value || page.value !== 'reset') return
    if (!await configureKey(false, defaultBinding)) return
    if (enhanced.value) await enhance()
    if (!callMusic.value) await optimize()
    if (!ducking.value) await setDucking(true)
    if (enhanced.value || !callMusic.value || !ducking.value) return
    if (!await send({type:'musicPreferences', preferences:{}})) return
    musicPreferences.value = {}
    resetPreferences()
    allowSuggestion = allowMicSuggestion = true
    normalApp.value = 40
    normalMic.value = 100
    selected.value = suggestApp(data.value.apps, '')
    mic.value = suggestedMic(data.value.microphones, '')
    cable.value = ''
    initialSetup.value = true
    error.value = ''
    page.value = 'settings'
  }

  function setup() {
    page.value = 'setup'
    installNotice.value = ''
    void scan()
  }

  async function installCable() {
    if (!ready.value || page.value !== 'setup' || running.value || pending.value || scanning.value ||
        data.value.cables.length || data.value.cableSupport !== 'missing' || awaitingRestart.value) return
    pending.value = true
    generation++
    error.value = installNotice.value = ''
    installPhase.value = 'check'
    let off: (() => void) | undefined
    let failure = ''
    let result: CableSupport | undefined
    try {
      off = await listen<InstallPhase>('cable-progress', e => {
        if (closed || !installPhase.value) return
        if (installPhase.value === 'cancelling' && ['check', 'download', 'verify'].includes(e.payload)) {
          // An early cancel can reach IPC before the worker acquired its guard.
          void invoke('cancel_cable').catch(() => {})
          return
        }
        installPhase.value = e.payload
      })
      if (closed || page.value !== 'setup' || installPhase.value !== 'check') {
        failure = '已取消'
        return
      }
      result = await invoke<CableSupport>('install_cable', { confirmed: true })
    } catch (e) { failure = String(e) }
    finally {
      off?.()
      if (!closed) {
        installPhase.value = 'refresh'
        await scan()
        installPhase.value = null
        pending.value = false
        if (data.value.cables.length) {
          awaitingRestart.value = false
          installNotice.value = '通话组件已就绪。请在通话软件中核对下方两项。'
        } else if (failure) {
          if (failure.includes('取消')) installNotice.value = '已取消，没有开启分享或麦克风。'
          else error.value = failure
        } else if (result) {
          awaitingRestart.value = data.value.cableSupport === 'missing'
        }
      }
    }
  }

  async function cancelInstall() {
    if (!installPhase.value || !['check', 'download', 'verify'].includes(installPhase.value)) return
    installPhase.value = 'cancelling'
    await invoke('cancel_cable').catch(() => {})
  }

  async function soundSettings() {
    try { await invoke('open_sound_settings') }
    catch { error.value = '请在 Windows 设置中打开「系统 → 声音」。' }
  }

  function chooseCable(id: string) {
    if (pending.value || running.value || scanning.value || id && !data.value.cables.some(c => c.id === id)) return
    cable.value = id
    routeChanged()
    page.value = null
  }

  // Publish only changes to the intended source/route, never each meter tick.
  // Null blocks new starts in dialogs and during commands. If the previous
  // source disappeared, ask the user to pick again rather than switching.
  watch([shortcut, ready, page, pending, selected, cable, paused, demo, () => !!call.value, () => status.value.test,
    () => status.value.checking], () => {
    if (!shortcut.value || closed) return
    const blocked = !ready.value || paused.value || page.value || pending.value || status.value.test || status.value.checking
    const target = blocked ? null : {
      cable: cable.value, selected: selected.value, standby: !!call.value,
      demo: demo.value, suggest: allowSuggestion, last: read('lastApp') || ''
    }
    void invoke('share_target', { target }).catch(async () => {
      if (shortcut.value) await toggleShortcut()
      error.value = '无法更新快捷键，请重新设置。'
    })
  })

  function checkPage() {
    hasChecked.value = false
    page.value = 'quality'
  }

  async function diagnose(extended = false) {
    if (page.value !== 'quality' || pending.value) return
    if (status.value.checking) {
      hasChecked.value = false
      await send({ type: 'stop' })
    } else if (!running.value) {
      const pair = cableInfo.value
      if (extended && (!pair || !status.value.report || status.value.report.simulated || !hasChecked.value)) return
      hasChecked.value = false
      hasChecked.value = await send(extended && pair
        ? { type: 'checkContinuity', cable: pair.id }
        : { type: 'diagnose', cable: pair?.id ?? null })
    }
  }

  async function dismiss() {
    if (installPhase.value) {
      await cancelInstall()
      return
    }
    if ((pending.value || keyBusy.value) && page.value !== 'settings') return
    if (page.value === 'hotkey' || page.value === 'reset' || page.value === 'sound') {
      error.value = ''
      page.value = 'settings'
      return
    }
    if (page.value === 'audition') {
      const clip = status.value.audition
      if (clip && !await send({type: 'discardAudition', ticket: clip.ticket})) return
      error.value = ''
      page.value = previewClient.value ? 'sound' : 'settings'
      previewClient.value = null
    } else if (page.value === 'quality' || page.value === 'trial') {
      if (pending.value) return
      if (status.value.checking && !await send({ type: 'stop' })) return
      page.value = 'settings'
    } else page.value = null
  }

  function changeSource() {
    if (pending.value || simulated.value || waiting.value || status.value.checking) return
    pickerMode.value = selected.value === 'group' || selected.value === 'playback' ? selected.value : 'single'
    error.value = ''
    page.value = 'sources'
    if (sharing.value) void scan()
  }

  function primary() {
    if (paused.value && (!presented.value || page.value || !approval.value)) return
    if (!demo.value && !waiting.value && !sharing.value && !status.value.test && !status.value.checking &&
        (selected.value === 'group' || selected.value === 'playback')) return changeSource()
    const action = actionFor(status.value, cable.value || null, selected.value)
    if (action) void send(action)
  }

  function toggleMic() {
    if (paused.value) return
    const action = voiceAction(status.value, mic.value, cable.value || null)
    if (action) void send(action)
    else if (!call.value && !status.value.test && !status.value.checking) page.value = 'settings'
  }

  async function refreshStatus(force = false) {
    if (closed || pending.value || (!force && (!running.value || !presented.value))) return
    const token = generation
    const read = ++latestRead
    try {
      const result = await invoke<Status>('status')
      if (!closed && !pending.value && token === generation && read === latestRead) accept(result)
    } catch (e) {
      if (token === generation && read === latestRead) error.value = String(e)
    }
  }

  // A hidden WebView2 can still report document.visibilityState === 'visible'.
  // Leave routing, hangup detection, hotkeys and tray stop in native code.
  // Only a reveal or an explicit user action needs a new UI snapshot.
  async function onVisible() {
    const id = ++presentationRequest
    const showing = document.visibilityState === 'visible' &&
      await invoke<boolean>('window_presented').catch(() => true)
    if (closed || id !== presentationRequest) return
    if (!showing) {
      presented.value = false
      pollId++
      latestRead++
      window.clearTimeout(later)
      if (trial.value) void send({ type: 'stop' })
      const clip = status.value.audition
      if (clip) void send({ type: 'discardAudition', ticket: clip.ticket })
      return
    }
    if (!presented.value) {
      presented.value = true
      history.value = silent()
      lastHeard.value = lastVoice.value = Date.now()
      void poll(++pollId, true)
    } else if (ready.value && (running.value || shortcut.value)) void refreshStatus(true)
    if (shouldRecheck()) void scan('resume')
  }

  async function poll(id: number, force = false) {
    await refreshStatus(force)
    if (closed || id !== pollId || !presented.value) return
    if (allowSuggestion && (!running.value || (call.value && !demo.value && !sharing.value)) && !pending.value && !page.value && !selected.value && !scanning.value
      && !status.value.error && !error.value && Date.now() >= nextRefresh
      && document.activeElement?.id !== 'application') {
      void scan('suggest')
    }
    const liveMeters = running.value && !waiting.value &&
      (!page.value || page.value === 'trial' || page.value === 'audition' || page.value === 'sources')
    later = window.setTimeout(() => poll(id), liveMeters ? 85 : 250)
  }

  async function closeWindow() {
    try { await getCurrentWindow().close() }
    catch { error.value = '无法关闭窗口。可用托盘菜单停止并退出。' }
  }

  async function minimize() {
    try { await getCurrentWindow().minimize() }
    catch { error.value = '无法最小化窗口。' }
  }

  async function guide() {
    try { await invoke('open_cable_guide') }
    catch { error.value = '请在浏览器打开 vb-audio.com/Cable/' }
  }

  async function quit() {
    if (await send({type: 'stop'})) {
      try { await getCurrentWindow().destroy() }
      catch { page.value = null; error.value = '采集已停止，可直接关闭窗口。' }
    }
  }

  onMounted(async () => {
    if (!isTauri()) {
      error.value = '请运行 SameHear 桌面程序以使用 Windows 音频。'
      return
    }
    try {
      unlisten = await getCurrentWindow().onCloseRequested(event => {
        if (installPhase.value) {
          event.preventDefault()
          void cancelInstall()
          return
        }
        if (!pending.value && call.value) {
          event.preventDefault()
          void background()
          return
        }
        if ((page.value === 'quality' || page.value === 'trial' || page.value === 'audition') && (pending.value || status.value.checking)) {
          event.preventDefault()
          if (!pending.value) void quit()
          return
        }
        if (pending.value || (running.value && !status.value.test)) {
          event.preventDefault()
          page.value = 'exit'
        }
      })
    } catch { error.value = '关闭窗口前请先停止音频。' }
    // A webview reload is never an instruction to start or retain a capture.
    if (!await send({ type: 'stop' })) return
    await updateGains()
    const preferences = parseMusicPreferences(read('musicPreferences'))
    if (Object.keys(preferences).length && await send({type:'musicPreferences', preferences})) {
      musicPreferences.value = preferences
    }
    if (read('enhanced') === 'true') await enhance()
    if (read('callMusic') !== 'false') await optimize()
    else await send({ type: 'callMusic', enabled: false })
    await setDucking(read('ducking') !== 'false')
    // Reloading must revoke any old target before restoring the preference.
    try { await invoke('set_share_shortcut', { enabled: false }) }
    catch (e) { error.value = String(e) }
    if (read('shortcut') === 'true') await toggleShortcut()
    // In-memory tests are available even if Windows can't list audio sessions.
    ready.value = true
    document.addEventListener('visibilitychange', onVisible)
    window.addEventListener('focus', onVisible)
    try {
      unlistenPresentation = await listen('presentation-changed', () => { void onVisible() })
    } catch { /* On focus and visibility changes we still query the native state. */ }
    await onVisible()
    if (closed) return
    void scan()
    if (presented.value) void poll(++pollId)
  })

  onUnmounted(() => {
    closed = true
    unlisten?.()
    unlistenKey?.()
    unlistenPresentation?.()
    document.removeEventListener('visibilitychange', onVisible)
    window.removeEventListener('focus', onVisible)
    window.clearTimeout(later)
  })

  return { data, status, selected, mic, cable, presented, preflight, closeWindow, minimize, needsSetup, preview, simulate, appVolume, micVolume, page, pending, scanning, checkedDevices, ready, error, history, mixEnabled, musicLevel, voiceLevel,
    demo, simulated, call, paused, approval, waiting, voiceEnabled, canToggleVoice, reviewStandby, arm, background,
    enhanced, enhance, hasChecked, diagnose, checkPage, dismiss, candidates, pickerMode, changeSource,
    musicPreferences, changeMode, openSound, soundClient, previewClient, auditionPage,
    callMusic, optimize, shortcut, showKey, keyBusy, toggleShortcut,
    ducking, setDucking, trialPage, trial, trialStarted, startTrial, lineUse,
    sharing, binding, bindingText, bindingDraft, editKey, saveKey, restoreDefaults,
    reconnect, setup, chooseCable, lastVoice, lastHeard, now,
    installPhase, installNotice, awaitingRestart, installCable, cancelInstall, soundSettings,
    app, cableInfo, running, sending, heading, button, hint, scan, send, routeChanged, primary, toggleMic, guide, quit }
}

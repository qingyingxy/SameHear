<script setup lang="ts">
import { computed, ref, watch, nextTick } from 'vue'
import {
  ArrowRightLeft, AudioLines, ChevronRight, CircleHelp, Headphones, Info,
  Mic, MicOff, Play, Radio, RefreshCw, Settings, Square, X, Minus,
  Phone, PhoneOff, PanelBottomClose, RotateCcw, SlidersHorizontal, ClipboardList, Cable
} from 'lucide-vue-next'
import { useAudio } from './useAudio'
import { adjustmentLabel, cableHint, transmission } from './policy'
import Waveform from './Waveform.vue'
import StationCat from './StationCat.vue'
import Audition from './Audition.vue'
import MusicPreferences from './MusicPreferences.vue'
import { familyNames, modeNames, previewMode } from './sound'
import SourceMenu from './SourceMenu.vue'
import VolumeSlider from './VolumeSlider.vue'
import SourcePicker from './SourcePicker.vue'
import Setup from './Setup.vue'
import { defaultBinding } from './preferences'
import { repair, reportText } from './feedback'
import { version } from '../package.json'
import SoundCheck from './SoundCheck.vue'
import VoiceTrial from './VoiceTrial.vue'

const {
  data, status, selected, mic, cable, closeWindow, minimize, needsSetup, preview, simulate, presented, preflight, appVolume, micVolume, page, pending,
  scanning, checkedDevices, ready, error, history, mixEnabled, musicLevel, voiceLevel, app, cableInfo, running, sending, heading,
  button, hint, scan, send, routeChanged, primary, toggleMic, guide, quit,
  enhanced, enhance, hasChecked, diagnose, checkPage, dismiss, candidates, pickerMode, changeSource,
  callMusic, optimize, shortcut, showKey, keyBusy, toggleShortcut,
  musicPreferences, changeMode, openSound, soundClient, previewClient, auditionPage,
  ducking, setDucking, trialPage, trial, trialStarted, startTrial, lineUse,
  sharing, binding, bindingText, bindingDraft, editKey, saveKey, restoreDefaults,
  reconnect, setup, chooseCable, lastHeard, lastVoice, now,
  installPhase, installNotice, awaitingRestart, installCable, cancelInstall, soundSettings,
  demo, simulated, call, paused, approval, waiting, voiceEnabled, canToggleVoice, reviewStandby, arm, background
} = useAudio()
const modal = ref<HTMLDialogElement>()
const currentSound = computed(() => {
  if (!callMusic.value) return '已关闭 · 保留原来的音色和声道'
  const { musicClient, musicMode } = status.value
  if (!musicMode) return '自动适配微信、QQ、Discord 和 Oopz'
  return (musicClient ? familyNames[musicClient] : '通用') + ' · ' + modeNames[musicMode]
})
const hasAudio = computed(() => !paused.value && (status.value.test || sharing.value || status.value.checking))
// Recreate controls when their meaning changes. A mouse-down aimed at an
// unmute in a rehearsal must never finish as a click on a physical mic.
const controlKey = computed(() => {
  if (call.value) return 'call-' + call.value.ticket
  if (status.value.test || status.value.checking) return 'test'
  if (paused.value) return 'resume-' + (approval.value ?? 'waiting')
  return sending.value ? 'manual-' + status.value.manualSession : 'preview'
})
const mode = computed(() => transmission(status.value, appVolume.value, micVolume.value))
const micName = computed(() => data.value.microphones.find(m => m.id === mic.value)?.name || '请先选择麦克风')
const cableLabel = (name: string) => name.replace(/\s*\(VB-Audio Virtual Cable\)$/i, '') || name
const duplicates = computed(() => {
  const names = data.value.apps.map(a => a.name)
  return new Set(names.filter((n, i) => names.indexOf(n) !== i))
})
const sourceName = computed(() => {
  if (selected.value === 'group') return status.value.members?.map(a => a.name).join(' + ') || '多选应用'
  if (selected.value === 'playback') return status.value.device?.name || '系统声音'
  if (app.value) return app.value.name + (duplicates.value.has(app.value.name) ? ' (' + app.value.pid + ')' : '')
  if (scanning.value) return '正在查找应用…'
  return data.value.apps.length ? '选择正在播放的应用' : '请先播放音乐'
})
const message = computed(() => error.value || status.value.error || (simulated.value ? '' : data.value.warning))
const allowPrimary = computed(() => {
  if (!ready.value || pending.value) return false
  if (paused.value) return !!approval.value && presented.value && !page.value
  if (needsSetup.value) return !scanning.value
  if (demo.value) return ['waiting', 'ready', 'conflict'].includes(call.value!.phase)
  return hasAudio.value || (!waiting.value && !scanning.value && (!!app.value || selected.value === 'group' || selected.value === 'playback'))
})
const routeHint = computed(() => {
  const use = preflight.value
  if (!use || status.value.testPassed != null || running.value || !sending.value) return null
  if (use.kind === 'recognized') return {type:'ready', message: use.client + '已接入'}
  if (use.kind === 'multiple') return {type:'alert', message: '多个录音会话已接入，分享前请核对'}
  if (use.kind === 'unknown') return {type:'alert', message: '有未识别的程序正在使用虚拟麦克风'}
  if (use.kind === 'disconnected') return {type:'alert', message:'虚拟线已变化，请点下方通话输入重新检查'}
  if (use.kind === 'unavailable') return {type:'alert', message:'暂时无法确认接入情况，请核对通话输入'}
  if (!selected.value) return {type:'idle', message: data.value.apps.length
    ? '暂无接入 · 播放音乐后选择分享来源' : '暂无接入 · 播放音乐后刷新来源'}
  return {type:'idle', message:'暂无接入'}
})
const deviceHint = computed(() => cableHint(data.value, checkedDevices.value, awaitingRestart.value))
const showDeviceHint = computed(() => needsSetup.value && status.value.testPassed == null)
const monitorText = computed(() => {
  if (routeHint.value) return routeHint.value.message
  if (running.value || status.value.testPassed != null) return hint.value
  if (showDeviceHint.value) return deviceHint.value.message
  if (!sending.value) return '仅在本机'
  if (!selected.value) return data.value.apps.length ? '播放音乐，再点应用名选择来源' : '播放音乐后，点来源旁的刷新按钮'
  if (selected.value === 'group') return '选择想分享的应用，可分别调节音量'
  if (selected.value === 'playback') return '整个设备的声音都会分享，包括通知和通话'
  return '点击开始分享，将声音送入虚拟麦克风'
})
const liveClient = computed(() => mode.value.tone === 'ready')
const clientHint = '检测到程序正在使用虚拟麦克风，试麦时也会显示接入。'
const showIdleTip = computed(() => routeHint.value?.type === 'idle' && !!selected.value)
const inlineStatus = computed(() => routeHint.value?.type === 'ready' || showIdleTip.value
  || (!running.value && !needsSetup.value && !sending.value && status.value.testPassed == null))
const dialogTitle = computed(() => {
  if (page.value === 'exit') return '停止音频并退出？'
  if (page.value === 'standby') return '允许按需开麦？'
  if (page.value === 'quality') return '通话音频检测'
  if (page.value === 'trial') return '本机试麦'
  if (page.value === 'sound') return '按通话软件调整'
  if (page.value === 'audition') return '本机混音试听'
  if (page.value === 'sources') return sharing.value ? '管理分享来源' : pickerMode.value === 'playback' ? '整个播放设备' : '选择应用声音'
  if (page.value === 'setup') return '接入语音通话'
  if (page.value === 'hotkey') return '更改分享快捷键'
  if (page.value === 'reset') return '恢复默认设置？'
  return '设置'
})
const keyOptions = [...Array.from({ length: 11 }, (_, i) => 'F' + (i + 1)), ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789']
const shortcutKeys = computed(() => binding.value.replace('Ctrl', 'Control'))
const draftPrefix = computed({
  get: () => bindingDraft.value.slice(0, bindingDraft.value.lastIndexOf('+')),
  set: (val: string) => { bindingDraft.value = val + '+' + draftKey.value }
})
const draftKey = computed({
  get: () => bindingDraft.value.split('+').at(-1)!,
  set: (val: string) => { bindingDraft.value = draftPrefix.value + '+' + val }
})
const sections = ['设备', '偏好', '测试'] as const
const sectionIcons = { 设备:Headphones, 偏好:SlidersHorizontal, 测试:AudioLines }
const currentSection = ref<typeof sections[number]>('设备')
const copyResult = ref('')
const fallbackText = ref('')
const fix = computed(() => repair(status.value, data.value, lineUse.value, !!appVolume.value && now.value - lastHeard.value > 2500,
  !!micVolume.value && now.value - lastVoice.value > 7000, reconnect.value))
async function copyReport() {
  const text = reportText(version, status.value, lineUse.value, ducking.value, sending.value)
  try {
    await navigator.clipboard.writeText(text)
    copyResult.value = '已复制诊断摘要'
  } catch {
    fallbackText.value = text
    await nextTick()
    modal.value?.querySelector('textarea')?.select()
  }
}
async function resolveIssue() {
  switch (fix.value?.link) {
    case 'setup': case 'input': return setup()
    case 'sources': return changeSource()
    case 'stop': await send({type:'stop'}); page.value = null; return
    case 'mic': await scan(); document.getElementById('device')?.scrollIntoView({block:'center'}); return
    case 'reselect': await scan(); page.value = null; await nextTick(); document.getElementById('application')?.focus(); return
    case 'refresh': return scan()
  }
}
watch(page, (value, previous) => {
  if (value === 'settings' && (!previous || previous === 'setup')) currentSection.value = '设备'
  copyResult.value = fallbackText.value = ''
  if (modal.value) modal.value.scrollTop = 0
  if (value && !modal.value?.open) modal.value?.showModal()
  else if (value) modal.value?.querySelector('button')?.focus()
  else modal.value?.close()
}, { flush: 'post' })
</script>

<template>
  <main class="shell" :class="{ issue: !!message }" :data-presented="presented">
    <header class="row" data-tauri-drag-region>
      <div class="brand" data-tauri-drag-region>
        <svg viewBox="0 0 34 24" fill="none" stroke="currentColor" stroke-linecap="round" aria-hidden="true">
          <path d="M4 17C-1 5 12-2 18 7c3 5 1 12-4 14M30 7c5 12-8 20-14 10C13 12 15 5 20 3"/>
        </svg>SameHear
      </div>
      <div class="tools">
        <button class="icon-button" type="button" aria-label="设备与通话设置" title="设备与通话设置" :disabled="demo || status.test || status.checking" @click="page = 'settings'">
          <Settings :size="18" />
        </button>
        <i></i>
        <button class="icon-button" aria-label="收起到托盘" title="收起到托盘，保持当前状态"
          :disabled="!ready || pending || status.checking || status.test" @click="background"><PanelBottomClose :size="17"/></button>
        <button class="icon-button" aria-label="最小化" title="最小化" @click="minimize"><Minus :size="18"/></button>
        <button class="icon-button close-window" aria-label="关闭窗口" :title="call ? '收起到托盘' : '关闭窗口'" @click="closeWindow"><X :size="19"/></button>
      </div>
    </header>

    <section class="monitor" :class="{ live: running && !waiting, demo, unattended: paused }" aria-label="本机混音状态">
      <Waveform :history="history" :sharing="sharing" :music="status.levels.app"
        :style="{ '--music-position': appVolume / 100, '--voice-position': micVolume / 100 }" :presented="presented && !page"
        :active="mixEnabled && running && !waiting && !status.outputPending && !status.micPending" />
      <h1 class="status-heading" aria-live="polite">{{ needsSetup ? '准备分享音乐' : heading }}</h1>
      <div class="station">
        <div class="source-row">
          <div v-if="simulated" class="virtual-source">{{ heading }}</div>
          <div v-else class="source-choice">
            <SourceMenu v-model="selected" :apps="data.apps" :title="sourceName"
              :label="sending || needsSetup ? '分享来源' : '检测来源'"
              :group="!!candidates.length" :playback="!!data.playback.length"
              :disabled="pending || hasAudio || paused" :presented="presented && !page"/>
            <button v-if="sharing && !paused" class="text swap-source" :disabled="pending" @click="changeSource">
              <ArrowRightLeft :size="14" />{{ status.app?.id === 'group' ? '管理' : '切换' }}
            </button>
            <button v-else-if="!paused" class="icon-button refresh" title="刷新应用和设备" aria-label="刷新"
              :disabled="scanning || pending || hasAudio" @click="scan()">
              <RefreshCw :size="15" :class="{ spin: scanning }" />
            </button>
          </div>
          <button v-if="demo" class="text end-all" :disabled="pending" @click="send({ type: 'stop' })">
            <Square :size="12" />结束演练
          </button>
          <span v-else-if="status.test" class="countdown small">{{ status.testRemaining }} 秒后自动停止</span>
          <span v-else-if="running" class="mode" :class="mode.tone"
            role="status" :title="liveClient ? clientHint : undefined"><i aria-hidden="true"></i>{{ mode.label }}</span>
          <p v-else-if="inlineStatus" role="status" :class="routeHint ? ['route-hint', routeHint.type] : ''"
            :title="routeHint?.type==='ready' ? clientHint : undefined"><i aria-hidden="true"></i>{{ monitorText }}</p>
        </div>
        <div class="notices">
          <p v-if="!inlineStatus && monitorText" role="status"
            :class="routeHint ? ['route-hint', routeHint.type] : showDeviceHint ? ['setup-hint', deviceHint.state] : liveClient ? 'live-notice' : ''">
            <i v-if="routeHint || showDeviceHint" aria-hidden="true"></i><span v-if="demo && !waiting">无声演练 · </span>{{ monitorText }}
          </p>
          <p v-if="showIdleTip" class="idle-tip">请在通话软件中选择下方的麦克风输入</p>
          <div v-if="app?.browser && !simulated" class="small warning"><Info :size="13" aria-hidden="true"/>可能包含其他标签页的声音，请留意网页通话。</div>
        </div>
      </div>
    </section>

    <div v-if="message" class="error" role="alert">{{ message }}
      <button v-if="reconnect" class="text" :disabled="scanning || pending" @click="setup">重新连接</button>
      <button v-else-if="status.error?.includes('麦克风') && !status.mic && !status.call" class="text" :disabled="scanning || pending"
        @click="page = 'settings'; scan()">检查麦克风</button>
      <button v-else-if="status.error?.includes('系统声音') && !sharing && candidates.length" class="text" :disabled="scanning || pending"
        @click="selected = 'group'; changeSource()">改用多选应用</button>
      <button v-else-if="!sharing && !waiting && !status.checking && !simulated && /应用声音|原分享|应用已关闭|应用已重新启动/.test(message)"
        class="text" :disabled="scanning || pending" @click="pickerMode = 'single'; page = 'sources'; scan()">重选来源</button>
    </div>

    <section class="controls" aria-label="音量">
      <VolumeSlider v-model="appVolume" id="music" :label="status.test ? '音乐音量' : '分享音量'" :level="musicLevel"/>
      <VolumeSlider v-model="micVolume" id="voice" label="人声音量" voice :level="voiceLevel"
        :disabled="!voiceEnabled && !status.test"/>
    </section>

    <div class="bottom">
      <div class="action-row" :class="{ testing:status.test }">
        <div v-if="!status.test" class="microphone">
          <button :key="controlKey" type="button" class="mic-button voice-key" role="switch" :aria-label="demo ? '模拟人声' : call ? '按需开麦' : '我的麦克风'"
            :title="simulated ? '真实麦克风未打开' : micName" :aria-checked="voiceEnabled"
            :disabled="pending || !ready || status.checking || !canToggleVoice" @click="toggleMic">
            <component :is="status.mic && !status.micPending || (demo && voiceEnabled && !waiting) ? Mic : MicOff" :size="19" />
            <strong>{{ demo ? '模拟人声' : call ? '按需开麦' : '麦克风' }}</strong>
            <span>{{ status.micPending ? '连接中' : voiceEnabled ? (waiting || (call && !demo && !status.mic) ? '待机' : '已开') : '已关' }}</span>
          </button>
        </div>
        <button v-if="needsSetup" class="primary foot" :disabled="!allowPrimary" @click="setup"><Headphones :size="19"/>配置通话分享</button>
        <button v-else :key="controlKey + (hasAudio ? '-stop' : '-start')" class="primary" :class="{ stopping: hasAudio, detailed: button.length > 4 }"
          :aria-keyshortcuts="showKey ? shortcutKeys : undefined" @click="primary" :disabled="!allowPrimary">
          <Square v-if="hasAudio" :size="20" fill="currentColor"/>
          <Phone v-else-if="demo && waiting" :size="20"/>
          <Play v-else-if="paused" :size="19" fill="currentColor"/>
          <Radio v-else-if="sending || demo" :size="20"/>
          <Play v-else :size="20" fill="currentColor"/>
          {{ button }}
          <kbd v-if="showKey" aria-hidden="true">{{ bindingText }}</kbd>
        </button>
      </div>
      <button v-if="needsSetup" class="text local-link" :disabled="pending || scanning || !ready" @click="preview">先在本机试用 <ChevronRight :size="14"/></button>
      <p v-else-if="status.test" class="footnote small">自测结束后会恢复原来的音量</p>
      <div v-else-if="demo" class="demo-actions">
        <template v-if="!waiting">
          <button class="text warn" :disabled="pending" @click="send({type:'demoCall',event:'hangUp'})"><PhoneOff :size="14"/>模拟挂断</button>
          <button class="text" :disabled="pending" @click="send({type:'demoCall',event:'conflict'})">模拟第二个程序接入</button>
        </template>
        <p v-else class="footnote small">演练时可以随时收起到托盘</p>
      </div>
      <div v-else class="routes" :class="{ unattended: paused }">
        <button class="foot text" @click="setup">
          <Headphones v-if="sending" :size="15"/><CircleHelp v-else :size="15"/>
          <span :title="cableInfo?.microphone">{{ sending ? '通话输入 · ' + cableLabel(cableInfo?.microphone || '检查设备') : '配置通话分享' }}</span>
          <ChevronRight :size="14"/>
        </button>
        <button v-if="running" class="text end-all" :disabled="pending" @click="send({ type: 'stop' })"><Square :size="12" /> 全部停止</button>
        <button v-if="!running && sending" class="text standby-link" :disabled="!ready || pending || scanning" @click="reviewStandby"><Mic :size="14"/>按需开麦</button>
      </div>
    </div>

    <dialog ref="modal" @cancel.prevent="dismiss" @click.self="dismiss" aria-labelledby="dialog-title">
      <section class="sheet" :class="{ consent: page === 'standby', preferences: page === 'settings', audition: page === 'audition' }">
        <div class="row sheet-title">
          <h2 id="dialog-title">{{ dialogTitle }}</h2>
          <StationCat v-if="page === 'settings'" :section="currentSection"/>
          <button v-if="!installPhase" class="icon-button" aria-label="关闭" @click="dismiss"><X :size="19"/></button>
        </div>
        <template v-if="page === 'exit'">
          <p>{{ paused ? '分享已暂停。退出后将清除这次分享的设置。' : status.cable ? '退出后虚拟麦克风会停止送声。还要继续聊天的话，请先在通话软件里切回真实麦克风。' : '退出会停止所有检测并释放麦克风。' }}</p>
          <button v-if="!status.checking" class="primary" :disabled="pending" @click="background">收起到托盘，保持运行</button>
          <button class="secondary" :disabled="pending" @click="quit">停止并退出</button>
          <button class="secondary" @click="page = null">继续使用</button>
        </template>
        <template v-else-if="page === 'standby'">
          <p>微信、QQ、Discord 或 Oopz 单独使用下方输入时，SameHear 会自动打开真实麦克风。试麦也可能触发，挂断后若软件仍在录音，麦克风会保持开启。</p>
          <div class="guide route-summary">
            <span>真实麦克风</span><strong>{{ micName }}</strong>
            <span>通话软件里选择</span><strong>{{ cableInfo?.microphone }}</strong>
          </div>
          <p>按进程名识别。使用同一虚拟线的程序也可能听见。音乐需手动分享。</p>
          <p class="small">关窗口会收起到托盘。点「全部停止」或完全退出可结束授权。</p>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
          <div class="sheet-actions">
            <button class="secondary" :disabled="pending" @click="dismiss">取消</button>
            <button class="primary" :disabled="pending || scanning || !cableInfo || !mic" @click="arm">本次允许</button>
          </div>
        </template>
        <MusicPreferences v-else-if="page === 'sound'" :preferences="musicPreferences" v-model:client="soundClient"
          :current="status.musicClient" :balance="enhanced" :error="error" :running="running"
          :busy="pending || simulated || status.checking" :scanning="scanning"
          @choose="changeMode" @back="dismiss" @preview="auditionPage(soundClient)"/>
        <Audition v-else-if="page === 'audition'" :data="data" :mic="mic" :selected="selected"
          :preview-client="previewClient" :mode="previewMode(previewClient, musicPreferences, callMusic, enhanced)"
          :status="status" :pending="pending" :presented="presented" :scanning="scanning" :error="error"
          :submit="send" v-model:app-volume="appVolume" v-model:mic-volume="micVolume"
          @back="dismiss" @refresh="scan()"/>
        <VoiceTrial v-else-if="page === 'trial'" :mic="micName" :status="status" :active="trial"
          :started="trialStarted" :pending="pending" :error="error || (trialStarted && status.error) || ''"
          @back="dismiss" @run="startTrial"/>
        <SoundCheck v-else-if="page === 'quality'" :cable="cableInfo" :pending="pending"
          :checking="status.checking" :connecting="status.connecting" :remaining="status.checkRemaining" :report="hasChecked ? status.report : null"
          :error="error || (hasChecked ? status.error : null)" @back="dismiss" @run="diagnose" />
        <SourcePicker v-else-if="page === 'sources'" v-model:mode="pickerMode" :data="data" :status="status" :submit="send"
          :pending="pending" :scanning="scanning" :error="error" :cable="cable" @close="dismiss" @refresh="scan()"/>
        <Setup v-else-if="page === 'setup'" :data="data" :mic="mic" :cable="cable" :scanning="scanning" :pending="pending"
          :phase="installPhase" :notice="installNotice" :awaiting-restart="awaitingRestart"
          @install="installCable" @cancel-install="cancelInstall" @sound-settings="soundSettings"
          :running="running" :error="error" @close="dismiss" @preview="preview" @refresh="scan('recheck')" @choose="chooseCable" @settings="page = 'settings'" @guide="guide"/>
        <template v-else-if="page === 'hotkey'">
          <p>快捷键可以开始分享独立播放器，或停止当前分享。多选、网页和系统声音请在主界面确认。</p>
          <div class="row">
            <select aria-label="组合键" v-model="draftPrefix"><option>Ctrl+Shift</option><option>Ctrl+Alt</option></select>
            <span>+</span>
            <select aria-label="按键" v-model="draftKey"><option v-for="key in keyOptions" :key="key">{{ key }}</option></select>
          </div>
          <button class="text" @click="bindingDraft = defaultBinding">恢复 Ctrl + Shift + F8</button>
          <p v-if="!shortcut" class="small">保存后仍处于关闭状态，开启时才会注册全局快捷键。</p>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
          <div class="sheet-actions">
            <button class="secondary" @click="dismiss" :disabled="keyBusy">取消</button>
            <button class="primary" @click="saveKey" :disabled="keyBusy">保存快捷键</button>
          </div>
        </template>
        <template v-else-if="page === 'reset'">
          <p>清除上次的播放器、音量和设备选择，关闭快捷键，回到本机检测。不会改变 Windows 设备或通话软件设置。</p>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
          <div class="sheet-actions">
            <button class="secondary" :disabled="pending || keyBusy" @click="dismiss">取消</button>
            <button class="primary" :disabled="running || pending || keyBusy || scanning" @click="restoreDefaults">确认恢复</button>
          </div>
        </template>
        <template v-else>
          <div class="tabs" role="group" aria-label="设置分类">
            <button v-for="section in sections" :key="section" :aria-pressed="currentSection === section"
              @click="currentSection = section"><component :is="sectionIcons[section]" :size="16" aria-hidden="true"/>{{ section }}</button>
          </div>
          <div class="settings-panel" :key="currentSection" :data-section="currentSection">
            <template v-if="currentSection === '设备'">
              <div v-if="fix" class="guide repair">
                <span>{{ fix.reason }}</span>
                <button class="text" :disabled="pending || scanning" @click="resolveIssue">{{ fix.action }}<ChevronRight :size="14"/></button>
              </div>
              <div class="row mic-picker">
                <label for="device">真实麦克风</label>
                <button class="text" :disabled="!ready || !mic || running || pending || scanning" @click="trialPage">
                  本机试麦 <ChevronRight :size="14"/>
                </button>
              </div>
              <div class="device-field">
                <Mic :size="16" aria-hidden="true"/>
                <select id="device" v-model="mic" :title="micName" :disabled="paused || !!status.mic || !!call || !data.microphones.length || pending || scanning">
                  <option value="" disabled>{{ data.microphones.length ? '请选择麦克风' : '未找到麦克风' }}</option>
                  <option v-for="d in data.microphones" :key="d.id" :value="d.id">{{ d.name }}</option>
                </select>
              </div>
              <label for="route">使用方式</label>
              <div class="device-field">
                <component :is="cable ? Cable : Headphones" :size="16" aria-hidden="true"/>
                <select id="route" v-model="cable" @change="routeChanged" :title="cableInfo?.microphone" :disabled="running || pending">
                  <option value="">本机检测 · 不发送</option>
                  <option v-for="d in data.cables" :key="d.id" :value="d.id">通话分享 · {{ cableLabel(d.microphone) }}</option>
                </select>
              </div>
              <p class="small" v-if="running">更换输出前请先停止所有声音。</p>
              <button v-if="cableInfo && !running" class="check-link row" @click="reviewStandby" :disabled="pending || scanning || !mic">
                <span><Mic :size="16" />按需开麦</span><ChevronRight :size="16"/>
              </button>
              <div class="guide connection-guide">
                <template v-if="!cable">
                  <p>{{ deviceHint.guide }}</p>
                  <button class="text" @click="setup">配置通话分享 <ChevronRight :size="14" /></button>
                </template>
                <template v-else>
                  <p>通话时，麦克风选 <b :title="cableInfo?.microphone">{{ cableLabel(cableInfo?.microphone || 'CABLE Output') }}</b>，扬声器用耳机。</p>
                  <p>{{ call ? '关闭窗口会收起到托盘。点「全部停止」退出待机。' : '接入变化会暂停送声。虚拟线由各程序共享，请核对接入提示。' }}</p>
                </template>
              </div>
            </template>
            <template v-else-if="currentSection === '偏好'">
              <div class="row enhancement">
                <div>
                  <strong>分享快捷键</strong>
                  <button class="text edit-key" :disabled="pending || keyBusy" @click="editKey" aria-label="更改快捷键"><kbd>{{ bindingText }}</kbd>改键</button>
                  <p class="small">按一次分享独立播放器，再按只停音乐</p>
                </div>
                <button class="mic-button" role="switch" aria-label="分享快捷键" :aria-checked="shortcut"
                  :disabled="!ready || pending || keyBusy" @click="toggleShortcut"><i></i></button>
              </div>
              <div class="row enhancement">
                <div>
                  <strong>说话时降低音乐</strong>
                  <p class="small" v-if="ducking && sharing && appVolume && status.duckingDb >= 0.5">音乐降低 {{ status.duckingDb.toFixed(1) }} dB · 停顿后自动恢复</p>
                  <p class="small" v-else>根据人声和伴奏的音量调整，停顿后恢复</p>
                </div>
                <button class="mic-button" role="switch" aria-label="说话时降低音乐" :aria-checked="ducking"
                  :disabled="!ready || pending || status.test || status.checking" @click="setDucking(!ducking)"><i></i></button>
              </div>
              <div class="row enhancement">
                <div>
                  <strong>通话音乐优化</strong>
                  <button v-if="callMusic" class="text sound-options" :disabled="pending || simulated || status.checking"
                    @click="openSound">按软件调整<ChevronRight :size="13"/></button>
                  <p class="small">{{ currentSound }}</p>
                </div>
                <button class="mic-button" role="switch" aria-label="通话音乐优化" :aria-checked="callMusic"
                  :disabled="!ready || pending || status.test || status.checking" @click="optimize"><i></i></button>
              </div>
              <div class="row enhancement">
                <div>
                  <strong>自动平衡分享音量</strong>
                  <p class="small" v-if="enhanced && sharing && !status.connecting && appVolume">当前调整 {{ adjustmentLabel(status.adjustmentDb) }} · 麦克风不变</p>
                  <p class="small" v-else>轻的调高，响的调低，不调节麦克风</p>
                </div>
                <button class="mic-button" role="switch" aria-label="自动平衡分享音量" :aria-checked="enhanced"
                  :disabled="pending || status.test || status.checking" @click="enhance"><i></i></button>
              </div>
            </template>
            <template v-else>
              <button class="audition-button" aria-label="本机混音试听" :disabled="!ready || pending || running || scanning"
                @click="auditionPage()">
                <Headphones :size="22"/><span>本机混音试听<small>试听 5 秒，确认音乐和人声的比例</small></span><ChevronRight :size="15"/>
              </button>
              <p class="small rehearsal-label">无声演练 · 不开麦，不发送声音</p>
              <div class="practice">
                <button class="secondary" :disabled="!ready || pending || running" @click="simulate('rehearse')"><Phone :size="16"/>模拟通话</button>
                <button class="secondary" :disabled="!ready || pending || running" @click="simulate('test')"><AudioLines :size="16"/>15 秒自测</button>
              </div>
              <button class="check-link row" @click="checkPage" :disabled="running || pending || scanning">
                <span><AudioLines :size="18" />通话音频检测</span><ChevronRight :size="16"/>
              </button>
              <p v-if="sharing || status.mic || paused" class="small">
                缓冲丢弃 {{ status.dropped }} 帧 · 设备中断 {{ status.gaps }} 次
                <template v-if="sharing"><br>分享缓冲重填 {{ status.appUnderruns }} 次<span v-if="status.appUnderruns"> · 暂停播放也可能计入</span></template>
              </p>
              <p class="small report-note">v{{ version }} · 诊断摘要不含录音或设备标识</p>
              <textarea v-if="fallbackText" rows="6" readonly aria-label="请手动复制诊断摘要" :value="fallbackText"></textarea>
            </template>
          </div>
          <p v-if="error" class="error" role="alert">{{ error }}</p>
          <div class="sheet-actions">
            <button v-if="currentSection === '设备'" class="sub-action" :disabled="scanning || pending" @click="scan()">
              <RefreshCw :size="15" :class="{spin:scanning}"/>{{ scanning ? '正在检测…' : '重新检测' }}
            </button>
            <button v-else-if="currentSection === '偏好'" class="sub-action" :disabled="!ready || running || pending || keyBusy || scanning" @click="page = 'reset'">
              <RotateCcw :size="15"/>恢复默认设置
            </button>
            <button v-else class="sub-action" @click="copyReport"><ClipboardList :size="15"/>{{ copyResult || '复制诊断摘要' }}</button>
            <button class="primary" @click="page = null">完成</button>
          </div>
        </template>
      </section>
    </dialog>
  </main>
</template>

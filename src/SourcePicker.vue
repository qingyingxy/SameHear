<script setup lang="ts">
import { computed, ref, watch, onUnmounted } from 'vue'
import { invoke } from '@tauri-apps/api/core'
import { ArrowRightLeft, RefreshCw, Volume2, VolumeX } from 'lucide-vue-next'
import { editFor, groupCandidates, sourceAction, stopSharingLabel } from './policy'
import type { Action, App, CallSource, Inventory, Status, Track } from './policy'
import { mixVolumes, storeMixVolume } from './preferences'
import AppIcon from './AppIcon.vue'

const props = defineProps<{
  data: Inventory
  status: Status
  pending: boolean
  scanning: boolean
  cable: string
  error: string
  submit: (action: Action) => Promise<boolean>
}>()
const emit = defineEmits<{ close: []; refresh: [] }>()
// Freeze the intended operation before scanning. A stale change cannot turn
// into an ordinary start, even if the controller has already stopped.
const edit = editFor(props.status)
const ticket = props.status.call?.ticket
const mode = defineModel<'group' | 'playback' | 'single'>('mode', { required: true })
const sending = computed(() => !!props.cable)
const candidates = computed(() => groupCandidates(props.data.apps))
const single = ref('')
const application = computed(() => props.data.apps.find(a => a.id === single.value))
const groupIds = ref(props.status.app?.id === 'group' ? props.status.members.map(a => a.id)
  : edit && props.status.app && !props.status.app.browser ? [props.status.app.id]
  : edit ? [] : candidates.value.filter(a => a.active && a.player).map(a => a.id))
const cached = mixVolumes()
const tracks = ref(new Map<string, Track>())
const writing = ref(false)
const issue = ref('')
const queue = new Map<string, Track>()
const playbackId = ref(props.data.playback.find(d => d.recommended)?.id || props.data.playback[0]?.id || '')
const checking = ref(false)
const risk = ref('')
const confirmed = ref(false)
let closed = false

function display(a: App) {
  return props.data.apps.some(b => a.id !== b.id && a.name === b.name) ? a.name + ' (' + a.pid + ')' : a.name
}

watch(candidates, list => {
  for (const a of list) {
    if (tracks.value.has(a.id)) continue
    const active = props.status.tracks.find(t => t.id === a.id)
    tracks.value.set(a.id, active ? { ...active } : { id: a.id, muted: false, volume: cached.get(a.name) ?? 100 })
  }
  groupIds.value = groupIds.value.filter(id => list.some(a => a.id === id))
}, { immediate: true })

const rows = computed(() => candidates.value.map(app => ({ app, track: tracks.value.get(app.id)! })))
const membershipUnchanged = computed(() => props.status.app?.id === 'group' &&
  props.status.members.length === groupIds.value.length && props.status.members.every(a => groupIds.value.includes(a.id)))

function rememberLevel(track: Track) {
  const app = candidates.value.find(a => a.id === track.id)
  if (app && !props.data.apps.some(a => a.name === app.name && a.id !== app.id)) storeMixVolume(app.name, track.volume)
}

// Coalesce rapid slider events, preserving order across distinct channels.
// A pending track write is scoped to this exact revision and call ticket.
async function adjust(track: Track) {
  if (!edit || !props.status.tracks.some(t => t.id === track.id)) return
  queue.set(track.id, { ...track })
  if (writing.value) return
  writing.value = true
  issue.value = ''
  try {
    while (queue.size) {
      const next = queue.values().next().value!
      queue.delete(next.id)
      const action: Action = { type: 'setTrack', ...edit, track: next }
      await invoke('control', { action })
      rememberLevel(next)
    }
  } catch (e) {
    issue.value = String(e)
    queue.clear()
    for (const current of props.status.tracks) tracks.value.set(current.id, { ...current })
  } finally { writing.value = false }
}

watch([mode, playbackId, () => props.data.playback], ([kind, id], _, cleanup) => {
  confirmed.value = false
  risk.value = ''
  checking.value = kind === 'playback' && !!id && props.data.playback.some(d => d.id === id)
  if (!checking.value) return
  let obsolete = false
  const timeout = window.setTimeout(() => {
    obsolete = true
    checking.value = false
    risk.value = '检查超时，请改用多选应用。'
  }, 3500)
  cleanup(() => { obsolete = true; window.clearTimeout(timeout) })
  void invoke('check_playback', { id }).catch(e => {
    if (!obsolete) risk.value = String(e).includes('通话或混音') ? '这台设备正在播放通话或混音软件的声音。' : '无法排除这台设备上的通话声音。'
  }).finally(() => {
    window.clearTimeout(timeout)
    if (!obsolete) checking.value = false
  })
}, { immediate: true, flush: 'sync' })

const target = computed<CallSource | null>(() => {
  if (mode.value === 'single') {
    return application.value && single.value !== props.status.app?.id ? { type: 'player', id: single.value } : null
  }
  if (mode.value === 'playback') {
    if (checking.value || risk.value || !confirmed.value || !playbackId.value || playbackId.value === props.status.device?.id) return null
    return { type: 'device', id: playbackId.value, confirmed: true }
  }
  const chosen = groupIds.value.map(id => tracks.value.get(id)).filter((t): t is Track => !!t)
  if (chosen.length !== groupIds.value.length) return null
  return { type: 'mix', tracks: chosen.map(t => ({...t})) }
})
const action = computed(() => {
  if (!target.value || ticket !== props.status.call?.ticket) return null
  return sourceAction(props.status, edit, props.cable || null, props.data, target.value)
})
const caption = computed(() => {
  if (edit) {
    if (mode.value !== 'group') return '切换来源'
    return membershipUnchanged.value ? '完成' : '应用选择（' + groupIds.value.length + '）'
  }
  return (sending.value ? '开始分享' : '开始检测') + (mode.value === 'group' ? '（' + groupIds.value.length + '）' : '')
})

async function apply() {
  if (closed || props.pending || props.scanning || writing.value || !action.value) return
  if (mode.value === 'group' && membershipUnchanged.value) return emit('close')
  const request = action.value
  const levels = target.value?.type === 'mix' ? target.value.tracks : []
  confirmed.value = false
  if (await props.submit(request)) {
    levels.forEach(rememberLevel)
    emit('close')
  }
}
onUnmounted(() => { closed = true })
</script>

<template>
  <div v-if="edit" class="tabs" role="group" aria-label="声音来源">
    <button :aria-pressed="mode === 'single'" @click="mode = 'single'">单个应用</button>
    <button :aria-pressed="mode === 'group'" @click="mode = 'group'">多选应用</button>
    <button :aria-pressed="mode === 'playback'" @click="mode = 'playback'">系统声音</button>
  </div>
  <template v-if="mode === 'single'">
    <label for="replacement">选择新的声音来源</label>
    <select id="replacement" v-model="single" :disabled="pending || scanning">
      <option disabled value="">选择一个正在播放的应用</option>
      <option v-for="a in data.apps" :key="a.id" :value="a.id" :disabled="a.id === status.app?.id">{{ display(a) }}{{ a.id === status.app?.id ? ' · 当前' : a.active ? '' : ' · 暂无声音' }}</option>
    </select>
    <p v-if="application?.browser" class="warning small">可能包含此浏览器的其他标签页，请留意网页通话。</p>
    <p class="small">{{ edit ? '切换时会停止原来的分享，保持麦克风和通话输出不变。' : '确认来源后再开始，麦克风开关保持不变。' }}</p>
  </template>
  <template v-else-if="mode === 'playback'">
    <label for="playback">要{{ sending ? '分享' : '检测' }}的耳机或扬声器</label>
    <select id="playback" v-model="playbackId" :disabled="pending || scanning || !data.playback.length">
      <option value="" disabled>请连接耳机，再刷新设备</option>
      <option v-for="d in data.playback" :key="d.id" :value="d.id">{{ d.name }}{{ d.recommended ? ' · 默认' : '' }}</option>
    </select>
    <div class="guide" :class="{ danger: risk }">
      <strong>{{ risk || (checking ? '正在检查通话回声风险…' : sending ? '该设备上的声音都会送入虚拟麦克风' : '本机检测，不会发送到通话') }}</strong>
      <p v-if="risk">为防止对方听到自己的声音，请改用多选应用，或选择另一副耳机。</p>
      <p v-else>包括其他程序、通知和网页声音。更改默认设备时不会自动跟随。</p>
    </div>
    <p v-if="!risk" class="warning small">对方的声音从这里播放会产生回声。检测到常见通话软件时会停止这一路，网页和游戏内通话可能漏检。</p>
    <label v-if="!risk" class="confirm-playback">
      <input type="checkbox" v-model="confirmed" :disabled="pending || checking || !playbackId || playbackId === status.device?.id">
      <span>{{ sending ? '我已确认对方的声音不从这里播放' : '我同意检测这台设备上的所有声音' }}</span>
    </label>
    <button class="text" :disabled="pending" @click="mode = 'group'"><ArrowRightLeft :size="15"/>改用多选应用</button>
  </template>
  <template v-else>
    <p class="small">{{ status.app?.id === 'group' ? '已加入的应用可实时调音量或静音。勾选变更后点「应用选择」。' : '只加入勾选的应用和子进程。浏览器和常见通话软件已排除。' }}</p>
    <div class="sources">
      <div v-for="{ app, track } in rows" :key="app.id" class="member">
        <label>
          <input type="checkbox" :value="app.id" v-model="groupIds" :disabled="pending">
          <AppIcon :id="app.id" small/>
          <span :title="display(app)">{{ display(app) }}</span>
          <small>{{ app.active ? '使用中' : '暂无声音' }}</small>
        </label>
        <div class="slider member-level" v-if="track && groupIds.includes(app.id)">
          <button class="icon-button" :aria-label="display(app) + ' 静音'" :aria-pressed="track.muted" :disabled="pending"
            @click="track.muted = !track.muted; adjust(track)"><component :is="track.muted ? VolumeX : Volume2" :size="17"/></button>
          <input type="range" v-model.number="track.volume" min="0" max="100" :disabled="pending || track.muted"
            :style="{ '--fill': track.volume+'%' }" :aria-label="display(app) + ' 音量'" @input="adjust(track)">
          <output>{{ track.muted ? '静音' : track.volume + '%' }}</output>
        </div>
      </div>
      <p v-if="!candidates.length" class="small">请先在独立播放器里放歌，再刷新列表。</p>
    </div>
    <p class="small warning">应用里的语音和通知也会加入。请取消勾选正在通话的游戏或软件。</p>
    <p v-if="groupIds.length > 12" class="error">一次最多选择 12 个应用。</p>
  </template>
  <div class="row picker-actions">
    <button v-if="edit" class="text warn" :disabled="pending" @click="submit({type:'unshare'})">{{ stopSharingLabel(status) }}</button>
    <button class="text" :disabled="pending || scanning" @click="confirmed = false; emit('refresh')"><RefreshCw :size="13" :class="{ spin: scanning }"/>刷新列表</button>
  </div>
  <p v-if="issue || error" class="error" role="alert">{{ issue || error }}</p>
  <div class="sheet-actions">
    <button class="secondary" :disabled="pending" @click="emit('close')">{{ status.app?.id === 'group' ? '返回' : '取消' }}</button>
    <button class="primary" :disabled="pending || scanning || writing || !action" @click="apply">{{ caption }}</button>
  </div>
</template>

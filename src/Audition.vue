<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { AudioLines, Headphones, Mic, Play, RefreshCw, Square } from 'lucide-vue-next'
import { groupCandidates, meter } from './policy'
import type { Action, CallSource, Inventory, Status } from './policy'
import { mixVolumes } from './preferences'
import { familyNames, modeNames } from './sound'
import type { CallClient, MusicMode } from './sound'
import AppIcon from './AppIcon.vue'
import VolumeSlider from './VolumeSlider.vue'

const props = defineProps<{
  data: Inventory; mic: string; selected: string; status: Status
  previewClient: CallClient | null; mode: MusicMode
  pending: boolean; scanning: boolean; error: string; presented: boolean
  submit: (action: Action) => Promise<boolean>
}>()
const emit = defineEmits<{ back: []; refresh: [] }>()
const appVolume = defineModel<number>('appVolume', {required:true})
const micVolume = defineModel<number>('micVolume', {required:true})
const selected = ref(props.selected)
const suggested = props.data.playback.find(d => d.recommended) || (props.data.playback.length === 1 ? props.data.playback[0] : null)
const output = ref(suggested?.id || '')
const target = computed(() => props.data.playback.find(d => d.id === output.value))
const microphone = computed(() => props.data.microphones.find(m => m.id === props.mic))
const source = computed(() => props.data.apps.find(a => a.id === selected.value))
const candidates = computed(() => groupCandidates(props.data.apps))
const memberIds = ref<string[]>([])
const saved = mixVolumes()
const includeMic = ref(false)
const acceptAll = ref(false)
const clip = computed(() => props.status.audition)
const phase = computed(() => clip.value?.phase)
const recording = computed(() => phase.value === 'recording')
const ready = computed(() => phase.value === 'ready')
const played = ref(false)
const started = ref(false)
const notice = computed(() => props.error || (started.value && props.status.error) || '')
const busy = computed(() => props.pending || props.scanning || !props.presented)
const request = computed<Exclude<CallSource,{type:'demo'}>|null>(() => {
  if (selected.value === 'playback') {
    return target.value && acceptAll.value ? {type:'device', id:target.value.id, confirmed:true} : null
  }
  if (selected.value === 'group') {
    const tracks = candidates.value.filter(a=>memberIds.value.includes(a.id)).map(a=>({
      id:a.id, muted:false, volume:saved.get(a.name) ?? 100
    }))
    return tracks.length && tracks.length<=12 && tracks.length===memberIds.value.length ? {type:'mix', tracks} : null
  }
  return source.value ? { type:'player', id:source.value.id } : null
})
const caption = computed(() => ({
  connecting:'正在连接来源',recording:'正在采集',ready:'5 秒混音已就绪',
  opening:'正在连接回放设备',playing:'正在本机播放'
}[phase.value || 'connecting']))
const seconds = computed(() => ((clip.value?.elapsedMs || 0) / 1000).toFixed(1))

function resetConsent() {
  includeMic.value = false
  acceptAll.value = false
}
watch([selected,output,memberIds,() => props.mic,() => props.data,() => props.presented],resetConsent,{flush:'sync'})
watch(() => props.data, () => {
  if (!target.value) output.value = ''
  if (!source.value && !['group','playback'].includes(selected.value)) selected.value = ''
  memberIds.value = memberIds.value.filter(id => candidates.value.some(a => a.id === id))
})
watch(phase,(next,previous) => {
  if (!next) {
    played.value = previous === 'playing' && !props.status.error
    resetConsent()
  }
})

async function start() {
  if (!request.value || !target.value || clip.value || busy.value || props.status.checking) return
  if (includeMic.value && !microphone.value) return
  played.value = false
  started.value = true
  const action: Action = {type:'audition',source:request.value,output:target.value.id,
    mic:includeMic.value ? props.mic : null, confirmMic:includeMic.value,
    previewClient:props.previewClient}
  resetConsent()
  await props.submit(action)
}
async function discard() {
  if (!clip.value || props.pending) return
  const ticket = clip.value.ticket
  await props.submit({type:'discardAudition',ticket})
  played.value = false
}
</script>

<template>
  <template v-if="!clip">
    <p class="small" role="status" v-if="played">回放已结束，片段已清除。可以调整音量再试。</p>
    <p class="small" v-else>{{ previewClient ? familyNames[previewClient] : '通用' }} · {{ modeNames[mode] }}。只在本机试听 5 秒，不写入虚拟麦克风。</p>
    <div class="row listen-label">
      <label for="listen-source">试听来源</label>
      <button class="text" :disabled="busy" @click="resetConsent();emit('refresh')"><RefreshCw :size="13" :class="{spin:scanning}"/>刷新</button>
    </div>
    <div class="listen-select">
      <AppIcon :id="source?.id" small/>
      <select v-model="selected" id="listen-source" :disabled="busy">
        <option value="" disabled>播放音乐后，选择应用</option>
        <option v-for="a in data.apps" :key="a.id" :value="a.id">{{ a.name }}{{ data.apps.filter(b=>b.name===a.name).length>1 ? ' ('+a.pid+')' : '' }}{{ a.active ? '' : ' · 暂无声音' }}</option>
        <option v-if="candidates.length" value="group">多选应用</option>
        <option v-if="data.playback.length" value="playback">系统声音 · 整个播放设备</option>
      </select>
    </div>
    <p v-if="source?.browser" class="warning small">可能包含其他标签页和网页通话，请先核对。</p>
    <div v-if="selected==='group'" class="sources listen-group">
      <label v-for="a in candidates" :key="a.id">
        <input type="checkbox" v-model="memberIds" :value="a.id" :disabled="busy || (memberIds.length>=12 && !memberIds.includes(a.id))">
        <span>{{ a.name }}{{ data.apps.filter(b=>b.name===a.name).length>1 ? ' ('+a.pid+')' : '' }}</span>
        <small>{{ saved.get(a.name) ?? 100 }}%</small>
      </label>
    </div>
    <div class="listen-mix">
      <VolumeSlider v-model="appVolume" id="listen-music" label="分享音量"/>
      <div class="row listen-mic">
        <div>
          <strong>本次加入麦克风</strong>
          <p class="small" :title="microphone?.name">{{ microphone?.name || '未选麦克风，可只试听音乐' }}</p>
        </div>
        <button type="button" role="switch" aria-label="本次加入麦克风" :aria-checked="includeMic"
          :disabled="busy || !microphone" class="mic-button" @click="includeMic = !includeMic">
          <span>{{ includeMic?'已选':'已关' }}</span><i></i>
        </button>
      </div>
      <VolumeSlider v-if="includeMic" v-model="micVolume" id="listen-voice" label="人声音量" voice/>
    </div>
    <label for="listen-output">{{ selected==='playback'?'采集和回放设备':'回放设备' }}</label>
    <select id="listen-output" v-model="output" :disabled="busy || !data.playback.length">
      <option disabled value="">请选择耳机或扬声器</option>
      <option v-for="d in data.playback" :key="d.id" :value="d.id">{{ d.name }}</option>
    </select>
    <label v-if="selected==='playback'" class="confirm-playback">
      <input type="checkbox" v-model="acceptAll" :disabled="busy || !target">
      <span>同意采集这台设备的所有声音，包括网页、通知和可能的通话声。</span>
    </label>
    <p class="small" v-if="!data.playback.length">请连接耳机或扬声器，再刷新设备。</p>
    <p v-else-if="!appVolume && !(includeMic && micVolume)" class="small warning">音量为零，请先调高音量。</p>
    <p v-else class="small">音量同步到主页。建议戴耳机并调低音量。</p>
    <p v-if="notice" class="error" role="alert">{{ notice }}</p>
    <div class="sheet-actions listen-actions">
      <button class="secondary" :disabled="pending" @click="emit('back')">返回</button>
      <button class="primary" :key="String(includeMic)" :disabled="busy || !request || !target || (!appVolume && !(includeMic && micVolume))" @click="start">
        <component :is="includeMic ? Mic : AudioLines" :size="16"/>{{ includeMic ? '开麦采集 5 秒' : '采集 5 秒' }}
      </button>
    </div>
  </template>
  <template v-else>
    <div class="guide listen-progress">
      <div class="row">
        <strong role="status">{{ caption }}</strong>
        <span v-if="recording || phase==='playing'">{{ seconds }} / 5 秒</span>
      </div>
      <progress v-if="recording || phase==='playing'" :value="clip.elapsedMs" max="5000" :aria-label="caption"/>
      <p v-if="phase==='connecting'">来源接通后才开始计时。{{ clip.withMic ? '本次会打开麦克风。' : '不会打开麦克风。' }}</p>
      <p v-else-if="recording">{{ clip.withMic ? '麦克风已开，请试着说几句话。' : '只采集所选来源，麦克风已关。' }}</p>
      <p v-else-if="ready">已停止采集。请先暂停原来的音乐，再点播放，避免听到两份声音。</p>
      <p v-else>采集已停止，播放结束后自动清除片段。</p>
    </div>
    <div v-if="recording" class="listen-meters">
      <template v-for="channel in (['app','mic'] as const)" :key="channel">
        <div v-if="channel==='app'||clip.withMic">
          <p class="small">{{ channel==='app'?'分享声':'麦克风' }}</p>
          <div class="channel-meter"><i :style="{width:meter(status.levels[channel])*100+'%'}"></i></div>
        </div>
      </template>
    </div>
    <div class="row trial-device"><Headphones :size="16"/><span :title="target?.name">{{ target?.name }}</span></div>
    <p v-if="ready && (!clip.musicHeard || (clip.withMic && !clip.voiceHeard))" class="small warning">
      {{ !clip.musicHeard ? '未检测到分享声，请检查来源和音量。' : '未检测到明显的麦克风输入。' }}
    </p>
    <p class="small" v-if="ready">片段仅可播放一次，等待 60 秒或离开后清除。本机回放不含通话软件的降噪和编码。</p>
    <p v-else class="small">只在本机处理。关闭或最小化窗口将取消试听。</p>
    <p v-if="notice" class="error" role="alert">{{ notice }}</p>
    <div class="sheet-actions">
      <button class="secondary" :disabled="pending" @click="discard">
        <Square v-if="!ready" :size="13"/>{{ ready ? '清除片段' : '停止试听' }}
      </button>
      <button v-if="ready" :key="clip.ticket" class="primary" :disabled="busy" @click="submit({type:'playAudition',ticket:clip.ticket})">
        <Play :size="15" fill="currentColor"/>播放试听
      </button>
    </div>
  </template>
</template>

<style scoped>
.listen-label {margin-block:-5px -6px}
.listen-label label {margin:0}
.listen-select {position:relative}
.listen-select .source-icon {position:absolute;top:50%;left:12px;transform:translateY(-50%);pointer-events:none}
.listen-select select {padding-left:43px}
.listen-mix {background:var(--tint);border-radius:10px;padding:9px 14px}
.listen-mix .slider {margin:0;gap:10px}
.listen-mic {padding:9px 0 4px;border-top:1px solid #dcd9ce;margin-top:5px;font-size:13px}
.listen-mic>div {min-width:0}
.listen-mic p {overflow:hidden;white-space:nowrap;text-overflow:ellipsis;margin-top:3px}
.listen-actions .secondary {width:35%}
.listen-progress strong {font-size:16px}
.listen-progress span {font-variant-numeric:tabular-nums}
.listen-progress progress {width:100%;accent-color:var(--accent);height:9px}
.listen-meters .channel-meter {height:6px;margin:4px 0 8px}
.listen-group {max-height:118px}
.listen-group label {padding-block:7px}
</style>

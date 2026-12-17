<script setup lang="ts">
import { computed, ref, watch } from 'vue'
import { ExternalLink, RefreshCw, ShieldCheck, Mic, Headphones } from 'lucide-vue-next'
import type { Inventory, InstallPhase } from './policy'
const props = defineProps<{
  phase: InstallPhase | null; notice: string; awaitingRestart: boolean
  data: Inventory; mic: string; cable: string; running: boolean; scanning: boolean; pending: boolean; error: string
}>()
defineEmits<{ install: []; cancelInstall: []; soundSettings: []; choose: [id: string]; close: []; preview: []; settings: []; refresh: []; guide: [] }>()
const steps: Record<InstallPhase, string> = {
  check: '正在检查设备',
  download: '正在从 VB-Audio 下载',
  verify: '正在核验安装包和签名',
  installer: '请在系统窗口确认安装',
  refresh: '正在重新检查虚拟麦克风',
  cancelling: '正在取消下载'
}
const canInstall = computed(() => !props.awaitingRestart && !props.running && !props.scanning && !props.pending &&
  !props.data.cables.length && props.data.cableSupport === 'missing')
const route = ref(props.cable)
watch(() => props.data.cables, list => {
  if (!list.some(c => c.id === route.value)) route.value = !props.running && list.length === 1 ? list[0].id : ''
}, { immediate: true })
const selected = computed(() => props.data.cables.find(c => c.id === route.value))
const microphone = computed(() => props.data.microphones.find(m => m.id === props.mic))
const speaker = computed(() => props.data.playback.find(p => p.recommended))
</script>
<template>
  <template v-if="phase">
    <div class="guide setup-busy" role="status">
      <strong><RefreshCw class="spin" :size="16"/>{{ steps[phase] }}</strong>
      <p v-if="phase === 'installer'">允许 VB-Audio 安装程序运行后，点「Install Driver」。如果只显示「Remove Driver」，请取消并返回检查。</p>
      <p v-else>不会打开麦克风、分享声音或自动重启电脑。</p>
    </div>
    <button v-if="['check', 'download', 'verify'].includes(phase)" class="secondary" @click="$emit('cancelInstall')">取消下载</button>
    <p v-if="phase === 'installer'" class="small">如需取消，请在安装窗口中操作。</p>
  </template>
  <template v-else>
    <p class="small" v-if="notice" role="status">{{ notice }}</p>
    <p class="small" v-else>只需在你的电脑上配置一次，朋友照常接听。</p>
    <template v-if="data.cables.length">
      <label for="setup-line" v-if="data.cables.length > 1">选择已配对的虚拟线</label>
      <select v-if="data.cables.length > 1" id="setup-line" v-model="route" :disabled="running || pending || scanning">
        <option value="" disabled>请选择虚拟线</option>
        <option v-for="c in data.cables" :key="c.id" :value="c.id">{{ c.name }}</option>
      </select>
      <div class="guide route-summary" v-if="selected">
        <span><Mic :size="14"/>通话软件的麦克风选</span><strong>{{ selected.microphone }}</strong>
        <span><Headphones :size="14"/>扬声器选你正在用的耳机</span>
        <strong>{{ speaker?.name || '请勿选择虚拟线' }}</strong>
      </div>
      <div class="setup-mic">
        <div class="row">
          <strong>你的麦克风</strong>
          <button class="text" @click="$emit('settings')">设备与通话设置</button>
        </div>
        <p class="small" :title="microphone?.name">{{ microphone?.name || '尚未选好，仍可只分享音乐' }}</p>
      </div>
      <p v-if="selected && !data.warning" class="small">主动分享或开麦后，使用这条线的程序都能收到声音。</p>
      <details v-if="selected" class="check-help small">
        <summary>查看连接详情</summary>
        <p>SameHear 将混音送入 {{ selected.name }}，通话软件从 {{ selected.microphone }} 录入。</p>
      </details>
    </template>
    <template v-else>
      <div class="guide" v-if="scanning"><strong>正在检查设备…</strong></div>
      <div class="guide" v-else-if="data.cableSupport === 'incomplete'">
        <strong>通话组件尚未就绪</strong>
        <p>检查录音和播放设备是否都已启用。刚完成安装时，请先重启电脑，避免重复安装。</p>
        <button class="text" @click="$emit('soundSettings')">打开 Windows 声音设置 <ExternalLink :size="14"/></button>
      </div>
      <div class="guide" v-else-if="awaitingRestart && data.cableSupport === 'missing'">
        <strong>暂未发现新设备</strong>
        <p>若已安装，请先重启电脑。若刚才取消了安装，点「重新检查设备」即可重试。</p>
      </div>
      <div class="guide" v-else-if="data.cableSupport === 'missing'">
        <strong>通话分享需要虚拟麦克风</strong>
        <p>VB-CABLE 让通话软件同时收到你的人声和音乐。点下方按钮，从 VB-Audio 官网获取驱动（约 1.3 MB）。</p>
        <button class="text" @click="$emit('guide')">VB-Audio 官网与捐赠说明 <ExternalLink :size="14"/></button>
      </div>
      <div v-else class="guide">
        <strong>暂时无法确认通话组件状态</strong>
        <p>请重新检查设备。检查成功前不会下载或安装驱动。</p>
      </div>
      <p v-if="canInstall" class="small">需管理员确认。将新增音频设备，可能更改 Windows 默认设备。安装后请手动重启电脑。若显示「Remove Driver」，请取消。</p>
      <p v-else-if="running" class="small">请先全部停止，再配置通话分享。</p>
    </template>
    <div v-if="data.warning" class="small warning">
      {{ data.warning }}
      <button v-if="data.cables.length" class="text" @click="$emit('soundSettings')">打开 Windows 声音设置 <ExternalLink :size="14"/></button>
    </div>
    <p v-if="error" class="error" role="alert">{{ error }}</p>
    <button v-if="canInstall" class="primary" @click="$emit('install')">
      <ShieldCheck :size="18"/>下载并安装 VB-CABLE
    </button>
    <button class="text" :disabled="scanning || pending" @click="$emit('refresh')"><RefreshCw :size="14" :class="{spin:scanning}"/>重新检查设备</button>
    <div class="sheet-actions">
      <button v-if="!running && !cable" class="secondary" :disabled="pending || scanning" @click="$emit('preview')">先在本机试用</button>
      <button v-else class="secondary" @click="$emit('close')">返回</button>
      <button v-if="!running && selected" class="primary" :disabled="pending || scanning" @click="$emit('choose', route)">{{ cable === route ? '确认设备' : '切到通话分享' }}</button>
    </div>
  </template>
</template>

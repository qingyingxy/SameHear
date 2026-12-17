<script setup lang="ts">
import { computed } from 'vue'
import { Mic, MicOff, Music2, Square } from 'lucide-vue-next'
import { meter, voiceResult } from './policy'
import type { Status } from './policy'

const props = defineProps<{
  status: Status
  active: boolean
  started: boolean
  pending: boolean
  mic: string
  error: string
}>()
defineEmits<{ back: []; run: [] }>()
const check = computed(() => props.started ? props.status.voiceCheck : null)
const elapsed = computed(() => check.value?.elapsedMs || 0)
const cue = computed(() => elapsed.value < 2000 ? '先保持安静'
  : elapsed.value < 8000 ? '现在说话，慢慢数到六' : '请停下，等音乐恢复')
</script>

<template>
  <div class="row trial-device">
    <component :is="active && !status.micPending ? Mic : MicOff" :size="17" />
    <span :title="mic">{{ mic }}</span>
  </div>
  <template v-if="!started">
    <div class="guide">
      <strong>用真实麦克风和模拟音乐试混音</strong>
      <p>开始后开麦 12 秒。先安静 2 秒，接着说话 6 秒，最后停下 4 秒，观察音乐是否恢复。</p>
    </div>
    <p class="small">仅在本机计算音量，不保存、不播放、不发给通话软件。试麦时会演示音乐自动降低，不改平时的音量和开关。</p>
  </template>
  <div v-else-if="active && status.micPending" class="guide">
    <strong role="status">正在连接麦克风</strong>
    <p>尚未开始计时，连接后将自动开始。可随时取消。</p>
  </div>
  <template v-else-if="active">
    <div class="guide trial-cue">
      <div class="row">
        <strong role="status">{{ cue }}</strong>
        <span>{{ status.checkRemaining }} 秒</span>
      </div>
      <progress max="12000" :value="elapsed" aria-label="试麦进度"/>
      <p>真实麦克风已开 · 仅本机，不发送</p>
    </div>
    <div class="trial-meter">
      <div class="row"><span><Mic :size="15"/>麦克风</span><small>{{ status.levels.mic > 0.003 ? '有声音' : '安静' }}</small></div>
      <div class="channel-meter"><i :style="{width:meter(status.levels.mic)*100+'%'}"/></div>
      <div class="row"><span><Music2 :size="15"/>模拟音乐</span><small>{{ status.duckingDb >= 0.5 ? '已降低 ' + status.duckingDb.toFixed(1) + ' dB' : '正常音量' }}</small></div>
      <div class="channel-meter"><i :style="{width:Math.min(100, status.levels.app*500)+'%'}"/></div>
    </div>
  </template>
  <template v-else-if="check">
    <div class="guide">
      <strong role="status">{{ voiceResult(check) }}</strong>
      <p>试麦已结束 · 麦克风已关闭</p>
    </div>
    <div class="stages">
      <div class="row"><span>两路同时有声</span><strong>{{ (check.togetherMs/1000).toFixed(1) }} 秒</strong></div>
      <div class="row"><span>音乐最多降低</span><strong>{{ check.maxReductionDb.toFixed(1) }} dB</strong></div>
      <div class="row"><span>停顿后恢复</span><strong>{{ check.longestRecoveryMs >= 400 ? '已确认' : '未确认' }}</strong></div>
    </div>
    <p class="small">本机混音仅检查声音信号，不能判断通话软件的降噪和对方听感。</p>
  </template>
  <p v-else-if="!error">试麦已停止，麦克风已关闭。</p>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
  <div class="sheet-actions">
    <button v-if="!active" class="secondary" :disabled="pending" @click="$emit('back')">返回</button>
    <button v-if="!started" class="primary" :disabled="pending" @click="$emit('run')">开麦试 12 秒</button>
    <button v-if="active" class="primary stopping" :disabled="pending" @click="$emit('back')"><Square :size="14" fill="currentColor"/>停止试麦</button>
  </div>
</template>

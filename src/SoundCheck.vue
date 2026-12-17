<script setup lang="ts">
import { computed } from 'vue'
import { Check, CircleAlert, AudioLines, LoaderCircle } from 'lucide-vue-next'
import { problems } from './policy'
import type { Cable, Report } from './policy'

const props = defineProps<{
  cable?: Cable
  pending: boolean
  checking: boolean
  connecting: boolean
  remaining: number
  report: Report | null
  error: string | null
}>()
defineEmits<{ back: []; run: [extended?: boolean] }>()
const stages = [
  ['music', '仅音乐'], ['voice', '仅人声'], ['together', '音乐和人声同时出现'], ['afterVoice', '人声停止后音乐继续']
] as const
const title = computed(() => {
  if (props.checking && props.connecting) return '正在连接虚拟声卡…'
  if (props.checking && props.remaining) return '正在检测连续性…'
  if (props.checking) return '正在检查虚拟声卡的两端…'
  if (props.error) return '检测未完成'
  if (props.report?.problem) return '检测发现问题'
  if (props.report?.longestGapMs) return '本机回读有短暂断音'
  if (props.report?.extended) return '30 秒回读未检出断音'
  if (props.report) return props.report.simulated ? '模拟检测通过' : '虚拟麦克风已收到测试音'
  return props.cable ? '检测虚拟麦克风' : '模拟通话输入'
})
</script>

<template>
  <div class="guide check-summary" :class="{ failed: error || report?.problem || report?.longestGapMs }" role="status">
    <strong>
      <LoaderCircle v-if="checking" class="spin" :size="18"/>
      <CircleAlert v-else-if="error || report?.problem || report?.longestGapMs" :size="18"/>
      <Check v-else-if="report" :size="18"/>
      <AudioLines v-else :size="18"/>
      {{ title }}
    </strong>
    <p v-if="error" role="alert">{{ error }}</p>
    <p v-else-if="checking && connecting">首次连接可能需要几十秒。可以随时停止，真实麦克风保持关闭。</p>
    <p v-else-if="checking">正在发送合成测试音<span v-if="remaining">，约剩 {{ remaining }} 秒</span>。真实麦克风保持关闭。</p>
    <p v-else-if="report?.problem">{{ problems[report.problem] }}</p>
    <p v-else-if="report?.simulated">两路合成信号已通过本机模拟测试。未连接虚拟麦克风或通话软件。</p>
    <p v-else-if="report?.longestGapMs">测试音有短暂缺口。可在虚拟线空闲时复测，通话软件和网络也可能影响听感。</p>
    <p v-else-if="report">通话软件的麦克风请选择「{{ cable?.microphone }}」。远端音质仍需在通话中确认。</p>
    <p v-else-if="cable">连接后约 5 秒，向「{{ cable.name }}」发送测试音并从「{{ cable.microphone }}」读回。全程不开真实麦克风。</p>
    <p v-else>用合成信号在内存里模拟虚拟声卡。全程无声，无需安装驱动或开麦。</p>
  </div>
  <div class="stages">
    <div class="row" v-for="[id, name] in stages" :key="id">
      <span>{{ name }}</span>
      <span v-if="!report" class="small">{{ checking && !connecting ? '检测中' : '待检测' }}</span>
      <span v-else :class="report[id] ? 'ok' : 'missed'">{{ report[id] ? '已检测到' : '未确认' }}</span>
    </div>
  </div>
  <p v-if="report" class="small metrics">
    {{ report.simulated ? '模拟结果' : report.extended ? '30 秒虚拟声卡回读' : '虚拟声卡回读' }}
    <template v-if="report.gainDb != null"> · 增益 {{ report.gainDb }} dB · 最长断音 {{ report.longestGapMs }} ms</template>
    <template v-if="report.discontinuities"> · 设备中断 {{ report.discontinuities }} 次</template>
    <template v-if="report.quietRuns"> · 短静音 {{ report.quietRuns }} 次</template>
    <template v-if="report.timingShiftMs && Math.abs(report.timingShiftMs) >= 40"> · 时长偏差 {{ report.timingShiftMs }} ms</template>
  </p>
  <p v-if="!cable" class="small">以后接入虚拟声卡并选择「通话分享」，就能在这里检测实际输出。</p>
  <p v-else-if="!checking && !error && !report" class="warning small">请先结束通话和录制。其他程序在检测期间接入，仍可能听见部分测试音。</p>
  <div v-if="cable && report && !report.simulated && !checking" class="continuity">
    <button class="text" :disabled="pending || !!error" @click="$emit('run', true)">发送 30 秒测试音</button>
    <span class="small">检查偶发断音，请先结束通话和录制</span>
  </div>
  <details v-if="report" class="check-help small">
    <summary>朋友听到的音乐断续或太轻？</summary>
    <p>如果歌曲里的歌声和伴奏都断续，先只分享播放器，保持「我的麦克风」关闭。挂断后再检测虚拟线，比较是否也有断音。</p>
    <p>只在说话时听见音乐，可戴上耳机，在通话软件里逐项检查降噪、语音激活和自动增益。让朋友比较说话和停顿时的效果。</p>
    <p>音乐忽大忽小时，打开「自动平衡分享音量」，用同一段歌对比。音量滑块仍然有效。</p>
    <p>有回声时，改为单独分享播放器，避免把通话声音送回给对方。</p>
  </details>
  <div class="sheet-actions">
    <button v-if="!checking" class="secondary" :disabled="pending" @click="$emit('back')">返回</button>
    <button class="primary" :class="{stopping: checking}" :disabled="pending" @click="$emit('run')">
      {{ checking ? '停止检测' : cable ? '发送测试音' : report ? '再次模拟' : '开始模拟检测' }}
    </button>
  </div>
</template>

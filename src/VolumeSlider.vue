<script setup lang="ts">
import { computed } from 'vue'
import { Mic, Volume2 } from 'lucide-vue-next'
const props = defineProps<{ id: string; label: string; voice?: boolean; level?: number; disabled?: boolean }>()
const volume = defineModel<number>({required:true})
const peakText = computed(() => {
  if (props.disabled) return '已关'
  const level = props.level || 0
  if (!level) return '暂无信号'
  if (level === 100) return '峰值偏高'
  return level < 30 ? '微弱' : level < 51 ? '较轻' : level < 72 ? '中等' : '较响'
})
function wheel(e: WheelEvent) {
  if (props.disabled || e.ctrlKey || e.metaKey || e.deltaY === 0 || Math.abs(e.deltaX)>Math.abs(e.deltaY)) return
  e.preventDefault()
  const step = e.shiftKey ? 5 : 1
  volume.value = Math.max(0, Math.min(100,volume.value - Math.sign(e.deltaY)*step))
}
function reset() {
  if (props.disabled) return
  volume.value = props.voice ? 100 : 40
}
</script>

<template>
  <div class="slider" :class="{ 'mic-slider': voice, 'slider-off': disabled }">
    <label :for="id"><component v-if="level === undefined" :is="voice ? Mic : Volume2" :size="voice ? 16 : 18"/>{{ label }}</label>
    <div class="slider-track" :style="{ '--fill': volume+'%', '--gain': volume/100 }">
      <input :id="id" v-model.number="volume" type="range" min="0" max="100" step="1" :disabled="disabled"
        :title="disabled ? '人声已关，保留音量设置' : (level === undefined ? '' : '外环显示本机峰值，橙色表示峰值偏高 · ') + '滚轮微调 1% · Shift + 滚轮调节 5%'"
        :aria-valuetext="disabled ? '已关' : volume+'%'" @wheel="wheel">
      <span v-if="level !== undefined" class="record-meter" role="meter" :class="{ silent: !level, high: level === 100 }"
        :aria-label="voice ? '本机人声峰值' : '本机分享峰值'" aria-valuemin="0" aria-valuemax="100"
        :aria-valuenow="level" :aria-valuetext="peakText">
        <svg viewBox="0 0 34 34" aria-hidden="true" fill="none" stroke-linecap="round">
          <circle cx="17" cy="17" r="16.8" fill="var(--paper-tone)"/>
          <circle class="rim" cx="17" cy="17" r="14.4" stroke-width="1.8" stroke="var(--rim)"/>
          <g class="arcs" stroke="var(--fill-color)" stroke-width="2.8" :stroke-dasharray="level+' 101'">
            <path d="M17 31.4a14.4 14.4 0 0 1 0-28.8" pathLength="100"/>
            <path d="M17 31.4a14.4 14.4 0 0 0 0-28.8" pathLength="100"/>
          </g>
          <path v-if="level === 100" class="peak" d="M12.55 3.3a14.4 14.4 0 0 1 8.9 0" stroke="var(--apricot)" stroke-width="2.8"/>
          <g class="vinyl">
            <circle cx="17" cy="17" r="10.5" fill="var(--ink)"/>
            <circle cx="17" cy="17" r="7.8" stroke="var(--groove)" stroke-width=".8"/>
            <path class="glint" d="M9.2 17a7.8 7.8 0 0 1 3.9-6.75M24.8 17a7.8 7.8 0 0 1-2.3 5.5" stroke="var(--paper-tone)" stroke-width="1.15"/>
            <circle cx="17" cy="17" r="4.9" fill="var(--fill-color)"/>
            <circle cx="17" cy="17" r="1.45" fill="var(--paper-tone)"/>
          </g>
        </svg>
      </span>
    </div>
    <output :for="id" :title="disabled ? undefined : '双击恢复 '+(voice ? 100 : 40)+'%'" @dblclick="reset">{{ disabled ? '已关' : volume+'%' }}</output>
  </div>
</template>

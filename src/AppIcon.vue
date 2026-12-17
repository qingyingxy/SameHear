<script lang="ts">
import { invoke, isTauri } from '@tauri-apps/api/core'

// Each key includes the process creation time. Avoid redoing shell work on
// mixer updates or re-opening a picker. Never request a file by name.
const icons = new Map<string, Promise<ArrayBuffer | null>>()
function icon(id: string) {
  let value = icons.get(id)
  if (!value) {
    if (icons.size >= 32) icons.delete(icons.keys().next().value!)
    value = invoke<ArrayBuffer>('app_icon', {id}).catch(() => null)
    icons.set(id, value)
  }
  return value
}
</script>

<script setup lang="ts">
import { ref, watch } from 'vue'
import { Music2 } from 'lucide-vue-next'
const props = defineProps<{ id?: string; small?: boolean }>()
const canvas = ref<HTMLCanvasElement>()
const loaded = ref(false)
watch([() => props.id, canvas], async ([id, node], _, cleanup) => {
  loaded.value = false
  if (!node || !id || id === 'group' || id === 'playback' || !isTauri()) return
  let stale = false
  cleanup(() => { stale = true })
  const bytes = await icon(id)
  if (stale || bytes?.byteLength !== 4096) return
  const ctx = node.getContext('2d')
  if (!ctx) return
  ctx.putImageData(new ImageData(new Uint8ClampedArray(bytes),32,32),0,0)
  loaded.value = true
}, {flush:'sync'})
</script>

<template>
  <span aria-hidden="true" class="source-icon" :class="{ artwork: loaded, mini: small }">
    <canvas ref="canvas" v-show="loaded" width="32" height="32"/>
    <slot v-if="!loaded"><Music2 :size="small ? 16 : 21"/></slot>
  </span>
</template>

<style scoped>
.artwork { background:#f3f5fc }
canvas { width:70%;height:70% }
.mini { flex:none;width:23px;height:23px;border-radius:7px }
.mini canvas {width:19px;height:19px}
</style>

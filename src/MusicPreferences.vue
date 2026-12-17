<script setup lang="ts">
import { computed } from 'vue'
import { AudioLines, Check, Headphones, Volume1, Waves } from 'lucide-vue-next'
import { families, familyNames, modeNames, recommended } from './sound'
import type { CallClient, MusicMode, MusicPreferences } from './sound'

const props = defineProps<{
  preferences: MusicPreferences; current: CallClient | null; balance: boolean
  busy: boolean; running: boolean; scanning: boolean; error: string
}>()
const emit = defineEmits<{ choose: [mode: MusicMode | null]; back: []; preview: [] }>()
const client = defineModel<CallClient>('client', {required:true})
const suggested = computed(() => recommended(client.value))
const selected = computed(() => props.preferences[client.value] ?? suggested.value)
const choices = [
  { key:'original', icon: Waves, hint:'保持原来的音色、动态和声道' },
  { key:'protect', icon: AudioLines, hint:'只在合成单声道会损失声音时调整' },
  { key:'lift', icon: Volume1, hint:'防止抵消，稍微提高安静段落的音量' }
] as const
</script>

<template>
  <p class="small">识别到通话软件后自动应用。未识别或多个程序接入时使用防抵消。</p>
  <div role="group" aria-label="通话软件" class="tabs families">
    <button v-for="key in families" :key="key" :aria-pressed="client===key" :aria-label="familyNames[key]"
      :disabled="busy" @click="client=key">
      <i v-if="key===current" title="正在使用"></i>{{ familyNames[key] }}
    </button>
  </div>
  <div class="choices" role="group" :aria-label="familyNames[client]+' 的音乐处理'">
    <button v-for="opt in choices" :key="opt.key" class="choice" :aria-label="modeNames[opt.key]"
      :aria-pressed="selected===opt.key" :disabled="busy"
      @click="emit('choose', opt.key===suggested ? null : opt.key)">
      <span class="choice-icon"><component :is="opt.icon" :size="18"/></span>
      <span><strong>{{ modeNames[opt.key] }}</strong><em v-if="opt.key===suggested">默认</em>
        <span class="small">{{ opt.hint }}</span>
      </span>
      <Check :size="17" v-if="selected===opt.key"/>
    </button>
  </div>
  <p v-if="balance && selected==='lift'" role="status" class="small warning">自动平衡已开启，仅防止声道抵消，避免重复增强。</p>
  <p v-else class="small" role="status">{{ familyNames[client] }} · {{ modeNames[selected] }}。{{ running ? '结束音频后可在本机试听。' : '试听只在本机进行，不含通话软件的降噪。' }}</p>
  <p v-if="error" class="error" role="alert">{{ error }}</p>
  <div class="sheet-actions">
    <button class="secondary" :disabled="busy" @click="emit('back')">返回</button>
    <button class="primary" :disabled="busy || running || scanning" @click="emit('preview')"><Headphones :size="16"/>本机试听</button>
  </div>
</template>

<style scoped>
.families button {font-size:13px;gap:4px;min-height:34px}
.families i {width:6px;height:6px;border-radius:50%;background:var(--green)}
.choices {display:grid;gap:8px}
.choice {display:grid;grid-template-columns:32px 1fr 17px;gap:10px;text-align:left;line-height:1.5;border:1px solid var(--line);border-radius:10px;padding:12px;color:inherit}
.choice>svg {color:var(--accent)}
.choice strong {font-size:14px}
.choice em {margin-left:7px;font-size:11px;font-style:normal;color:var(--accent)}
.choice .small {display:block}
.choice-icon {display:grid;place-items:center;width:32px;height:32px;color:var(--muted);background:var(--tint);border-radius:8px}
.choice[aria-pressed=true] {background:#fffefb;border-color:var(--accent)}
.choice[aria-pressed=true] .choice-icon {color:white;background:var(--accent)}
.choice:hover {border-color:#909df5}
@media(max-height:570px),(max-width:380px) {
  .choice {padding:8px;gap:7px}
  .choices {gap:6px}
  .choice .small {font-size:11px}
}
</style>

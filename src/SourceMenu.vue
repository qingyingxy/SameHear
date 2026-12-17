<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { Check, ChevronDown, Globe2, Layers, MonitorSpeaker } from 'lucide-vue-next'
import type { App } from './policy'
import AppIcon from './AppIcon.vue'

const props = defineProps<{
  apps: App[]; title: string; label: string; group: boolean; playback: boolean
  disabled: boolean; presented: boolean
}>()
const selected = defineModel<string>({required:true})
const trigger = ref<HTMLButtonElement>()
const menu = ref<HTMLElement>()
const expanded = ref(false)
const highlighted = ref('')
const maxHeight = ref(220)

type Item = {id:string; name:string; hint:string; kind:'app'|'group'|'playback'; pid?:number; browser?:boolean}
const options = computed(() => {
  const seen = new Set<string>()
  const duplicates = new Set<string>()
  for (const a of props.apps) {
    if (seen.has(a.name)) duplicates.add(a.name)
    seen.add(a.name)
  }
  const rows:Item[] = props.apps.map(a=>({
    kind:'app', id:a.id, name:a.name, browser:a.browser, pid:duplicates.has(a.name) ? a.pid : undefined,
    hint: a.browser ? '含其他标签页' : a.active ? '' : '暂无声音'
  }))
  if (props.group || selected.value==='group') rows.push({id:'group',kind:'group',name:'多选应用',hint:'分别调音量'})
  if (props.playback || selected.value==='playback') rows.push({id:'playback',kind:'playback',name:'系统声音',hint:'整个播放设备'})
  return rows
})
const sections = computed(() => [
  { name:'应用', offset:0, rows:options.value.slice(0, props.apps.length) },
  { name:'其他来源', offset:props.apps.length, rows:options.value.slice(props.apps.length) }
].filter(group => group.rows.length))
const index = computed(()=>options.value.findIndex(r=>r.id===highlighted.value))
let search = ''
let lastKey = 0
function close() {
  expanded.value = false
  highlighted.value = search = ''
}
function outside(e:PointerEvent) {
  if (!trigger.value?.contains(e.target as Node) && !menu.value?.contains(e.target as Node)) close()
}
function position() {
  const anchor = trigger.value?.getBoundingClientRect()
  if (!anchor) return
  // Stay below the source name even in compact mode. Keep the illustration
  // and the connection state visible, and scroll only the list.
  maxHeight.value = Math.max(84, Math.min(340, Math.floor(window.innerHeight - anchor.bottom - 18)))
}
function reveal() {
  const row=menu.value?.querySelector<HTMLElement>('[data-current=true]')
  if (row) row.scrollIntoView({block:'nearest', behavior:'instant'})
}
function open(end=false) {
  if (props.disabled || !props.presented || !options.value.length) return
  expanded.value=true
  const current=options.value.find(r=>r.id===selected.value)
  highlighted.value=(current ?? options.value[end?options.value.length-1:0]).id
}
watch(maxHeight, reveal, {flush:'post'})
watch(expanded,(show,_,cleanup)=>{
  if(!show)return
  document.addEventListener('pointerdown',outside,true)
  window.addEventListener('blur',close)
  window.addEventListener('resize',position)
  const observer=new ResizeObserver(position)
  const anchor = trigger.value
  if (anchor) {
    observer.observe(anchor)
    const monitor = anchor.closest('.monitor')
    if (monitor) observer.observe(monitor)
  }
  cleanup(()=>{
    document.removeEventListener('pointerdown',outside,true)
    window.removeEventListener('blur',close)
    window.removeEventListener('resize',position)
    observer.disconnect()
  })
  position()
  void nextTick(reveal)
},{flush:'post'})
watch([()=>props.disabled,()=>props.presented,options],()=>{
  if (!expanded.value) return
  if (props.disabled || !props.presented || !options.value.length) return close()
  if (index.value<0) highlighted.value=options.value[0].id
  void nextTick(()=>{position();void nextTick(reveal)})
})

function choose(id:string) {
  if (!expanded.value || props.disabled || !props.presented || !options.value.some(r=>r.id===id)) return
  selected.value=id
  close()
  trigger.value?.focus({preventScroll:true})
}
function key(e:KeyboardEvent) {
  if(e.isComposing || e.metaKey || e.ctrlKey)return
  const n=options.value.length
  if(!n)return
  if(e.key==='Tab'){close();return}
  if(e.key==='Escape'){
    if(expanded.value){e.preventDefault();e.stopPropagation();close()}
    return
  }
  if(e.key==='Enter'||e.key===' '){
    e.preventDefault()
    if(!e.repeat){if(expanded.value)choose(highlighted.value);else open()}
    return
  }
  if (e.key==='ArrowLeft' || e.key==='ArrowRight') {
    if (expanded.value && index.value >= props.apps.length) {
      e.preventDefault()
      highlighted.value=options.value[e.key==='ArrowLeft' ? props.apps.length : n-1].id
    }
    return
  }
  const arrow=e.key==='ArrowDown'||e.key==='ArrowUp'
  if(!arrow && e.key!=='Home' && e.key!=='End' && e.key.length!==1)return
  e.preventDefault()
  if(!expanded.value){
    open(e.key==='ArrowUp')
    if(arrow)return
  }
  if(!expanded.value)return
  let next=index.value
  if(arrow)next=Math.min(n-1,Math.max(0,next+(e.key==='ArrowDown'?1:-1)))
  else if(e.key==='Home')next=0
  else if(e.key==='End')next=n-1
  else {
    const now=performance.now()
    search=(now-lastKey<600?search:'')+e.key.toLocaleLowerCase()
    lastKey=now
    next=options.value.findIndex(r=>r.name.toLocaleLowerCase().startsWith(search))
  }
  if(next<0)return
  highlighted.value=options.value[next].id
  void nextTick(reveal)
}
</script>

<template>
  <div class="source-select">
    <button ref="trigger" id="application" type="button" class="source-desc" role="combobox"
      :aria-label="label+'，'+title" :title="title" :disabled="disabled || !options.length"
      aria-haspopup="listbox" :aria-expanded="expanded" :aria-controls="expanded ? 'app-options' : undefined"
      :aria-activedescendant="expanded && index>=0 ? 'app-option-'+index : undefined"
      :value="selected" :data-selected="selected" @keydown="key" @click="expanded ? close() : open()">
      <strong>{{ title }}</strong>
      <ChevronDown v-if="!disabled && options.length" :size="19" aria-hidden="true"/>
    </button>
    <div v-if="expanded" ref="menu" id="app-options" role="listbox" :aria-label="label" class="app-options"
      :style="{maxHeight:maxHeight+'px'}"
      @mousedown.prevent>
      <div v-for="section in sections" :key="section.name" role="group" :aria-label="section.name"
        :class="section.rows[0].kind==='app' ? 'pick-apps' : 'pick-modes'">
        <div v-for="(row,i) in section.rows" :id="'app-option-'+(section.offset+i)" :key="row.id"
          role="option" :data-id="row.id" :aria-selected="row.id===selected" :data-current="row.id===highlighted"
          class="pick-option" :title="row.kind==='app' ? row.name : row.hint"
          @pointermove="highlighted=row.id" @click="choose(row.id)">
          <AppIcon v-if="row.kind==='app'" :id="row.id" small>
            <Globe2 v-if="row.browser" :size="17"/>
            <svg v-else viewBox="0 0 24 24" width="22" height="22" class="record" aria-hidden="true">
              <circle cx="12" cy="12" r="10.6" fill="currentColor"/>
              <path d="M4.5 12a7.5 7.5 0 0 1 6-7.35M19.5 12a7.5 7.5 0 0 1-6 7.35" fill="none" stroke="#fff" opacity=".6"/>
              <circle cx="12" cy="12" r="4" fill="#fffcf3"/>
              <circle cx="12" cy="12" r="1.5" fill="currentColor"/>
            </svg>
          </AppIcon>
          <span v-else class="special-icon" aria-hidden="true"><Layers v-if="row.kind==='group'" :size="17"/><MonitorSpeaker v-else :size="17"/></span>
          <span class="pick-name">{{ row.name }}</span>
          <span v-if="row.pid" class="pick-detail">PID {{ row.pid }}</span>
          <span v-if="row.kind==='app' && row.hint" class="pick-detail">{{ row.hint }}</span>
          <Check v-if="row.id===selected" :size="17" aria-hidden="true"/>
          <span v-else class="check-space"></span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.source-select {position:relative;min-width:0;display:flex;align-items:center}
.source-desc {max-width:100%;min-width:0;min-height:42px;gap:7px;font-size:26px;font-weight:700;letter-spacing:-.7px;justify-content:start;text-align:left;border-radius:5px}
.source-desc strong {overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font:inherit}
.source-desc svg {color:#585956;transition:transform .16s}
.source-desc:enabled:hover,.source-desc[aria-expanded=true] {color:var(--accent)}
.source-desc[aria-expanded=true] svg {transform:rotate(180deg);color:inherit}
.source-desc:disabled {opacity:1}
.source-desc:focus-visible {outline:none;box-shadow:inset 0 -2px var(--accent)}
@media(forced-colors:active) {
  .source-desc:focus-visible,.pick-option[data-current=true] {outline:2px solid Highlight;outline-offset:-2px}
}
.app-options {position:absolute;z-index:8;top:calc(100% + 6px);left:-6px;width:calc(min(100vw,580px) - 2 * var(--pad) + 12px);display:flex;flex-direction:column;padding:6px;background:#fffef9;border:1px solid #dcd9ce;border-radius:15px;box-shadow:0 13px 30px -6px #25211528,0 2px 7px #2a2a1710;text-align:left}
.pick-option {position:relative;min-height:36px;display:flex;align-items:center;gap:10px;padding:5px 11px;border-radius:9px;cursor:pointer;font-size:14px;color:#27282b}
.pick-option[data-current=true] {background:#eeede6}
.pick-option[aria-selected=true] {background:#ebeeff;color:var(--brand)}
.pick-option[aria-selected=true][data-current=true] {background:#e5eafe}
.pick-option>svg {color:var(--accent);stroke-width:2.4}
.pick-apps {overflow-y:auto;overscroll-behavior:contain}
.pick-apps::-webkit-scrollbar {width:6px}
.pick-apps::-webkit-scrollbar-thumb {background:#cfcdc4;border-radius:6px;border:1px solid #fffef9}
.pick-modes {display:flex;gap:6px;flex:none}
.pick-apps+.pick-modes {border-top:1px solid #e4e1d7;padding-top:5px;margin-top:5px}
.pick-modes .pick-option {flex:1;justify-content:center;gap:7px;color:#454640;font-size:13px}
.pick-modes .pick-name {flex:none}
.pick-modes .pick-option[aria-selected=true] {color:var(--brand)}
.pick-modes .check-space {display:none}
.pick-name {min-width:0;flex:1;text-overflow:ellipsis;white-space:nowrap;overflow:hidden;font-weight:500}
.pick-option[aria-selected=true] .pick-name {font-weight:650}
.pick-detail {flex:none;font-size:12px;white-space:nowrap;color:#666966;font-variant-numeric:tabular-nums}
.check-space {width:17px}
.pick-option :deep(.source-icon) {width:26px;height:26px;color:#585c5d;background:transparent}
.pick-option[aria-selected=true] :deep(.source-icon) {color:var(--accent)}
.special-icon {display:grid;place-items:center}
.record {stroke-width:1.25}
@media(max-width:399px){
  .source-desc {font-size:21px;gap:4px}
  .source-desc svg{width:16px}
  .pick-option{gap:7px;min-height:34px;padding-block:4px}
}
@media(max-height:550px){
  .pick-option {min-height:30px;padding-block:2px}
  .pick-apps+.pick-modes {padding-top:4px;margin-top:4px}
}
</style>

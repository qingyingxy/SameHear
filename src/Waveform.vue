<script setup lang="ts">
import { computed, ref, watch } from 'vue'

const props = defineProps<{
  history: number[]; active: boolean; sharing: boolean; music: number; presented: boolean
}>()

// One short greeting per share, after the application actually produces
// sound. Microphone-only input and pauses between tracks do not retrigger it.
const greeted = ref(false)
let heard = false
watch([() => props.sharing, () => props.active && props.music > 0.0001],
  ([sharing, audible]) => {
    if (!sharing) {
      heard = false
      greeted.value = false
    } else if (audible && !heard) {
      heard = true
      greeted.value = props.presented
    }
  }, { immediate:true })

// The cable is 52 drawing units wide. Each tooth is an actual recent
// mixer reading. A quiet mix and an idle player both draw a flat cord.
const cord = computed(() => {
  if (!props.active) return 'M178 149h52'
  let path = 'M178 149h2'
  const peaks = props.history.slice(-12)
  for (let i = 0; i < peaks.length; i++) {
    const height = Math.round(peaks[i] * (5 + 12 * Math.sin(Math.PI * i / 11)))
    const y = i % 2 ? height : -height
    path += 'l2 ' + y + ' 2 ' + -y
  }
  return path + 'H230'
})
</script>

<template>
  <div class="wave" :class="{ greeted }" aria-hidden="true">
    <svg viewBox="0 0 408 198" class="signal" aria-hidden="true">
      <defs>
        <pattern id="sd-dot" width="4" height="4" patternUnits="userSpaceOnUse"><circle cx="1.5" cy="1.5" r=".8" fill="currentColor"/></pattern>
      </defs>
      <g stroke="var(--ink)" stroke-linecap="round" stroke-linejoin="round" stroke-width="2.5" fill="none">
        <path fill="var(--ink)" d="M58 184c-39 4-57-22-44-43 6-10 17-4 14 4-8 19 4 26 29 24"/>
        <path fill="var(--paper)" d="M350 167c26 3 28-8 26-22-1-10 13-13 16 2 6 30-13 41-45 37Z"/>
        <path fill="var(--ink)" d="M377 152c1-6-5-15 4-16 7-2 11 7 12 16z"/>
        <path d="m376 161 14 6m-17 1 10 8" stroke-width="3"/>
        <path fill="var(--ink)" d="M43 185q1-51 36-69l54 4q17 29 15 65z"/>
        <path fill="var(--paper)" d="M266 185q-4-35 18-65l50-2c21 13 31 36 33 67z"/>
        <path fill="url(#sd-dot)" stroke="none" d="M347 130q16 19 19 54h-17q2-21-18-38l-52 3 3-27z"/>
        <path fill="var(--ink)" d="M342 129c12 11 20 33 21 40q-14-2-18-12c-7-12-17-14-21-25z"/>
        <path fill="var(--ink)" d="M55 82c2-16 5-32 11-46q2-4 6-1l25 19q17-2 29 0l23-14q4 0 4 4l-1 34q11 12 9 29c-2 22-25 35-54 35-32 0-56-9-59-34q-2-13 7-26Z"/>
        <path stroke="var(--paper)" d="m65 62 5-18 10 10m53 6 14-11-.5 13" stroke-width="1.8"/>
        <path fill="var(--paper)" d="M255 78l-1-37q0-5 4-3l23 16q17-4 35 0l25-18q3-2 5 2l7 45q8 9 6 25c-3 20-27 34-57 34-34 0-55-16-56-38q-1-14 9-26Z"/>
        <path fill="var(--ink)" d="M315 55l26-19q4-2 5 4l6 39q-18 6-35-7c-6-6-6-11-2-17Z"/>
        <path d="m261 63-1-16 12 11m59-3 10-11 3 16" stroke="#ec7957" stroke-width="2.5"/>
        <g stroke="none">
          <g class="eyes">
            <ellipse cx="101" cy="93" rx="12.4" ry="14" fill="var(--paper)"/><ellipse cx="135" cy="93" rx="11.3" ry="13" fill="var(--paper)"/>
            <g class="pupils" fill="var(--ink)">
              <ellipse cx="106" cy="94" rx="6" ry="9"/><ellipse cx="139" cy="94" rx="5.7" ry="8.5"/>
            </g>
          </g>
          <path class="closed-eyes" d="M92 92q9 11 18 0m16 0q9 11 17 0" fill="none" stroke="var(--paper)" stroke-width="3.4"/>
          <path d="M114 106q5-3 10 0l-5 5Z" fill="var(--paper)"/>
          <path d="M284 105q5-2 10 0l-5 5Z" fill="var(--ink)"/>
          <ellipse cx="268" cy="109" rx="8" ry="4" fill="#ff9878"/><ellipse cx="316" cy="108" rx="9" ry="4.5" fill="#ff9878"/>
        </g>
        <path stroke="var(--paper)" stroke-width="1.8" d="M119 109q-3 8-9 4m9-4q2 7 8 5m-40-5-12-2m13 7-12 2"/>
        <path stroke-width="3.2" d="M265 91q7 12 16 1m17-1q7 12 16 0"/>
        <path stroke-width="2" d="M289 109q-3 8-9 4m9-4q2 7 8 4m24-8 12-3m-11 8 14 1"/>
        <path d="m67 98-35-9m35 16-37 2m117 6 31 1m-31-8 31-7m82 10-28-4m30 11-30 4m103-16 43-10m-43 17 41 2" stroke-width="1.9"/>
        <path d="M48 91C40 1 167-2 166 94M244 94C239 2 368 0 360 96" stroke-width="10"/>
        <path d="M48 90C40 1 167-2 166 93M244 93C239 2 368 0 360 95" stroke-width="5.2" stroke="var(--accent-ink)"/>
        <g fill="var(--accent-ink)">
          <g transform="rotate(-8 55 101)">
            <rect x="36" y="76" width="29" height="51" rx="13"/><rect x="54" y="74" width="15" height="55" rx="7"/>
            <path d="M43 91v17" stroke="var(--paper)" stroke-width="2"/>
          </g>
          <g transform="rotate(8 354 101)">
            <rect x="342" y="76" width="29" height="51" rx="13"/><rect x="338" y="74" width="15" height="55" rx="7"/>
            <path d="M364 91v17" stroke="var(--paper)" stroke-width="2"/>
          </g>
          <rect x="153" y="81" width="19" height="44" rx="8" transform="rotate(7 165 90)"/>
          <rect x="236" y="81" width="19" height="44" rx="8" transform="rotate(-7 250 90)"/>
        </g>
        <path d="M158 125c1 14 1 24 16 24h4m70-24c-1 15-3 24-14 24h-4" stroke="var(--accent-ink)" stroke-width="3.3"/>
        <path :d="cord" class="cord" stroke="var(--accent-ink)" stroke-width="3.3"/>
        <path stroke="var(--ink)" stroke-width="2.1" d="M3 185h402"/>
        <path fill="var(--ink)" stroke="var(--paper)" stroke-width="1.8" d="M64 182q-2-17 12-17 11 0 11 17m21 0q-1-16 12-16 10 0 10 16m-59-4v3m7-3v3m38-3v3m6-3v3"/>
        <path fill="var(--paper)" d="M281 185q-2-18 11-18t11 18Zm41 0q-2-19 11-19t12 19Z"/>
        <path d="M288 180v4m7-4v4m35-4v4m7-4v4" stroke-width="2"/>
        <g class="note" fill="var(--accent-ink)" stroke="var(--accent-ink)">
          <path d="M193 53V33l20-6v20m-20-8 20-6" stroke-width="3.5" fill="none"/><ellipse cx="188.5" cy="54" rx="5" ry="3.7" transform="rotate(-25 188 54)"/><ellipse cx="208.5" cy="48" rx="5" ry="3.7" transform="rotate(-25 208 48)"/>
        </g>
        <path d="M186 72l2 5 5 2-5 2-2 5-2-5-5-2 5-2zm36-20 2 4 4 2-4 1-2 5-2-5-4-1 4-2z" stroke="none" fill="#ee6e35"/>
      </g>
    </svg>
  </div>
</template>

<style scoped>
.wave {
  --ink:#1b1b22;
  --paper:var(--paper-tone);
  --accent-ink:var(--accent);
  position:relative;
  /* Keep size and origin independent of variable-length notices below. */
  flex:none;
  height:clamp(128px,50dvh - 105px,274px);
  width:100%;
  pointer-events:none;
  contain:strict;
}
.signal {position:absolute;inset:0;display:block;margin:auto;width:100%;height:100%;stroke-width:initial}
.closed-eyes {opacity:0}
@media(prefers-reduced-motion:no-preference) {
  .pupils {transition:transform .18s ease-out}
  .shell:has(#music:enabled:active) .pupils {--look:var(--music-position)}
  .shell:has(#voice:enabled:active) .pupils {--look:var(--voice-position)}
  .shell:has(.controls input:enabled:active) .pupils {
    transform:translate(calc(var(--look) * 7px - 8px),2.5px);
    transition-duration:.07s
  }
  .eyes,.note {transform-box:fill-box;transform-origin:center}
  .greeted .eyes {animation:blink .32s ease-in-out .08s}
  .greeted .closed-eyes {animation:lids .32s ease-in-out .08s}
  .greeted .note {animation:lift .54s ease-out}
}
@keyframes blink {
  0%,100% {transform:scaleY(1);opacity:1}
  32%,58% {transform:scaleY(.09);opacity:0}
}
@keyframes lids {
  0%,20%,81%,100% {opacity:0}
  32%,58% {opacity:1}
}
@keyframes lift {
  0%,100% {transform:none}
  36% {transform:translateY(-4px) rotate(-8deg)}
  76% {transform:translateY(1px) rotate(3deg)}
}
</style>

<script setup lang="ts">
defineProps<{ section:'设备' | '偏好' | '测试' }>()
</script>

<template>
  <svg class="station-cat" :data-tab="section" viewBox="0 0 70 48" aria-hidden="true"
    stroke="var(--ink)" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none">
    <path d="M3 42h61m-50-8-9-2m10 6-8 1m44-5 9-2m-9 6 8 1"/>
    <path fill="var(--ink)" d="M12 32q1-11 6-21l11 7q5-1 10 0l10-7 4 20q1 7-6 11H19q-7-2-7-10Z"/>
    <path d="M10 30C7-4 58-6 56 30" stroke-width="5.8"/>
    <path d="M10 30C7-4 58-6 56 30" stroke="var(--accent)" stroke-width="3"/>
    <path stroke="var(--sheet)" stroke-width="1.3" d="m17 21 2-6 4 3m21 0 4-3 1 6"/>
    <g fill="var(--sheet)" stroke="none">
      <ellipse cx="26" cy="30" rx="5.4" ry="6"/>
      <ellipse cx="40" cy="30" rx="5.4" ry="6"/>
      <path d="m31 37 2.2 2 2.2-2Q33 35 31 37Z"/>
    </g>
    <g class="pupils" fill="var(--ink)" stroke="none">
      <ellipse cx="26" cy="31.3" rx="2.6" ry="3.5"/>
      <ellipse cx="40" cy="31.3" rx="2.6" ry="3.5"/>
    </g>
    <rect x="7" y="23" width="9" height="16" rx="4" transform="rotate(-11 11 31)" fill="var(--accent)"/>
    <rect x="50" y="23" width="9" height="16" rx="4" transform="rotate(11 54 31)" fill="var(--accent)"/>
    <path d="M19 43q0-5 5-5t5 5q-4 4-10 0Zm19 0q0-5 5-5t5 5q-4 4-10 0Z" fill="var(--ink)"/>
    <path d="M22 42v2m4-2v2m15-2v2m4-2v2" stroke="var(--sheet)" stroke-width="1.3"/>
    <path fill="var(--apricot)" stroke="none" d="m62 7 1.6 4.3L68 13l-4.4 1.6L62 19l-1.6-4.4L56 13l4.4-1.7Z"/>
  </svg>
</template>

<style scoped>
.station-cat {width:56px;height:39px}
.pupils {transition:transform .18s ease}
[data-tab="设备"] .pupils {transform:translateX(-1.9px)}
[data-tab="测试"] .pupils {transform:translateX(1.9px)}
</style>

// Channel peak after gain and speech ducking, before the shared limiter.
// Reserve the last part of the ring for high peaks. Intermediate values
// interpolate in dBFS, so soft voices remain visible on a 34px dial.
const stops = [[-48, 10], [-32, 30], [-20, 51], [-10, 72], [-2, 91]] as const
const holdMs = 125
const releaseMs = 340
const hysteresisDb = 1.5

export type Level = { extent: number; releaseAt: number }
export const silentLevel: Level = { extent: 0, releaseAt: 0 }

function peakExtent(peak: number, previous: number) {
  if (!Number.isFinite(peak) || peak <= 0) return 0
  const db = 20 * Math.log10(peak)
  if (db < -48 - (previous ? hysteresisDb : 0)) return 0
  if (db >= -2 - (previous === 100 ? hysteresisDb : 0)) return 100
  for (let i = 1; i < stops.length; i++) {
    const [low, start] = stops[i-1]
    const [high, end] = stops[i]
    if (db <= high) return start + (end - start) * Math.max(0, db - low) / (high - low)
  }
  return 0
}

// Use the existing native snapshot clock. No animation loop in the tray.
export function advanceLevel(previous: Level, peak: number, now: number): Level {
  const elapsed = Math.max(0, now - previous.releaseAt)
  const target = peakExtent(peak, elapsed < releaseMs ? previous.extent : 0)
  const falling = previous.extent - elapsed * 100 / releaseMs
  if (target >= falling) return target ? { extent: target, releaseAt: now + holdMs } : silentLevel
  if (elapsed === 0) return previous
  return { extent: falling, releaseAt: now }
}

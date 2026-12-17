export const defaultBinding = 'Ctrl+Shift+F8'
export function safeBinding(s: string | null) {
  return s && /^Ctrl\+(Shift|Alt)\+([A-Z0-9]|F(?:[1-9]|10|11))$/.test(s) ? s : defaultBinding
}

export function read(key: string) {
  try { return localStorage.getItem('samehear.' + key) } catch { return null }
}

export function remember(key: string, value: string) {
  try { localStorage.setItem('samehear.' + key, value) } catch { /* Settings still work in memory. */ }
}

export function resetPreferences() {
  for (const key of ['mic', 'cable', 'lastApp', 'appVolume', 'micVolume', 'mixVolumes', 'enhanced', 'ducking', 'callMusic', 'musicPreferences', 'shortcut', 'binding']) {
    try { localStorage.removeItem('samehear.' + key) } catch { /* No storage */ }
  }
}

// Names only. Never remember a PID, an active group, a mute state or permissions.
export function mixVolumes(raw = read('mixVolumes')) {
  const result = new Map<string, number>()
  try {
    const list: unknown = JSON.parse(raw || '[]')
    if (Array.isArray(list)) {
      for (const entry of list.slice(-32)) {
        if (!Array.isArray(entry)) continue
        const [name, percent] = entry
        if (typeof name === 'string' && name.length <= 260 && Number.isInteger(percent) && percent >= 0 && percent <= 100) {
          result.set(name, percent)
        }
      }
    }
  } catch { /* Ignore old or malformed preferences. */ }
  return result
}

export function storeMixVolume(name: string, volume: number) {
  const volumes = mixVolumes()
  volumes.delete(name)
  if (volume !== 100) volumes.set(name, volume)
  remember('mixVolumes', JSON.stringify([...volumes].slice(-32)))
}

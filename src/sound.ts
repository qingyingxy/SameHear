// Only these four application families and mode names are stored. No
// reader history, session IDs, routes or microphone permission survive.
export const familyNames = { wechat:'微信', qq:'QQ', discord:'Discord', oopz:'Oopz' } as const
export type CallClient = keyof typeof familyNames
export const families = Object.keys(familyNames) as CallClient[]
export const modeNames = {original:'原声', protect:'防抵消', lift:'轻声增强'} as const
export type MusicMode = keyof typeof modeNames
export type MusicPreferences = Partial<Record<CallClient, MusicMode>>

export function parseMusicPreferences(raw: string | null): MusicPreferences {
  const choices: MusicPreferences = {}
  try {
    const data = JSON.parse(raw || '{}')
    if (data && typeof data === 'object' && !Array.isArray(data)) {
      for (const key of families) {
        const value = data[key]
        if (value === 'original' || value === 'protect' || value === 'lift') choices[key] = value
      }
    }
  } catch { /* Broken or obsolete values leave automatic selection enabled. */ }
  return choices
}

export function familyFor(name: string) {
  return families.find(key => familyNames[key] === name) ?? null
}

export function recommended(client: CallClient | null): MusicMode {
  return client === 'wechat' ? 'lift' : 'protect'
}

export function previewMode(client: CallClient | null, prefs: MusicPreferences, enabled: boolean, balance: boolean): MusicMode {
  if (!enabled) return 'original'
  const selected = client && prefs[client] || recommended(client)
  return balance && selected === 'lift' ? 'protect' : selected
}

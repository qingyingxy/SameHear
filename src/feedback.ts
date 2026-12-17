import type { Inventory, LineUse, Status } from './policy'

export type Fix = { reason: string; action: string; link: 'setup' | 'mic' | 'sources' | 'stop' | 'refresh' | 'input' | 'reselect' }
export function repair(s: Status, data: Inventory, use: LineUse | null, quietApp: boolean, quietMic: boolean, failed: boolean): Fix | null {
  if (s.test || s.call?.simulated || s.checking) return null
  if (s.outputPending || s.micPending || s.connecting) return { reason: '设备正在连接，长时间没有响应时可取消。', action: '全部停止', link: 'stop' }
  if (s.manualPause || use?.kind === 'left') return {
    reason: '手动分享已暂停，麦克风已关。请回到主界面确认接入后再恢复。', action: '全部停止', link: 'stop'
  }
  if (use?.kind === 'multiple' || use?.kind === 'unknown' || s.call && ['conflict', 'changed', 'unsupported'].includes(s.call.phase))
    return { reason: '接收方不唯一或无法识别。关闭其他试麦、录音和通话后再连接。', action: '全部停止', link: 'stop' }
  if (s.error?.includes('麦克风') && !s.error.includes('虚拟'))
    return { reason: '真实麦克风未接通。请核对输入设备和 Windows 麦克风权限。', action: '查看麦克风', link: 'mic' }
  if (s.error?.includes('系统声音') || s.error?.includes('应用声音') || s.error?.includes('原分享'))
    return { reason: '来源已断开。请重新选择正在播放的应用。', action: '重选来源', link: 'reselect' }
  if (failed || s.error?.includes('虚拟') || s.error?.includes('暂停过久'))
    return { reason: '连接已停止。重新检查原设备，确认后再手动开始。', action: '重新连接', link: 'setup' }
  if (use?.kind === 'idle' || s.call?.phase === 'waiting')
    return { reason: '还没有程序接入，请检查通话软件的麦克风选项。', action: '查看接入方法', link: 'input' }
  if (s.app && s.tracks?.length && s.tracks.every(t => t.muted || !t.volume))
    return { reason: '所有已选应用都已静音或音量为零。', action: '管理应用', link: 'sources' }
  if ((s.app || s.device) && quietApp)
    return { reason: '暂时收不到分享的声音。确认播放器正在播放，或更换来源。', action: '切换来源', link: 'sources' }
  if (s.mic && quietMic)
    return { reason: '麦克风暂时没有输入。若正在说话，请检查硬件静音和输入选择。', action: '查看麦克风', link: 'mic' }
  if (!s.mic && !s.app && !s.call && !s.device && !data.apps.some(a => a.active))
    return { reason: '请先在独立播放器里放歌，再查找应用。', action: '刷新列表', link: 'refresh' }
  return null
}

function receiver(s: Status, use: LineUse | null) {
  if (s.call?.simulated || s.test) return '模拟'
  if (!s.cable || s.checking) return '本机'
  if (s.call?.phase === 'conflict' || use?.kind === 'multiple') return '多个会话'
  if (s.call?.phase === 'changed') return '已变化'
  if (use?.kind === 'left') return '已离开'
  if (s.call?.phase === 'waiting' || use?.kind === 'idle') return '空闲'
  const name = s.call?.client ?? (use?.kind === 'recognized' ? use.client : '')
  return ['微信', 'QQ', 'Discord', 'Oopz'].includes(name) ? name : '未确认'
}

// Construct from approved categories and numeric fields only. Do not serialize
// Status, errors, device labels, identifiers or free text into a clipboard.
export function reportText(version: string, s: Status, use: LineUse | null, ducking: boolean, cableSelected: boolean) {
  const mode = s.test ? '自测' : s.call?.simulated ? '无声演练' : s.checking ? s.voiceCheck ? '本机试麦' : '虚拟线检测'
    : s.call ? '按需开麦' : (s.cable || cableSelected) ? '手动通话' : '本机检测'
  const source = s.device ? '指定播放设备' : s.members.length ? '多应用' : s.app ? '单应用' : s.call?.demoMusic ? '模拟音乐' : '未分享'
  const voice = s.micPending ? '连接中' : s.mic ? '已开' : '已关'
  const value = (n: number) => Number.isFinite(n) ? n : 0
  return [
    'SameHear ' + version + ' · Windows x64',
    mode + (s.manualPause ? '已暂停' : '') + ' · ' + source + ' · 麦克风' + voice,
    '接入 ' + receiver(s, use) + (s.outputPending ? ' · 正在连接输出' : ''),
    '设备中断 ' + value(s.gaps) + ' 次 · 缓冲丢弃 ' + value(s.dropped) + ' 帧 · 分享缓冲重填 ' + value(s.appUnderruns) + ' 次',
    '说话避让 ' + (ducking ? '开 · 当前降低 ' + value(s.duckingDb).toFixed(1) + ' dB' : '关')
  ].join('\n')
}

import type { Problem, ProblemFix } from '@trm/core'
import { askConfirm } from './ask'
import { invoke } from './bridge'
import { useStore, type ServerTab } from './store'

const NAV: Record<string, { page?: 'settings' | 'updates' | 'diagnose' | 'storage' | 'security'; tab?: ServerTab; section?: string }> = {
  'open-software': { tab: 'settings' }, 'open-backups': { tab: 'backups' }, 'open-properties': { tab: 'settings' }, 'open-files': { tab: 'files' },
  'open-players': { tab: 'players' }, 'open-network': { tab: 'network' }, 'open-performance': { tab: 'perf' },
  'open-updates': { page: 'updates' }, 'open-cleaner': { page: 'storage' }, 'open-security': { page: 'security' }, 'open-sftp': { page: 'settings', section: 'netzwerk' },
  'run-diagnose': { page: 'diagnose' }, 'check-updates': { page: 'updates' },
}

/** Ist die Lösung nur ein Sprung auf die passende Seite? */
export const isNavFix = (f?: ProblemFix) => !!f && (f.kind in NAV || f.kind === 'open-logs')

/** Springt zur passenden Seite der App (für „Öffnen“-Lösungen). */
export function navigateFix(p: Problem) {
  const f = p.fix
  if (!f) return
  if (f.kind === 'open-logs') { void invoke('app.openLogs').catch(() => {}); return }
  const n = NAV[f.kind]
  if (!n) return
  const st = useStore.getState()
  if (n.page) { if (n.section) st.setSettingsSection(n.section); st.setPage(n.page); return }
  if (p.serverId !== '_app' && st.servers[p.serverId]) useStore.setState({ page: 'server', selected: p.serverId, serverTab: n.tab ?? 'console' })
  else st.navTab(n.tab ?? 'console')
}

/** Führt die Lösung aus: Sprünge sofort, alles andere erst nach Bestätigung. Gibt die Meldung zurück. */
export async function runFix(p: Problem): Promise<string | null> {
  const f = p.fix
  const notify = useStore.getState().notify
  if (!f) return null
  if (isNavFix(f)) { navigateFix(p); return null }
  if (!(await askConfirm(`${f.label}? ${p.explain}\nTRM-Craft ändert nur, was nötig ist.`, { confirm: 'Beheben' }))) return null
  try {
    const r = await invoke('problems.fix', { serverId: p.serverId, key: p.key })
    notify(r.message)
    await useStore.getState().loadProblems(p.serverId)
    return r.message
  } catch (e) { notify(e instanceof Error ? e.message : String(e)); return null }
}

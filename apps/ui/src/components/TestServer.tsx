import clsx from 'clsx'
import { ArrowLeftRight, FlaskConical, Trash2, TriangleAlert } from 'lucide-react'
import { useMemo, useState } from 'react'
import type { ServerView, TestChange } from '@trm/core'
import { act } from '../lib/act'
import { askConfirm } from '../lib/ask'
import { invoke } from '../lib/bridge'
import { useDuo } from '../lib/duo'
import { useLoad } from '../lib/load'
import { useStore } from '../lib/store'
import { CheckBox } from './Check'
import { LoadState } from './LoadState'
import { Button } from './ui'

/** Test-Server auf Knopfdruck: beim echten Server zum Anlegen, danach als Sprung zur Kopie. */
export function TestServerCard({ server }: { server: ServerView }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const open = useStore((s) => s.openServer)
  const twin = useStore((s) => Object.values(s.servers).find((x) => x.testOf === server.id)?.id)
  const [token] = useState(() => `test-${server.id}-${Date.now()}`)
  const [busy, setBusy] = useState(false)
  const p = useStore((s) => s.progress[token])
  if (server.testOf) return null
  const create = async () => {
    setBusy(true)
    const r = await act(() => invoke('test.create', { id: server.id, token }))
    setBusy(false)
    if (r) { notify(l('Der Test-Server ist fertig.', 'The test server is ready.')); open(r.id) }
  }
  return (
    <div className="card px-5 py-4" data-test-card>
      <h2 className="flex items-center gap-2 text-[14px] font-semibold"><FlaskConical size={16} strokeWidth={1.8} className="text-accent" />{l('Erst testen', 'Test first')}</h2>
      <p className="mt-1 text-[12.5px] leading-snug text-muted">{twin ? l('Es gibt eine Kopie. Probiere dort Mods, Updates und Einstellungen aus.', 'There is a copy. Try mods, updates and settings there.') : l('Eine Kopie mit Welt und eigenem Port. Dein echter Server bleibt unberührt.', 'A copy with world and its own port. Your real server stays untouched.')}</p>
      {twin ? <Button variant="ghost" className="mt-3.5 w-full" onClick={() => open(twin)}>{l('Zum Test-Server', 'Open test server')}</Button>
        : <Button variant="ghost" className="mt-3.5 w-full" disabled={busy} onClick={() => void create()}>{busy ? (p?.label ?? l('Wird kopiert …', 'Copying …')) : l('Test-Server erstellen', 'Create test server')}</Button>}
    </div>
  )
}

function Line({ c, on, set }: { c: TestChange; on: boolean; set: (v: boolean) => void }) {
  const l = useDuo()
  const what = c.kind === 'added' ? l('neu', 'new') : c.kind === 'removed' ? l('entfernt', 'removed') : l('geändert', 'changed')
  const name = c.path.startsWith('server.properties#') ? c.path.slice(18) : c.path.split('/').at(-1)!
  const detail = c.area === 'properties' ? `${c.from ?? '–'} → ${c.to ?? '–'}` : c.path
  return (
    <li className="rounded-[13px] px-2 py-2 hover:bg-line/[0.04]">
      <CheckBox checked={on} onChange={set} aria-label={name} className="!items-center [&>span]:min-w-0 [&>span]:flex-1">
        <span className="flex items-center gap-3">
          <span className="min-w-0 flex-1"><span className="block truncate text-[13.5px] font-medium">{name}</span><span className="block truncate font-mono text-[11.5px] text-muted" title={detail}>{detail}</span></span>
          {c.conflict && <span className="flex shrink-0 items-center gap-1 text-[12px] text-warn" title={l('Auch im echten Server geändert, seit es die Kopie gibt.', 'Also changed on the real server since the copy was made.')}><TriangleAlert size={13} />{l('dort auch geändert', 'changed there too')}</span>}
          <span className={clsx('w-16 shrink-0 text-right text-[12px]', c.kind === 'removed' ? 'text-danger' : c.kind === 'added' ? 'text-accent' : 'text-muted')}>{what}</span>
        </span>
      </CheckBox>
    </li>
  )
}

/** Oben auf jedem Test-Server: was sich unterscheidet und was der echte Server davon bekommt. */
export function TestPanel({ server }: { server: ServerView }) {
  const l = useDuo()
  const notify = useStore((s) => s.notify)
  const open = useStore((s) => s.openServer)
  const [own, setOwn] = useState<Record<string, boolean>>({})
  const [show, setShow] = useState(false)
  const [busy, setBusy] = useState(false)
  const q = useLoad(() => invoke('test.changes', server.id), [server.id, server.status], l('Unterschiede suchen', 'Looking for differences'))
  const groups = useMemo(() => {
    const names = { mods: 'Mods', plugins: 'Plugins', settings: l('Einstellungsdateien', 'Settings files'), properties: 'server.properties' }
    const m = new Map<string, TestChange[]>()
    for (const c of q.data?.changes ?? []) m.set(names[c.area], [...(m.get(names[c.area]) ?? []), c])
    return [...m]
  }, [q.data, l])
  const all = q.data?.changes ?? []
  const picked = all.filter((c) => own[c.path] ?? c.chosen)
  const real = q.data?.original
  const apply = async () => {
    if (!real) return
    const n = picked.length
    const warn = `${n === 1 ? l('Eine Änderung', 'One change') : l(`${n} Änderungen`, `${n} changes`)} ${l(`in „${real.name}“ übernehmen? Vorher entsteht ein Backup.`, `to “${real.name}”? A backup is made first.`)}${real.running ? ` ${l('Der Server startet dafür neu, die Spieler sehen vorher eine Warnung.', 'The server restarts for this, players get a warning first.')}` : ''}`
    if (!(await askConfirm(warn, { confirm: l('Übernehmen', 'Apply') }))) return
    setBusy(true)
    const r = await act(() => invoke('test.apply', { id: server.id, paths: picked.map((c) => c.path) }))
    setBusy(false)
    if (r) { setOwn({}); q.reload(); notify(l(`${r.applied} übernommen. Das Backup heißt „${r.backup}“.`, `${r.applied} applied. The backup is called “${r.backup}”.`)) }
  }
  const drop = async () => {
    if (!(await askConfirm(l(`Test-Server „${server.name}“ mit seiner Welt löschen? Der echte Server bleibt.`, `Delete test server “${server.name}” and its world? The real server stays.`), { confirm: l('Löschen', 'Delete'), danger: true }))) return
    const back = real?.id
    if (await act(async () => { await invoke('test.delete', server.id); return true })) { if (back) open(back); else useStore.getState().setPage('dashboard') }
  }
  return (
    <section className="card mb-4 p-5" data-test-panel={all.length}>
      <div className="flex flex-wrap items-start gap-4">
        <FlaskConical size={22} strokeWidth={1.5} className="mt-0.5 shrink-0 text-accent" />
        <div className="min-w-0 flex-1 basis-60"><h2 className="text-[14px] font-semibold">{real ? l(`Test-Kopie von „${real.name}“`, `Test copy of “${real.name}”`) : l('Test-Server', 'Test server')}</h2>
          <p className="mt-0.5 text-[12.5px] leading-snug text-muted">{!q.data ? l('Unterschiede werden gesucht …', 'Looking for differences …') : all.length ? l(`${all.length} Unterschiede, ${picked.length} ausgewählt. Die Welt bleibt immer die des echten Servers.`, `${all.length} differences, ${picked.length} selected. The world always stays the real server's.`) : l('Kein Unterschied. Probiere hier Mods und Einstellungen aus.', 'No differences. Try mods and settings here.')}</p></div>
        <div className="flex flex-wrap gap-2">
          {all.length > 0 && <Button variant="ghost" aria-expanded={show} onClick={() => setShow((v) => !v)}>{show ? l('Ausblenden', 'Hide') : l('Ansehen', 'Review')}</Button>}
          {all.length > 0 && <Button disabled={busy || !picked.length} onClick={() => void apply()}><ArrowLeftRight size={14} />{busy ? l('Wird übernommen …', 'Applying …') : l('Übernehmen', 'Apply')}</Button>}
          <Button variant="plain" disabled={busy} onClick={() => void drop()}><Trash2 size={14} />{l('Test-Server löschen', 'Delete test server')}</Button>
        </div>
      </div>
      {q.status === 'error' && <div className="mt-4"><LoadState q={q} /></div>}
      {q.data?.otherVersion && <p className="mt-3 rounded-[12px] bg-warn/10 px-3 py-2 text-[12.5px] text-warn">{l('Der Test-Server hat eine andere Version. Aktualisiere danach auch die Software des echten Servers, sonst passen Mods vielleicht nicht.', 'The test server runs another version. Update the real server too, or mods may not fit.')}</p>}
      {show && groups.map(([g, list]) => <div key={g} className="mt-4 border-t border-line/[0.06] pt-3"><h3 className="px-2 pb-1 text-[12.5px] font-semibold text-dim">{g}</h3><ul>{list.map((c) => <Line key={c.path} c={c} on={own[c.path] ?? c.chosen} set={(v) => setOwn((o) => ({ ...o, [c.path]: v }))} />)}</ul></div>)}
    </section>
  )
}

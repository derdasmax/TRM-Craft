import { parseChangelog } from './markdown'

export interface ChangeGroup { title: string; kind: 'new' | 'fix' | 'other'; items: string[] }

/** Gruppiert den Changelog nach seinen Überschriften („Neu“, „Fehlerbehebungen“ …). */
export function groupChangelog(notes: string): ChangeGroup[] {
  const groups: ChangeGroup[] = []
  let cur: ChangeGroup | null = null
  for (const b of parseChangelog(notes)) {
    if (b.type === 'h') {
      cur = { title: b.text, kind: /fehler|fix|bug/i.test(b.text) ? 'fix' : /neu|feature|new|added/i.test(b.text) ? 'new' : 'other', items: [] }
      groups.push(cur)
    } else {
      if (!cur) { cur = { title: '', kind: 'other', items: [] }; groups.push(cur) }
      cur.items.push(b.text)
    }
  }
  return groups.filter((g) => g.items.length)
}

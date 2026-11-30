import { net } from 'electron'
import type { ReleaseInfo } from '@trm/core'
import { GITHUB_OWNER, GITHUB_REPO } from './release-config'

let cache: { at: number; items: Omit<ReleaseInfo, 'current'>[] } | null = null

/** Veröffentlichte App-Versionen aus GitHub (5 Minuten zwischengespeichert). */
export async function fetchReleases(currentVersion: string): Promise<ReleaseInfo[]> {
  if (!cache || Date.now() - cache.at > 5 * 60_000) {
    const res = await net.fetch(`https://api.github.com/repos/${GITHUB_OWNER}/${GITHUB_REPO}/releases?per_page=30`, { headers: { accept: 'application/vnd.github+json', 'user-agent': 'TRM-Craft' } })
    if (!res.ok) throw new Error(`Die Versionsliste konnte nicht geladen werden (${res.status}).`)
    const raw = (await res.json()) as { tag_name: string; published_at: string | null; body: string | null; prerelease: boolean; draft: boolean }[]
    cache = {
      at: Date.now(),
      items: raw.filter((r) => !r.draft && /^v\d/.test(r.tag_name)).map((r) => ({ version: r.tag_name.slice(1), date: r.published_at ?? '', notes: r.body ?? '', prerelease: r.prerelease })),
    }
  }
  return cache.items.map((r) => ({ ...r, current: r.version === currentVersion }))
}

// @vitest-environment jsdom
import { describe, expect, it } from 'vitest'
import { fileInput, forwardDrops, pathForFile } from './bridge'

describe('Dateien von außerhalb (Tauri)', () => {
  it('leitet das Ablegen an das Element unter der Maus weiter und kennt die Pfade', () => {
    const cb = new Map<string, (e: { payload: unknown }) => void>()
    const listen = (n: string, f: never) => { cb.set(n, f); return Promise.resolve(() => {}) }
    forwardDrops({ event: { listen } } as never)
    document.body.innerHTML = '<div id="a"><b id="b"></b></div>'
    const inner = document.getElementById('b')!
    document.elementFromPoint = () => inner
    const seen: string[] = []
    let paths: (string | null)[] = []
    const a = document.getElementById('a')!
    for (const t of ['dragover', 'dragleave']) a.addEventListener(t, () => seen.push(t))
    a.addEventListener('drop', (e) => { seen.push('drop'); paths = [...(e as DragEvent).dataTransfer!.files].map(pathForFile) })
    cb.get('tauri://drag-over')!({ payload: { position: { x: 5, y: 5 } } })
    cb.get('tauri://drag-drop')!({ payload: { position: { x: 5, y: 5 }, paths: ['/home/max/Mods/a.jar', 'C:\\Mods\\b.jar'] } })
    expect(seen[0]).toBe('dragover')
    expect(seen).toContain('dragleave')
    expect(seen.at(-1)).toBe('drop')
    expect(paths).toEqual(['/home/max/Mods/a.jar', 'C:\\Mods\\b.jar'])
  })
  it('beschreibt das Eingabefeld', () => { expect(fileInput(['mrpack', 'zip'], () => {}).accept).toBe('.mrpack,.zip') })
})

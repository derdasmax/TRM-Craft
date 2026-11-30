import { act, cleanup, render, screen } from '@testing-library/react'
import { readdirSync, readFileSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { afterEach, describe, expect, it } from 'vitest'
import { Counter } from '../components/Counter'
import { Sidebar } from '../components/Sidebar'
import { useStore } from './store'

afterEach(cleanup)

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((n) => {
    const p = join(dir, n)
    return statSync(p).isDirectory() ? sources(p) : p.endsWith('.tsx') && !p.endsWith('.test.tsx') ? [p] : []
  })
}

describe('Stabilität der Oberfläche (kein Flackern)', () => {
  it('keine Komponente wird innerhalb einer anderen Komponente definiert', () => {
    // Eine eingerückte `const Name = (`/`function Name(` mit Großbuchstaben erzeugt bei jedem Render einen neuen Komponententyp.
    // React baut dann alles darunter ab und neu auf. Das war die Ursache des grünen Aufblinkens.
    const bad: string[] = []
    const re = /^\s{2,}(?:const|function) ([A-Z][A-Za-z0-9]*)\s*(?:=\s*(?:memo\()?(?:\(|function)|\()/
    for (const file of sources(join(__dirname, '..'))) {
      readFileSync(file, 'utf8').split('\n').forEach((line, i) => {
        const m = re.exec(line)
        if (m && !/^\s*const [A-Z_]+ =/.test(line) && !/=\s*[A-Za-z_]+\[/.test(line)) bad.push(`${file.split('/src/')[1]}:${i + 1} ${m[1]}`)
      })
    }
    expect(bad).toEqual([])
  })

  it('Counter zählt, ohne seinen DOM-Knoten zu ersetzen', async () => {
    const { container, rerender } = render(<Counter value={1} decimals={1} />)
    const host = container.firstElementChild
    await act(async () => {})
    expect(host?.textContent).toBe('1,0')
    const textNode = host?.firstChild
    rerender(<Counter value={4} decimals={1} />)
    await act(async () => { await new Promise((r) => setTimeout(r, 700)) })
    expect(container.firstElementChild).toBe(host)
    expect(host?.firstChild).toBe(textNode)
    expect(host?.textContent).toBe('4,0')
  })

  it('Seitenleiste behält ihre Knöpfe, wenn Live-Werte eintreffen', async () => {
    useStore.setState({ usage: { cpu: 10, ramUsedMb: 4000, ramTotalMb: 16000 }, page: 'dashboard' })
    render(<Sidebar />)
    const before = screen.getAllByRole('button').map((b) => b)
    for (let i = 0; i < 5; i++) await act(async () => { useStore.setState({ usage: { cpu: 10 + i, ramUsedMb: 4000 + i * 50, ramTotalMb: 16000 } }) })
    const after = screen.getAllByRole('button')
    expect(after).toHaveLength(before.length)
    after.forEach((b, i) => expect(b).toBe(before[i]))
  })
})

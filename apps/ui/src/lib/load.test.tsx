import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { LoadState } from '../components/LoadState'
import { useLoad, withTimeout } from './load'
import { LazyHost, lazyRetry, resetLazyComponents } from './lazy'

function Probe({ fn, dep }: { fn: () => Promise<string>; dep: number }) {
  const q = useLoad(fn, [dep])
  return q.status === 'ready' ? <p>Daten: {q.data}</p> : <LoadState q={q} />
}

describe('Laden mit Zeitlimit (nie eine leere oder ewig ladende Seite)', () => {
  beforeEach(() => { vi.useFakeTimers() })
  afterEach(() => { vi.useRealTimers() })

  it('zeigt zuerst den Ladezustand, dann die Daten', async () => {
    render(<Probe fn={() => Promise.resolve('ok')} dep={1} />)
    expect(screen.getByRole('status')).toBeTruthy()
    await act(async () => { await vi.advanceTimersByTimeAsync(10) })
    expect(screen.getByText('Daten: ok')).toBeTruthy()
  })

  it('zeigt nach 10 s einen Fehler mit „Erneut versuchen“, wenn nie eine Antwort kommt', async () => {
    render(<Probe fn={() => new Promise<string>(() => {})} dep={1} />)
    await act(async () => { await vi.advanceTimersByTimeAsync(10_100) })
    expect(screen.getByRole('alert').textContent).toMatch(/Zeitüberschreitung/)
    expect(screen.getByText('Erneut versuchen')).toBeTruthy()
    expect(screen.getByText('Details kopieren')).toBeTruthy()
  })

  it('verwirft veraltete Antworten (alte Antwort überschreibt keine neuere)', async () => {
    const slow = () => new Promise<string>((r) => setTimeout(() => r('alt'), 3000))
    const fast = () => new Promise<string>((r) => setTimeout(() => r('neu'), 100))
    const { rerender } = render(<Probe fn={slow} dep={1} />)
    rerender(<Probe fn={fast} dep={2} />)
    await act(async () => { await vi.advanceTimersByTimeAsync(5000) })
    expect(screen.getByText('Daten: neu')).toBeTruthy()
  })

  it('withTimeout meldet verständlich', async () => {
    const p = withTimeout(new Promise(() => {}), 1000, 'Test')
    const assertion = expect(p).rejects.toThrow(/Zeitüberschreitung nach 1 Sekunden \(Test\)/)
    await vi.advanceTimersByTimeAsync(1100)
    await assertion
  })
})

describe('Nachgeladene Teile', () => {
  it('lädt nach einem Fehlschlag erneut und zeigt den Teil', async () => {
    let calls = 0
    const holder = lazyRetry(() => { calls++; return calls < 3 ? Promise.reject(new Error('Chunk fehlt')) : Promise.resolve({ default: () => <p>Editor da</p> }) })
    render(<LazyHost of={holder} />)
    expect(await screen.findByText('Editor da', {}, { timeout: 3000 })).toBeTruthy()
    expect(calls).toBe(3)
    resetLazyComponents()
  })
})

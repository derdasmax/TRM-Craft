import { fireEvent, render } from '@testing-library/react'
import { lazy, Suspense } from 'react'
import { expect, it, vi } from 'vitest'
import { EscapeWhileLoading, useEscape } from './useEscape'

it('Esc wirkt schon, solange der Code eines Dialogs noch lädt', () => {
  const Never = lazy(() => new Promise<{ default: () => null }>(() => {}))
  const close = vi.fn()
  const { unmount } = render(<Suspense fallback={<EscapeWhileLoading onClose={close} />}><Never /></Suspense>)
  fireEvent.keyDown(window, { key: 'Escape' })
  expect(close).toHaveBeenCalledTimes(1)
  unmount()
  fireEvent.keyDown(window, { key: 'Escape' })
  expect(close).toHaveBeenCalledTimes(1)
})

it('Esc schließt nur die oberste Ebene', () => {
  const [a, b] = [vi.fn(), vi.fn()]
  const Layer = ({ on }: { on: () => void }) => { useEscape(on); return null }
  render(<><Layer on={a} /><Layer on={b} /></>)
  fireEvent.keyDown(window, { key: 'Escape' })
  expect([a.mock.calls.length, b.mock.calls.length]).toEqual([0, 1])
})

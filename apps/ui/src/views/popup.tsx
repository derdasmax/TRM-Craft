import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { ErrorBoundary } from '../components/ErrorBoundary'
import { FlyoutView } from './FlyoutView'
import { TrayMenuView } from './TrayMenuView'

export function start(root: HTMLElement, view: 'menu' | 'flyout'): void {
  createRoot(root).render(<StrictMode><ErrorBoundary variant="overlay">{view === 'menu' ? <TrayMenuView /> : <FlyoutView />}</ErrorBoundary></StrictMode>)
}

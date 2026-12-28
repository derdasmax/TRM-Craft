import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { ErrorBoundary } from './components/ErrorBoundary'
import { useStore } from './lib/store'

/** Zeichnet die App. `onReady` meldet genau einmal, dass Einstellungen und Server da sind und die Seite steht (nicht nur die Daten). */
export function start(root: HTMLElement, onReady: () => void): void {
  window.addEventListener('trm:app-drawn', onReady, { once: true })
  createRoot(root).render(<StrictMode><ErrorBoundary variant="overlay"><App /></ErrorBoundary></StrictMode>)
}
/** Holt Einstellungen und Server schon, bevor die Oberfläche gezeichnet ist. */
export const preload = (): Promise<void> => useStore.getState().init()

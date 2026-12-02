import '@fontsource-variable/inter'
import '@fontsource-variable/space-grotesk'
import '@fontsource-variable/jetbrains-mono'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import App from './App'
import { popupParams } from './views/PopupRoot'
import { TrayMenuView } from './views/TrayMenuView'
import { FlyoutView } from './views/FlyoutView'
import { ErrorBoundary } from './components/ErrorBoundary'
import './index.css'

const { view } = popupParams()
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <ErrorBoundary variant="overlay">{view === 'menu' ? <TrayMenuView /> : view === 'flyout' ? <FlyoutView /> : <App />}</ErrorBoundary>
  </StrictMode>,
)

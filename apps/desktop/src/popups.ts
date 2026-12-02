import { BrowserWindow, screen, type Rectangle } from 'electron'
import { release } from 'node:os'
import { join } from 'node:path'
import { placePopup } from './popupPlace'

export type PopupView = 'menu' | 'flyout'
const WIDTH: Record<PopupView, number> = { menu: 300, flyout: 380 }
const START_HEIGHT: Record<PopupView, number> = { menu: 360, flyout: 520 }
const MAX_HEIGHT = 680

/** Windows 11 (Build 22621+) kann Acrylic hinter einem Fenster zeichnen. Sonst gibt es ein halbtransparentes Dunkel/Hell per CSS. */
export function supportsMaterial(): boolean {
  if (process.platform !== 'win32') return false
  const build = Number(release().split('.')[2] ?? 0)
  return build >= 22621
}

/**
 * Zwei kleine rahmenlose Fenster: das Tray-Menü und die Schnellansicht.
 * Sie bleiben nach dem ersten Öffnen versteckt im Speicher, damit sie beim nächsten Mal ohne Flackern erscheinen.
 */
export class Popups {
  private readonly wins = new Map<PopupView, BrowserWindow>()
  private readonly heights: Record<PopupView, number> = { ...START_HEIGHT }
  private readonly hiddenAt = new Map<PopupView, number>()
  private shownAt = new Map<PopupView, number>()
  private lastTray: Rectangle | null = null
  readonly material = supportsMaterial()

  constructor(private readonly o: { preload: string; indexHtml: string; devUrl?: string; onLog: (m: string) => void; onEvent?: (view: PopupView, shown: boolean) => void }) {}

  /** Alle Popup-Fenster (für Ereignisse an die Oberfläche). */
  all(): BrowserWindow[] { return [...this.wins.values()].filter((w) => !w.isDestroyed()) }
  get(view: PopupView): BrowserWindow | undefined { const w = this.wins.get(view); return w && !w.isDestroyed() ? w : undefined }
  isVisible(view: PopupView): boolean { return !!this.get(view)?.isVisible() }
  anyVisible(): boolean { return this.all().some((w) => w.isVisible()) }
  viewOf(wcId: number): PopupView | null { for (const [v, w] of this.wins) if (!w.isDestroyed() && w.webContents.id === wcId) return v; return null }

  private create(view: PopupView): BrowserWindow {
    const w = new BrowserWindow({
      width: WIDTH[view], height: this.heights[view], show: false, frame: false, resizable: false, movable: false, minimizable: false, maximizable: false, fullscreenable: false,
      skipTaskbar: true, alwaysOnTop: true, hasShadow: true, roundedCorners: true, focusable: true,
      ...(this.material ? { backgroundMaterial: 'acrylic' as const } : { transparent: true, backgroundColor: '#00000000' }),
      webPreferences: { preload: this.o.preload, contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true, backgroundThrottling: false },
    })
    w.setAlwaysOnTop(true, 'pop-up-menu')
    w.webContents.setWindowOpenHandler(() => ({ action: 'deny' }))
    w.webContents.on('will-navigate', (e) => e.preventDefault())
    w.webContents.on('console-message', (_e, level, message) => { if (level >= 3) this.o.onLog(`${view}: ${message}`) })
    w.webContents.on('render-process-gone', (_e, d) => { this.o.onLog(`Popup ${view}: Renderer beendet (${d.reason})`); this.wins.delete(view) })
    // Fokusverlust schließt das Popup. Der Zeitpunkt wird gemerkt, damit ein Klick auf das Tray-Symbol es nicht sofort wieder öffnet.
    w.on('blur', () => { if (Date.now() - (this.shownAt.get(view) ?? 0) > 200) this.hide(view) })
    w.on('closed', () => this.wins.delete(view))
    const q = { view, mat: this.material ? '1' : '0' }
    if (this.o.devUrl) void w.loadURL(`${this.o.devUrl}?view=${q.view}&mat=${q.mat}`)
    else void w.loadFile(this.o.indexHtml, { query: q })
    this.wins.set(view, w)
    return w
  }

  /** Vorwärmen: Das Fenster wird geladen, aber nicht gezeigt. */
  warm(view: PopupView): void { if (!this.get(view)) this.create(view) }

  private place(view: PopupView, tray: Rectangle | null) {
    const w = this.get(view); if (!w) return
    const point = tray ? { x: Math.round(tray.x + tray.width / 2), y: Math.round(tray.y + tray.height / 2) } : screen.getCursorScreenPoint()
    const display = screen.getDisplayNearestPoint(point)
    const fallback = tray ?? { x: display.workArea.x + display.workArea.width - 24, y: display.workArea.y + display.workArea.height, width: 24, height: 24 }
    const r = placePopup(fallback, { width: WIDTH[view], height: this.heights[view] }, display.bounds, display.workArea)
    w.setBounds(r, false)
  }

  show(view: PopupView, tray?: Rectangle | null): void {
    // Immer nur ein Popup auf einmal.
    for (const v of ['menu', 'flyout'] as PopupView[]) if (v !== view) this.hide(v)
    if (tray) this.lastTray = tray
    const w = this.get(view) ?? this.create(view)
    const go = () => {
      this.place(view, tray ?? this.lastTray)
      this.shownAt.set(view, Date.now())
      w.show(); w.focus(); w.webContents.focus()
      w.webContents.send('trm:event', 'popup.shown', { view })
      this.o.onEvent?.(view, true)
    }
    if (w.webContents.isLoading()) w.webContents.once('did-finish-load', go); else go()
  }

  hide(view: PopupView): void {
    const w = this.get(view)
    if (!w || !w.isVisible()) return
    this.hiddenAt.set(view, Date.now())
    w.hide()
    this.o.onEvent?.(view, false)
  }
  hideAll(): void { this.hide('menu'); this.hide('flyout') }

  /** Klick auf das Tray-Symbol: öffnet oder schließt. Ein Popup, das gerade erst durch Fokusverlust zuging, bleibt zu. */
  toggle(view: PopupView, tray?: Rectangle | null): void {
    if (this.isVisible(view)) return this.hide(view)
    if (Date.now() - (this.hiddenAt.get(view) ?? 0) < 250) return
    this.show(view, tray)
  }

  /** Die Oberfläche meldet ihre Inhaltshöhe; das Fenster passt sich an und bleibt am Symbol. */
  resize(view: PopupView, height: number): void {
    const h = Math.max(120, Math.min(MAX_HEIGHT, Math.round(height)))
    if (h === this.heights[view]) return
    this.heights[view] = h
    const w = this.get(view)
    if (w?.isVisible()) this.place(view, this.lastTray)
    else if (w) w.setSize(WIDTH[view], h)
  }

  destroy(): void { for (const w of this.all()) w.destroy(); this.wins.clear() }
}

export const popupIndexHtml = (dir: string) => join(dir, 'ui', 'index.html')

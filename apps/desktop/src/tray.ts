import { app, nativeImage, nativeTheme, Tray, type NativeImage, type Rectangle } from 'electron'
import { existsSync } from 'node:fs'
import { join } from 'node:path'

export type TrayState = 'none' | 'ok' | 'warn'

export interface TrayStatus { running: number; servers: number; players: number; problems: number }

/** Zustand fürs Symbol: grün = mindestens ein Server läuft, gelb = Probleme. */
export function trayState(s: TrayStatus): TrayState {
  if (s.problems > 0) return 'warn'
  return s.running > 0 ? 'ok' : 'none'
}

export function trayTooltip(s: TrayStatus): string {
  const v = app.getVersion()
  if (s.servers === 0) return `TRM-Craft ${v}`
  const online = s.running === 1 ? '1 Server online' : `${s.running} Server online`
  const pl = s.players === 1 ? '1 Spieler' : `${s.players} Spieler`
  return `TRM-Craft – ${s.running > 0 ? `${online}, ${pl}` : 'alle Server aus'}${s.problems > 0 ? ` · ${s.problems} Problem${s.problems === 1 ? '' : 'e'}` : ''}`
}

function load(dir: string, theme: 'dark' | 'light', state: TrayState): NativeImage {
  const img = nativeImage.createEmpty()
  const scales: [number, number][] = [[1, 16], [2, 32], [3, 48]]
  for (const [scaleFactor, px] of scales) {
    const f = join(dir, `${theme}-${state}-${px}.png`)
    if (existsSync(f)) img.addRepresentation({ scaleFactor, buffer: nativeImage.createFromPath(f).toPNG() })
  }
  if (img.isEmpty()) return nativeImage.createFromPath(join(dir, '..', 'icon.png')).resize({ width: 16, height: 16 })
  return img
}

export interface TrayHandlers {
  onLeftClick: (bounds: Rectangle) => void
  onRightClick: (bounds: Rectangle) => void
  onDoubleClick: () => void
}

export class TrayController {
  private tray: Tray
  private status: TrayStatus = { running: 0, servers: 0, players: 0, problems: 0 }
  private lastKey = ''
  constructor(private readonly iconDir: string, h: TrayHandlers) {
    this.tray = new Tray(load(iconDir, this.theme(), 'none'))
    this.tray.setToolTip(trayTooltip(this.status))
    this.tray.on('click', (_e, b) => h.onLeftClick(b))
    this.tray.on('right-click', (_e, b) => h.onRightClick(b))
    this.tray.on('double-click', () => h.onDoubleClick())
    // Taskleiste hell/dunkel: Symbol neu wählen, wenn Windows umschaltet.
    nativeTheme.on('updated', () => { this.lastKey = ''; this.update(this.status) })
  }
  private theme(): 'dark' | 'light' { return ((nativeTheme as { shouldUseDarkColorsForSystemIntegratedUI?: boolean }).shouldUseDarkColorsForSystemIntegratedUI ?? nativeTheme.shouldUseDarkColors) ? 'dark' : 'light' }
  bounds(): Rectangle { return this.tray.getBounds() }
  update(s: TrayStatus): void {
    this.status = s
    const state = trayState(s); const theme = this.theme(); const tip = trayTooltip(s)
    const key = `${theme}-${state}-${tip}`
    if (key === this.lastKey) return
    this.lastKey = key
    this.tray.setImage(load(this.iconDir, theme, state))
    this.tray.setToolTip(tip)
  }
  current(): { tooltip: string; state: TrayState } { return { tooltip: trayTooltip(this.status), state: trayState(this.status) } }
  destroy(): void { this.tray.destroy() }
}

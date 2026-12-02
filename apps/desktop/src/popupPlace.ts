export interface Rect { x: number; y: number; width: number; height: number }
export interface Size { width: number; height: number }
export type Edge = 'bottom' | 'top' | 'left' | 'right'

/** Wo liegt die Taskleiste? Sie ist der Teil des Bildschirms, der nicht zur Arbeitsfläche gehört. */
export function taskbarEdge(display: Rect, work: Rect): Edge {
  const top = work.y - display.y
  const left = work.x - display.x
  const bottom = display.y + display.height - (work.y + work.height)
  const right = display.x + display.width - (work.x + work.width)
  const m = Math.max(top, left, bottom, right)
  if (m <= 0) return 'bottom'
  return m === bottom ? 'bottom' : m === top ? 'top' : m === left ? 'left' : 'right'
}

/**
 * Setzt ein Popup direkt über (bzw. neben) das Tray-Symbol und hält es vollständig auf der Arbeitsfläche.
 * Alle Werte sind in DIP (geräteunabhängige Pixel); die Skalierung ändert die Rechnung deshalb nicht.
 */
export function placePopup(tray: Rect, size: Size, display: Rect, work: Rect, gap = 8): Rect {
  const edge = taskbarEdge(display, work)
  const cx = tray.x + tray.width / 2
  const cy = tray.y + tray.height / 2
  const w = Math.min(size.width, work.width - 2 * gap)
  const h = Math.min(size.height, work.height - 2 * gap)
  let x: number
  let y: number
  if (edge === 'bottom' || edge === 'top') {
    x = cx - w / 2
    y = edge === 'bottom' ? work.y + work.height - h - gap : work.y + gap
  } else {
    y = cy - h / 2
    x = edge === 'left' ? work.x + gap : work.x + work.width - w - gap
  }
  x = Math.min(Math.max(x, work.x + gap), work.x + work.width - w - gap)
  y = Math.min(Math.max(y, work.y + gap), work.y + work.height - h - gap)
  return { x: Math.round(x), y: Math.round(y), width: Math.round(w), height: Math.round(h) }
}

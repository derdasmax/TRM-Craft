/**
 * Schriftgröße läuft über `zoom` am Body. Je nach Webansicht liefert `getBoundingClientRect` schon vergrößerte Werte oder nicht.
 * Der Teiler rechnet gemessene Werte in die CSS-Pixel um, mit denen man etwas platziert.
 */
export function rectScale(): number {
  const zoom = Number(document.body.style.zoom) || 1
  if (zoom === 1) return 1
  const p = document.createElement('div')
  p.style.cssText = 'position:fixed;left:0;top:0;width:100px;height:1px;visibility:hidden'
  document.body.appendChild(p)
  const w = p.getBoundingClientRect().width
  p.remove()
  return w > 0 ? w / 100 : 1
}
/** Sichtbare Fläche in CSS-Pixeln des Inhalts. */
export const viewSize = () => { const z = Number(document.body.style.zoom) || 1; return { width: window.innerWidth / z, height: window.innerHeight / z } }

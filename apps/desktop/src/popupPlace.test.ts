import { describe, expect, it } from 'vitest'
import { placePopup, taskbarEdge } from './popupPlace'

const D = { x: 0, y: 0, width: 1920, height: 1080 }
const inside = (r: { x: number; y: number; width: number; height: number }, w: typeof D) => r.x >= w.x && r.y >= w.y && r.x + r.width <= w.x + w.width && r.y + r.height <= w.y + w.height

describe('Popup-Position', () => {
  it('erkennt die Taskleiste an allen vier Seiten', () => {
    expect(taskbarEdge(D, { ...D, height: 1040 })).toBe('bottom')
    expect(taskbarEdge(D, { x: 0, y: 40, width: 1920, height: 1040 })).toBe('top')
    expect(taskbarEdge(D, { x: 48, y: 0, width: 1872, height: 1080 })).toBe('left')
    expect(taskbarEdge(D, { x: 0, y: 0, width: 1872, height: 1080 })).toBe('right')
    expect(taskbarEdge(D, D)).toBe('bottom') // automatisch ausgeblendet
  })
  it('unten: direkt über dem Symbol, mittig dazu', () => {
    const work = { ...D, height: 1040 }
    const r = placePopup({ x: 1700, y: 1040, width: 24, height: 40 }, { width: 280, height: 400 }, D, work)
    expect(r.y + r.height).toBe(1040 - 8)
    expect(Math.abs(r.x + r.width / 2 - 1712)).toBeLessThanOrEqual(1)
    expect(inside(r, work)).toBe(true)
  })
  it('Symbol ganz rechts: Popup bleibt auf dem Bildschirm', () => {
    const work = { ...D, height: 1040 }
    const r = placePopup({ x: 1900, y: 1040, width: 20, height: 40 }, { width: 360, height: 480 }, D, work)
    expect(r.x + r.width).toBeLessThanOrEqual(1920 - 8)
    expect(inside(r, work)).toBe(true)
  })
  it('Taskleiste oben, links und rechts', () => {
    const top = placePopup({ x: 1000, y: 0, width: 24, height: 40 }, { width: 300, height: 300 }, D, { x: 0, y: 40, width: 1920, height: 1040 })
    expect(top.y).toBe(48)
    const left = placePopup({ x: 0, y: 500, width: 48, height: 24 }, { width: 300, height: 300 }, D, { x: 48, y: 0, width: 1872, height: 1080 })
    expect(left.x).toBe(56); expect(Math.abs(left.y + 150 - 512)).toBeLessThanOrEqual(1)
    const right = placePopup({ x: 1872, y: 500, width: 48, height: 24 }, { width: 300, height: 300 }, D, { x: 0, y: 0, width: 1872, height: 1080 })
    expect(right.x + right.width).toBe(1872 - 8)
  })
  it('zweiter Monitor mit negativem Ursprung und Skalierung 200 % (DIP)', () => {
    const d2 = { x: -1280, y: 0, width: 1280, height: 720 } // 2560x1440 bei 200 %
    const w2 = { x: -1280, y: 0, width: 1280, height: 680 }
    const r = placePopup({ x: -100, y: 680, width: 16, height: 40 }, { width: 360, height: 480 }, d2, w2)
    expect(inside(r, w2)).toBe(true)
    expect(r.y + r.height).toBe(680 - 8)
  })
  it('zu große Popups werden auf die Arbeitsfläche verkleinert', () => {
    const w = { x: 0, y: 0, width: 400, height: 300 }
    const r = placePopup({ x: 200, y: 300, width: 20, height: 20 }, { width: 900, height: 900 }, { x: 0, y: 0, width: 400, height: 320 }, w)
    expect(r.width).toBeLessThanOrEqual(384); expect(r.height).toBeLessThanOrEqual(284)
    expect(inside(r, w)).toBe(true)
  })
})

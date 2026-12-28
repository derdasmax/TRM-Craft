/** Zahlen, Größen und Zeiten in der Sprache der App. Die Sprache von Windows oder Linux kann eine andere sein. */
const de = () => (typeof document === 'undefined' ? true : document.documentElement.lang !== 'en')
export const locale = (): string => (de() ? 'de-DE' : 'en-GB')
export const num = (v: number, decimals = 0): string => { const s = v.toFixed(decimals); return de() ? s.replace('.', ',') : s }
export const dateTime = (t: number | string): string => new Date(t).toLocaleString(locale(), { dateStyle: 'medium', timeStyle: 'short' })
export const day = (t: number | string): string => new Date(t).toLocaleDateString(locale(), { dateStyle: 'medium' })
export const clock = (t: number | string): string => new Date(t).toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' })

/** Versionen der App: Ein größeres Update heißt „2.2“, nicht „2.2.0“. */
export const appVersion = (v: string | null | undefined): string => (v ?? '').replace(/^(\d+\.\d+)\.0$/, '$1')

const KB = 1024, MB = KB * 1024, GB = MB * 1024
export function fileSize(bytes: number): string {
  if (bytes < KB) return `${bytes} B`
  if (bytes < MB) return `${num(bytes / KB, bytes < 10 * KB ? 1 : 0)} KB`
  if (bytes < GB) return `${num(bytes / MB, bytes < 10 * MB ? 1 : 0)} MB`
  return `${num(bytes / GB, bytes < 100 * GB ? 1 : 0)} GB`
}

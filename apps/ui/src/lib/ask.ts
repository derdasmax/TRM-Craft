/** Fragen in der App statt der grauen Fenster des Browsers: Text eingeben oder etwas bestätigen. */
export interface AskText { kind: 'text'; title: string; initial: string; label?: string; confirm?: string; resolve: (v: string | null) => void }
export interface AskConfirm { kind: 'confirm'; title: string; body?: string; confirm: string; danger: boolean; resolve: (v: boolean) => void }
export type AskRequest = AskText | AskConfirm

let listener: ((r: AskRequest) => void) | null = null
export const onAsk = (fn: ((r: AskRequest) => void) | null) => { listener = fn }

export function askText(title: string, initial = '', opts: { label?: string; confirm?: string } = {}): Promise<string | null> {
  return new Promise((resolve) => {
    if (!listener) return resolve(null)
    listener({ kind: 'text', title, initial, resolve, ...opts })
  })
}

/** Rückfrage. Der erste Satz wird zur Überschrift, der Rest zur Erklärung. Ohne Oberfläche gilt „Nein“. */
export function askConfirm(text: string, opts: { confirm?: string; danger?: boolean } = {}): Promise<boolean> {
  const cut = /^(.*?[?.!])\s+(\S[\s\S]*)$/.exec(text)
  return new Promise((resolve) => {
    if (!listener) return resolve(false)
    listener({ kind: 'confirm', title: cut?.[1] ?? text, body: cut?.[2], confirm: opts.confirm ?? 'OK', danger: opts.danger ?? false, resolve })
  })
}

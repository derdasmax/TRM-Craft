/** Eingabedialog in der App. `window.prompt` gibt es in Electron nicht, deshalb ersetzt dieser Dialog es. */
export interface AskRequest { title: string; initial: string; label?: string; confirm?: string; resolve: (v: string | null) => void }

let listener: ((r: AskRequest) => void) | null = null
export const onAsk = (fn: ((r: AskRequest) => void) | null) => { listener = fn }

export function askText(title: string, initial = '', opts: { label?: string; confirm?: string } = {}): Promise<string | null> {
  return new Promise((resolve) => {
    if (!listener) return resolve(null)
    listener({ title, initial, resolve, ...opts })
  })
}

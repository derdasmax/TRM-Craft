import { invoke } from './bridge'

/** Kopiert Text. Zuerst über die App selbst (funktioniert auch, wenn das Fenster gerade keinen Fokus hat), sonst über den Browser. */
export async function copyText(text: string): Promise<void> {
  try { await invoke('app.clipboard', { text }); return } catch { /* weiter */ }
  await navigator.clipboard.writeText(text)
}

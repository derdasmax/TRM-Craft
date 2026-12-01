import { sanitizeText } from './report'
import type { FetchLike } from '../download'

export const AI_MODEL = 'claude-haiku-5-5'

/**
 * Optional (standardmäßig aus): Bittet eine KI-Schnittstelle, einen unbekannten Fehler zu erklären.
 * Das Log wird vorher von persönlichen Daten bereinigt. Der Schlüssel gehört dem Benutzer.
 */
export async function explainWithAi(logLines: string[], apiKey: string, fetchImpl: FetchLike = fetch): Promise<string> {
  if (!apiKey.trim()) throw new Error('Kein API-Schlüssel hinterlegt.')
  const log = sanitizeText(logLines.slice(-120).join('\n')).slice(-6000)
  const res = await fetchImpl('https://api.anthropic.com/v1/messages', {
    method: 'POST',
    headers: { 'content-type': 'application/json', 'x-api-key': apiKey.trim(), 'anthropic-version': '2023-06-01', 'user-agent': 'TRM-Craft' },
    body: JSON.stringify({
      model: AI_MODEL, max_tokens: 700,
      system: 'Du hilfst Hobby-Betreibern von Minecraft-Servern. Erkläre den Fehler im Log auf Deutsch in einfachen Worten: 1) Was ist passiert, 2) Wahrscheinliche Ursache, 3) Konkrete Schritte zur Lösung. Maximal 150 Wörter. Wenn du unsicher bist, sag es.',
      messages: [{ role: 'user', content: `Das ist der Ausschnitt aus dem Server-Log:\n\n${log}` }],
    }),
  })
  if (!res.ok) throw new Error(res.status === 401 ? 'Der API-Schlüssel wurde abgelehnt.' : `Die KI-Schnittstelle antwortete mit Fehler ${res.status}.`)
  const j = (await res.json()) as { content?: { type: string; text?: string }[] }
  const text = j.content?.filter((c) => c.type === 'text').map((c) => c.text ?? '').join('\n').trim()
  if (!text) throw new Error('Die KI hat keine Antwort geliefert.')
  return text
}

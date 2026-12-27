// Erzeugt crates/trm-app/default-settings.json aus den Zod-Vorgaben in packages/core (einzige Quelle der Standardwerte).
// Aufruf:  pnpm exec tsx scripts/gen-default-settings.ts [--check]
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
import { defaultSettings } from '../packages/core/src/settings'

const file = new URL('../crates/trm-app/default-settings.json', import.meta.url)
const out = JSON.stringify(defaultSettings, null, 2) + '\n'
if (process.argv.includes('--check')) {
  if (!existsSync(file) || readFileSync(file, 'utf8') !== out) {
    console.error('default-settings.json ist veraltet: pnpm exec tsx scripts/gen-default-settings.ts')
    process.exit(1)
  }
  console.log('default-settings.json aktuell')
} else {
  writeFileSync(file, out)
  console.log('geschrieben')
}

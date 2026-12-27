// Erzeugt crates/trm-remote/command-roles.json aus packages/core/src/commands.ts (Quelle der Wahrheit für Befehle und Mindestrollen).
// Aufruf:  node scripts/gen-command-roles.mjs          (schreibt die Datei)
//          node scripts/gen-command-roles.mjs --check  (Fehler, wenn die Datei veraltet ist; läuft in der CI)
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
const src = readFileSync(new URL('../packages/core/src/commands.ts', import.meta.url), 'utf8')
const block = /export const commandRoles[^=]*=\s*\{([\s\S]*?)\n\}/.exec(src)
if (!block) throw new Error('commandRoles nicht gefunden')
const roles = {}
for (const m of block[1].matchAll(/^\s*'([\w.]+)':\s*'(viewer|moderator|admin|owner)'/gm)) roles[m[1]] = m[2]
if (Object.keys(roles).length < 100) throw new Error(`nur ${Object.keys(roles).length} Befehle gefunden – Format von commands.ts geändert?`)
const out = JSON.stringify(Object.fromEntries(Object.entries(roles).sort(([a], [b]) => a.localeCompare(b))), null, 2) + '\n'
const file = new URL('../crates/trm-remote/command-roles.json', import.meta.url)
if (process.argv.includes('--check')) {
  if (!existsSync(file) || readFileSync(file, 'utf8') !== out) { console.error('command-roles.json ist veraltet: node scripts/gen-command-roles.mjs ausführen.'); process.exit(1) }
  console.log(`command-roles.json aktuell (${Object.keys(roles).length} Befehle)`)
} else { writeFileSync(file, out); console.log(`${Object.keys(roles).length} Befehle geschrieben`) }

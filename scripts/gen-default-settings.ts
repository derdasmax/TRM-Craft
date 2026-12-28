// Erzeugt aus den Zod-Vorgaben in packages/core (einzige Quelle) für die Rust-Version:
//   crates/trm-app/default-settings.json  Standardwerte
//   crates/trm-app/settings-rules.json    Wertebereiche je Pfad (Auswahl, Minimum/Maximum, Länge, Muster)
// Aufruf:  pnpm exec tsx scripts/gen-default-settings.ts [--check]
import { readFileSync, writeFileSync, existsSync } from 'node:fs'
import { defaultSettings, SettingsSchema } from '../packages/core/src/settings'

type Rule = { enum?: string[]; min?: number; max?: number; int?: boolean; maxLen?: number; pattern?: string; maxItems?: number; origin?: boolean }
const rules: Record<string, Rule> = {}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function walk(schema: any, path: string): void {
  let s = schema
  while (['ZodDefault', 'ZodOptional', 'ZodNullable', 'ZodEffects'].includes(s._def.typeName)) s = s._def.innerType ?? s._def.schema
  const checks: { kind: string; value?: number; regex?: RegExp }[] = s._def.checks ?? []
  const num = (kind: string) => checks.find((c) => c.kind === kind)?.value
  switch (s._def.typeName) {
    case 'ZodObject':
      for (const [k, v] of Object.entries(s.shape)) walk(v, path ? `${path}.${k}` : k)
      return
    case 'ZodEnum':
      rules[path] = { enum: s._def.values }
      return
    case 'ZodNumber':
      rules[path] = { min: num('min'), max: num('max'), int: checks.some((c) => c.kind === 'int') || undefined }
      return
    case 'ZodString':
      rules[path] = { maxLen: num('max'), pattern: checks.find((c) => c.kind === 'regex')?.regex?.source }
      return
    case 'ZodArray': {
      // Listen aus Texten. Nur bei remote.allowedOrigins muss jede Angabe zusätzlich eine gültige Origin sein.
      let inner = s._def.type
      while (inner._def.typeName === 'ZodEffects') inner = inner._def.schema
      if (inner._def.typeName !== 'ZodString') throw new Error(`Unbekannte Liste ${path}: Regel in gen-default-settings.ts ergänzen`)
      rules[path] = { maxItems: s._def.maxLength?.value, maxLen: inner._def.checks.find((c: { kind: string }) => c.kind === 'max')?.value, pattern: inner._def.checks.find((c: { kind: string }) => c.kind === 'regex')?.regex?.source, origin: path === 'remote.allowedOrigins' || undefined }
      return
    }
    case 'ZodBoolean':
    case 'ZodRecord':
      return
    default:
      throw new Error(`Unbekannter Typ ${s._def.typeName} bei ${path}`)
  }
}
walk(SettingsSchema, '')

const targets: [URL, string][] = [
  [new URL('../crates/trm-app/default-settings.json', import.meta.url), JSON.stringify(defaultSettings, null, 2) + '\n'],
  [new URL('../crates/trm-app/settings-rules.json', import.meta.url), JSON.stringify(rules, null, 2) + '\n'],
]
for (const [file, out] of targets) {
  if (!process.argv.includes('--check')) writeFileSync(file, out)
  // Git unter Windows kann Zeilenenden umwandeln: nur den Inhalt vergleichen.
  else if (!existsSync(file) || readFileSync(file, 'utf8').replace(/\r\n/g, '\n') !== out) {
    console.error(`${file.pathname} ist veraltet: pnpm exec tsx scripts/gen-default-settings.ts`)
    process.exit(1)
  }
}
console.log(`Einstellungen: ${Object.keys(rules).length} Regeln`)

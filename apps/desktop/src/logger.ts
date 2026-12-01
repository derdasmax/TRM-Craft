import { appendFileSync, mkdirSync, renameSync, statSync } from 'node:fs'
import { join } from 'node:path'
import { dataDir } from './paths'

export type LogFile = 'main' | 'renderer'
export type LogLevel = 'INFO' | 'WARN' | 'ERROR'
const MAX_BYTES = 1_000_000

/** Ordner der Protokolldateien: %APPDATA%\TRM-Craft\logs (main.log, renderer.log, gpu.log). */
export function logDir(): string {
  const d = join(dataDir(), 'logs')
  mkdirSync(d, { recursive: true })
  return d
}

/** Schreibt eine Zeile ins Protokoll. Ab 1 MB wird die Datei nach `<name>.1.log` verschoben. Protokollieren darf nie stören. */
export function writeLog(file: LogFile, level: LogLevel, msg: string): void {
  try {
    const path = join(logDir(), `${file}.log`)
    try { if (statSync(path).size > MAX_BYTES) renameSync(path, join(logDir(), `${file}.1.log`)) } catch { /* Datei existiert noch nicht */ }
    appendFileSync(path, `${new Date().toISOString()} ${level} ${msg.replace(/\r?\n/g, '\n    ')}\n`)
  } catch { /* ignorieren */ }
}

// Ersatz für den playit-Agenten (nur für den E2E-Test): druckt den Verbindungslink, wartet auf „approve.flag“, schreibt dann den Schlüssel.
import { appendFileSync, existsSync, unlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
const dir = process.env.E2E_DIR
appendFileSync(join(dir, 'agent-starts.log'), `${Date.now()}\n`)
console.log('Open this link to finish setting up playit:\nhttps://playit.gg/claim/e2etest')
let approved = false
setInterval(() => {
  if (!approved && existsSync(join(dir, 'approve.flag'))) {
    approved = true
    writeFileSync(process.env.TRM_PLAYIT_SECRET_FILE, 'secret_key = "e2esecret0123456789abcdef"\n')
    console.log('Program approved. Finishing setup...')
  }
  if (existsSync(join(dir, 'crash.flag'))) { try { unlinkSync(join(dir, 'crash.flag')) } catch {} ; process.exit(1) }
}, 100)

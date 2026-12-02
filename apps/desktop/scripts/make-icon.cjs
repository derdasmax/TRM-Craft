// Erzeugt alle Icon-Formate aus build/logo.svg (Entwurf A „Würfel“).
// Aufruf: node scripts/make-icon.cjs   (benötigt playwright + ImageMagick „convert“)
const { chromium } = require('playwright')
const { execFileSync } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const build = path.join(__dirname, '../build')
const svg = fs.readFileSync(path.join(build, 'logo.svg'), 'utf8')
const sizes = [16, 24, 32, 48, 64, 128, 256, 512]
;(async () => {
  const b = await chromium.launch()
  const dir = path.join(build, 'icons'); fs.mkdirSync(dir, { recursive: true })
  for (const s of sizes) {
    const p = await b.newPage({ viewport: { width: s, height: s } })
    await p.setContent(`<body style="margin:0;background:transparent"><img src="data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}" width="${s}" height="${s}"></body>`)
    await p.screenshot({ path: path.join(dir, `${s}.png`), omitBackground: true }); await p.close()
  }
  await b.close()
  fs.copyFileSync(path.join(dir, '512.png'), path.join(build, 'icon.png'))
  execFileSync('convert', [16, 24, 32, 48, 64, 128, 256].map((s) => path.join(dir, `${s}.png`)).concat(path.join(build, 'icon.ico')))
  fs.copyFileSync(path.join(build, 'logo.svg'), path.join(__dirname, '../../ui/public/logo.svg'))
  fs.copyFileSync(path.join(dir, '32.png'), path.join(__dirname, '../../ui/public/favicon.png'))
})()

// Tray-Symbole: je Taskleisten-Thema (dark = dunkle Taskleiste) und Zustand (none/ok/warn) in 16/32/48 px.
;(async () => {
  const b = await chromium.launch()
  const dir = path.join(build, 'tray'); fs.mkdirSync(dir, { recursive: true })
  const dots = { none: '', ok: '#22c55e', warn: '#f5b301' }
  for (const theme of ['dark', 'light']) for (const [state, color] of Object.entries(dots)) {
    // Auf dunkler Taskleiste bekommt der Würfel einen hellen Rand, auf heller einen dunklen, damit er nie verschwindet.
    const ring = `<rect x="6" y="6" width="244" height="244" rx="52" fill="none" stroke="${theme === 'dark' ? '#ffffff66' : '#00000055'}" stroke-width="8"/>`
    const dot = color ? `<circle cx="204" cy="204" r="46" fill="${color}" stroke="${theme === 'dark' ? '#0b0f0d' : '#ffffff'}" stroke-width="12"/>` : ''
    const s = svg.replace('</svg>', `${ring}${dot}</svg>`)
    for (const px of [16, 32, 48]) {
      const p = await b.newPage({ viewport: { width: px, height: px } })
      await p.setContent(`<body style="margin:0;background:transparent"><img src="data:image/svg+xml;base64,${Buffer.from(s).toString('base64')}" width="${px}" height="${px}"></body>`)
      await p.screenshot({ path: path.join(dir, `${theme}-${state}-${px}.png`), omitBackground: true }); await p.close()
    }
  }
  await b.close()
})()

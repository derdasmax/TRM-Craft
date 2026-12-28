import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'
import type { Plugin } from 'vite'

/**
 * Lädt die Hauptschrift zusammen mit der Seite. Fehlt sie beim ersten Zeichnen, sucht das System erst Ersatzschriften,
 * das hielt den Start unter Linux um rund 200 ms auf (gemessen).
 * Ebenso der Hauptteil der App: Ohne den Hinweis fordert ihn erst der Startcode an, eine ganze Runde später.
 */
const preloadStart = (): Plugin => ({
  name: 'preload-start',
  transformIndexHtml: {
    order: 'post',
    handler: (_html, { bundle }) => {
      const file = Object.keys(bundle ?? {}).find((f) => /inter-latin-opsz-normal.*\.woff2$/.test(f))
      const parts = Object.values(bundle ?? {}).filter((f) => f.type === 'chunk')
      const main = parts.find((f) => f.name === 'start')
      // Der Einstieg steht schon als <script> in der Seite.
      const entry = parts.find((f) => f.isEntry)?.fileName
      const js = main ? [main.fileName, ...main.imports].filter((f) => f !== entry) : []
      return [
        ...(file ? [{ tag: 'link', attrs: { rel: 'preload', as: 'font', type: 'font/woff2', crossorigin: '', href: `./${file}` }, injectTo: 'head-prepend' as const }] : []),
        ...js.map((f) => ({ tag: 'link', attrs: { rel: 'modulepreload', crossorigin: '', href: `./${f}` }, injectTo: 'head' as const })),
      ]
    },
  },
})

export default defineConfig({
  base: './',
  plugins: [preloadStart(), react()],
  server: { port: 5173, strictPort: true },
  build: { outDir: 'dist', sourcemap: false },
  test: { environment: 'jsdom', globals: true },
})

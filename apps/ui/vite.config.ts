import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'
import type { Plugin } from 'vite'

/**
 * Lädt die Hauptschrift zusammen mit der Seite. Fehlt sie beim ersten Zeichnen, sucht das System erst Ersatzschriften,
 * das hielt den Start unter Linux um rund 200 ms auf (gemessen).
 */
const preloadFont = (): Plugin => ({
  name: 'preload-font',
  transformIndexHtml: {
    order: 'post',
    handler: (_html, { bundle }) => {
      const file = Object.keys(bundle ?? {}).find((f) => /inter-latin-opsz-normal.*\.woff2$/.test(f))
      return file ? [{ tag: 'link', attrs: { rel: 'preload', as: 'font', type: 'font/woff2', crossorigin: '', href: `./${file}` }, injectTo: 'head-prepend' }] : []
    },
  },
})

export default defineConfig({
  base: './',
  plugins: [preloadFont(), react()],
  server: { port: 5173, strictPort: true },
  build: { outDir: 'dist', sourcemap: false },
  test: { environment: 'jsdom', globals: true },
})

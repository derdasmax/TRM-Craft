import plugin from 'tailwindcss/plugin'

/** @type {import('tailwindcss').Config} */
export default {
  content: ['./index.html', './src/**/*.{ts,tsx}'],
  darkMode: ['class', '[data-theme="dark"]'],
  theme: {
    extend: {
      colors: Object.fromEntries(['bg', 'side', 'dim', 'surface', 'raised', 'line', 'fg', 'muted', 'quiet', 'accent', 'accent-2', 'accent-fg', 'danger', 'warn'].map((c) => [c, `rgb(var(--${c}) / <alpha-value>)`])),
      fontFamily: {
        sans: ['"Inter Variable"', '"Segoe UI Variable Text"', '"Segoe UI"', 'system-ui', 'sans-serif'],
        display: ['"Inter Variable"', '"Segoe UI Variable Display"', '"Segoe UI"', 'system-ui', 'sans-serif'],
        mono: ['"JetBrains Mono Variable"', '"Cascadia Mono"', 'Consolas', 'ui-monospace', 'monospace'],
      },
      borderRadius: { ctl: '10px', tile: '16px', card: '20px' },
      transitionTimingFunction: { out: 'cubic-bezier(0.23, 1, 0.32, 1)', spring: 'cubic-bezier(0.22, 0.9, 0.24, 1)' },
    },
  },
  plugins: [
    // Breite des Seitenbereichs statt des Fensters: Die Seitenleiste zählt so nie mit.
    plugin(({ addVariant }) => {
      for (const [n, w] of [['c-xs', 440], ['c-sm', 600], ['c-md', 760], ['c-lg', 980], ['c-xl', 1240]]) addVariant(n, `@container page (min-width: ${w}px)`)
      // Große und kompakte Ansicht (Seitenleiste mit Beschriftung oder nur Symbole).
      addVariant('large', 'html[data-shell="large"] &')
      addVariant('compact', 'html[data-shell="compact"] &')
    }),
  ],
}

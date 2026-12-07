import { readFileSync } from 'node:fs'
import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, type Plugin } from 'vite'

// The favicon and the manifest icon are assets/brand/porter-favicon.svg itself, not a copy in public/: the dev server
// answers /icon.svg with the file and the build writes it as dist/icon.svg. The file is porter-mark-16 with fixed
// colours that follow the system theme (build_brand.py), since currentColor is black outside a page
const ICON = path.resolve(import.meta.dirname, '../assets/brand/porter-favicon.svg')
function brandIcon(): Plugin {
  return {
    name: 'porter-brand-icon',
    configureServer(server) {
      server.middlewares.use('/icon.svg', (_req, res) => {
        res.setHeader('Content-Type', 'image/svg+xml')
        res.end(readFileSync(ICON))
      })
    },
    buildStart() {
      this.addWatchFile(ICON)
    },
    generateBundle() {
      this.emitFile({ type: 'asset', fileName: 'icon.svg', source: readFileSync(ICON) })
    },
  }
}

const DAEMON = 'http://127.0.0.1:7720'
// Подменяется только Origin самого dev-сервера; любой другой проходит как есть — и демон его отклонит
const DEV_ORIGINS = new Set(['http://localhost:7721', 'http://127.0.0.1:7721'])

export default defineConfig({
  plugins: [react(), tailwindcss(), brandIcon()],
  resolve: { alias: { '@': path.resolve(import.meta.dirname, 'src') } },
  server: {
    port: 7721,
    strictPort: true,
    // The header wordmark lives in the repository's brand folder, outside web/
    fs: { allow: ['.', '../assets/brand'] },
    proxy: {
      '/api': {
        target: DAEMON,
        changeOrigin: true,
        // changeOrigin меняет только Host; Origin вкладки (localhost:7721) демон отклоняет с 403 'origin'.
        configure: (proxy) => {
          proxy.on('proxyReq', (req) => {
            const origin = req.getHeader('origin')
            if (typeof origin === 'string' && DEV_ORIGINS.has(origin)) req.setHeader('origin', DAEMON)
          })
        },
      },
    },
  },
})

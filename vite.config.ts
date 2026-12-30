import { relative, resolve } from 'path'
import { readFile } from 'fs/promises'
import { defineConfig, type Plugin } from 'vite'
import react from '@vitejs/plugin-react'

/** La barra y el cartel de dictado son estáticos y Vite no los recarga: en desarrollo, sí. */
function reloadStatic(): Plugin {
  const dir = resolve('src/renderer/public')
  const pages: Record<string, string> = { '/eco/index.html': 'eco', '/dictado.html': 'dictado' }
  return {
    name: 'reload-static',
    apply: 'serve',
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const url = req.url?.split('?')[0] ?? ''
        if (!(url in pages)) return next()
        readFile(resolve(dir, url.slice(1)), 'utf8')
          .then((html) => server.transformIndexHtml(url, html))
          .then((html) => res.setHeader('Content-Type', 'text/html').end(html), next)
      })
      server.watcher.on('change', (file) => {
        const name = relative(dir, file).replaceAll('\\', '/')
        const page = Object.keys(pages).find((p) => name.startsWith(pages[p]))
        if (page) server.ws.send({ type: 'full-reload', path: page })
      })
    }
  }
}

export default defineConfig({
  root: resolve('src/renderer'),
  resolve: { alias: { '@renderer': resolve('src/renderer/src'), '@shared': resolve('src/shared') } },
  // El runtime de los plugins ya viene armado: con la recarga en caliente adentro no arranca.
  plugins: [react({ exclude: [/node_modules/, /runtime\.iife\.js/] }), reloadStatic()],
  server: { port: 5187, strictPort: true },
  build: { outDir: resolve('dist'), emptyOutDir: true, chunkSizeWarningLimit: 4000, target: 'es2022' }
})

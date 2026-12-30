// Exporta el diccionario inglés a JSON para que Rust use las mismas traducciones.
import { mkdirSync, writeFileSync } from 'node:fs'
import { createServer } from 'vite'

const vite = await createServer({ configFile: false, server: { middlewareMode: true, hmr: false, ws: false }, appType: 'custom', logLevel: 'error' })
const { en } = await vite.ssrLoadModule('/src/shared/i18n/en/index.ts')
mkdirSync('src-tauri/gen', { recursive: true })
writeFileSync('src-tauri/gen/en.json', JSON.stringify(en))
await vite.close()

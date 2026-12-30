// Arma el latest.json que lee el actualizador, a partir de los .sig que deja `tauri build`.
// Uso: node scripts/latest-json.mjs <versión> <url base de descarga> <carpeta con los archivos>
import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'

const PLATFORMS = { '.exe.sig': 'windows-x86_64', '.app.tar.gz.sig': 'darwin-aarch64', '.AppImage.sig': 'linux-x86_64' }
const [version, base, dir] = process.argv.slice(2)
const platforms = {}
for (const file of readdirSync(dir)) {
  const ext = Object.keys(PLATFORMS).find((e) => file.endsWith(e))
  if (!ext) continue
  if (platforms[PLATFORMS[ext]]) throw new Error(`Hay más de un archivo ${ext}`)
  platforms[PLATFORMS[ext]] = {
    signature: readFileSync(join(dir, file), 'utf8').trim(),
    url: `${base}/${encodeURIComponent(file.slice(0, -'.sig'.length))}`
  }
}
console.log(JSON.stringify({ version, pub_date: new Date().toISOString(), platforms }, null, 2))

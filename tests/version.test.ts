import { readFileSync } from 'node:fs'
import { expect, it } from 'vitest'

// La versión sale de package.json (instaladores, release y actualizaciones); Rust la
// lee de Cargo.toml (Ajustes y plugins). Si se separan, la app miente sobre cuál es.
it('package.json y Cargo.toml dicen la misma versión', () => {
  const { version } = JSON.parse(readFileSync('package.json', 'utf8')) as { version: string }
  const cargo = readFileSync('src-tauri/Cargo.toml', 'utf8')
  expect(/^version = "(.+)"/m.exec(cargo)?.[1]).toBe(version)
})

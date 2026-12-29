import { access, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

vi.mock('electron', () => ({ dialog: {} }))
const { GitService } = await import('../src/main/services/git')
const { moveToVault } = await import('../src/main/services/moveToVault')

const git = new GitService()
let base: string
let a: string
let b: string
const exists = (p: string): Promise<boolean> => access(p).then(() => true, () => false)
const history = async (dir: string, path: string): Promise<(string | null)[]> =>
  Promise.all((await git.noteHistory(dir, path)).map((v) => git.readAtOrNull(dir, v.oid, path)))

beforeEach(async () => {
  base = await mkdtemp(join(tmpdir(), 'geode-move-'))
  a = join(base, 'A')
  b = join(base, 'B')
  for (const d of [a, b]) {
    await mkdir(d)
    await git.ensureRepo(d)
  }
  await writeFile(join(b, 'Propia.md'), 'de B')
  await git.commit(b, 'B1')
  await mkdir(join(a, 'Proy'))
  await writeFile(join(a, 'Proy', 'Nota.md'), 'v1')
  await writeFile(join(a, 'Otra.md'), 'otra')
  await git.commit(a, 'primera')
  await writeFile(join(a, 'Proy', 'Nota.md'), 'v2')
  await git.commit(a, 'segunda')
})
afterEach(() => rm(base, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }))

describe('moveToVault', () => {
  it('mueve una nota con su historial, incluido lo no versionado', async () => {
    const original = await git.noteHistory(a, 'Proy/Nota.md')
    await writeFile(join(a, 'Proy', 'Nota.md'), 'v3')
    await moveToVault(git, a, b, 'Proy/Nota.md')

    expect(await exists(join(a, 'Proy', 'Nota.md'))).toBe(false)
    expect(await readFile(join(b, 'Proy', 'Nota.md'), 'utf8')).toBe('v3')
    expect(await history(b, 'Proy/Nota.md')).toEqual(['v1', 'v2', 'v3'])
    const moved = await git.noteHistory(b, 'Proy/Nota.md')
    expect(moved[0]).toMatchObject({ message: 'primera', timestamp: original[0].timestamp, author: original[0].author })
    // El origen conserva su historia y ambos quedan sin cambios pendientes.
    expect(await history(a, 'Proy/Nota.md')).toEqual(['v1', 'v2', 'v3'])
    expect(await git.changes(a)).toEqual([])
    expect(await git.changes(b)).toEqual([])
  })

  it('volver a una versión traída no borra el resto del cuaderno destino', async () => {
    await moveToVault(git, a, b, 'Proy')
    const [v1] = await git.noteHistory(b, 'Proy/Nota.md')
    await git.restoreTree(b, v1.oid)
    expect(await readFile(join(b, 'Proy', 'Nota.md'), 'utf8')).toBe('v1')
    expect(await readFile(join(b, 'Propia.md'), 'utf8')).toBe('de B')
    expect(await git.noteHistory(b, 'Propia.md')).toHaveLength(1)
  })

  it('el grafo del destino queda en una sola línea, padres después de hijos', async () => {
    await new Promise((r) => setTimeout(r, 1100)) // fecha original < fecha de llegada
    await writeFile(join(b, 'Propia.md'), 'de B, más nueva')
    await git.commit(b, 'B2')
    await moveToVault(git, a, b, 'Proy')
    const { commits } = await git.graph(b)
    const at = new Map(commits.map((c, i) => [c.oid, i]))
    for (const c of commits) {
      expect(c.lane).toBe(0)
      for (const p of c.parents) expect(at.get(p)!).toBeGreaterThan(at.get(c.oid)!)
    }
  })

  it('ida y vuelta no duplica versiones', async () => {
    await moveToVault(git, a, b, 'Proy')
    await moveToVault(git, b, a, 'Proy')
    expect(await history(a, 'Proy/Nota.md')).toEqual(['v1', 'v2', 'v2'])
    expect(await exists(join(b, 'Proy'))).toBe(false)
  })

  it('no pisa: si ya existe allá, falla y no cambia nada', async () => {
    await mkdir(join(b, 'Proy'))
    await writeFile(join(b, 'Proy', 'Nota.md'), 'ajena')
    await expect(moveToVault(git, a, b, 'Proy/Nota.md')).rejects.toThrow(/Ya existe/)
    expect(await readFile(join(a, 'Proy', 'Nota.md'), 'utf8')).toBe('v2')
    expect(await readFile(join(b, 'Proy', 'Nota.md'), 'utf8')).toBe('ajena')
  })

  it('si falla el versionado en destino, el origen queda intacto y no hay copia a medias', async () => {
    const roto = new GitService()
    roto.importPaths = () => Promise.reject(new Error('disco lleno'))
    await expect(moveToVault(roto, a, b, 'Proy')).rejects.toThrow('disco lleno')
    expect(await readFile(join(a, 'Proy', 'Nota.md'), 'utf8')).toBe('v2')
    expect(await exists(join(b, 'Proy'))).toBe(false)
  })

  it('lleva los adjuntos que usa; los compartidos también quedan en el origen', async () => {
    await mkdir(join(a, 'adjuntos'))
    await writeFile(join(a, 'adjuntos', 'sola.png'), new Uint8Array([1, 0, 255]))
    await writeFile(join(a, 'adjuntos', 'dos (1).png'), new Uint8Array([2]))
    await writeFile(join(a, 'Proy', 'Nota.md'), '![[sola.png]] ![x](../adjuntos/dos%20(1).png)')
    await writeFile(join(a, 'Otra.md'), '![[dos (1).png]]')
    await moveToVault(git, a, b, 'Proy/Nota.md')
    expect([...(await readFile(join(b, 'adjuntos', 'sola.png')))]).toEqual([1, 0, 255])
    expect(await exists(join(b, 'adjuntos', 'dos (1).png'))).toBe(true)
    expect(await exists(join(a, 'adjuntos', 'sola.png'))).toBe(false)
    expect(await exists(join(a, 'adjuntos', 'dos (1).png'))).toBe(true)
  })

  it('rechaza rutas internas, de afuera, el mismo cuaderno y un destino dentro de la carpeta', async () => {
    await expect(moveToVault(git, a, b, '.git')).rejects.toThrow(/No se puede mover/)
    await expect(moveToVault(git, a, b, '../B')).rejects.toThrow(/fuera del cuaderno/)
    await expect(moveToVault(git, a, a, 'Proy')).rejects.toThrow(/Ya está/)
    const dentro = join(a, 'Proy', 'Sub')
    await mkdir(dentro)
    await expect(moveToVault(git, a, dentro, 'Proy')).rejects.toThrow(/dentro de esa carpeta/)
  })

  it('funciona hacia un cuaderno sin versiones todavía', async () => {
    const c = join(base, 'C')
    await mkdir(c)
    await moveToVault(git, a, c, 'Proy/Nota.md')
    expect(await history(c, 'Proy/Nota.md')).toEqual(['v1', 'v2'])
  })
})

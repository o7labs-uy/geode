import { cp, mkdir, readFile, rm, stat } from 'node:fs/promises'
import { dirname, relative, sep } from 'node:path'
import { isAttachmentPath, resolveRelativeSrc } from '@shared/attachments'
import { baseName, isNotePath, parseWikilinks, resolveLink } from '@shared/links'
import { t } from '@shared/i18n'
import { withVaultLock } from '../fs/vaultLock'
import type { GitService } from './git'
import { VaultService } from './vault'

/** Destinos de enlaces Markdown `[..](destino)`; admite `<con espacios>` y paréntesis balanceados. */
const MD_LINK = /\]\(\s*(?:<([^>\n]+)>|((?:[^()\s]|\([^()\s]*\))+))/g

/** Adjuntos de la bóveda que usa una nota (wikilinks y enlaces Markdown). */
function attachmentsOf(text: string, notePath: string, files: string[]): string[] {
  const found = parseWikilinks(text).map((l) => resolveLink(l.target, files, notePath))
  for (const m of text.matchAll(MD_LINK)) found.push(resolveRelativeSrc(notePath, m[1] ?? m[2]))
  return found.filter((p): p is string => p !== null && isAttachmentPath(p) && files.includes(p))
}

/**
 * Mueve una nota o carpeta (misma ruta relativa) de un cuaderno a otro, con su
 * historial y los adjuntos que usa. Nunca pisa nada en el destino.
 *
 * ORDEN LOAD-BEARING ("nunca perdés nada"): versionar el origen → copiar →
 * versionar el destino → recién ahí borrar del origen. Un corte en cualquier punto
 * deja, a lo sumo, la nota en los dos lados.
 */
export async function moveToVault(git: GitService, fromRoot: string, toRoot: string, path: string): Promise<void> {
  const from = new VaultService()
  const to = new VaultService()
  const fromInfo = await from.setRoot(fromRoot)
  const toInfo = await to.setRoot(toRoot)

  const src = from.absPath(path) // validada dentro del cuaderno
  const rel = relative(fromInfo.root, src).split(sep).join('/')
  // `.git`, `.geode`, etc. no son contenido: moverlos rompería el cuaderno.
  if (rel.split('/').some((p) => p.startsWith('.'))) throw new Error(t('No se puede mover: {path}', { path: rel }))
  if (relative(fromInfo.root, toInfo.root) === '') throw new Error(t('Ya está en ese cuaderno'))
  if (`${toInfo.root}${sep}`.toLowerCase().startsWith(`${src}${sep}`.toLowerCase())) {
    throw new Error(t('El cuaderno de destino está dentro de esa carpeta'))
  }

  const inside = (p: string): boolean => p === rel || p.startsWith(`${rel}/`)
  const exists = (abs: string): Promise<boolean> => stat(abs).then(() => true, () => false)

  await withVaultLock(fromInfo.root, () => withVaultLock(toInfo.root, async () => {
    await git.ensureRepo(toInfo.root)
    // Todo lo pendiente del origen queda en su historial antes de tocar nada.
    await git.commit(fromInfo.root, t('Antes de mover "{name}"', { name: baseName(rel) }))

    const files = await from.listFiles()
    const used = new Set<string>()
    const otherTexts: string[] = []
    for (const note of files.filter(isNotePath)) {
      const text = await from.readNote(note)
      if (!inside(note)) otherTexts.push(text)
      else for (const a of attachmentsOf(text, note, files)) if (!inside(a)) used.add(a)
    }

    // Choques: se resuelven TODOS antes de copiar.
    const toCopy = [rel]
    if (await exists(to.absPath(rel))) throw new Error(t('Ya existe en el otro cuaderno: {path}', { path: rel }))
    for (const a of used) {
      if (!(await exists(to.absPath(a)))) toCopy.push(a)
      else if (!(await readFile(from.absPath(a))).equals(await readFile(to.absPath(a)))) {
        throw new Error(t('Ya existe en el otro cuaderno: {path}', { path: a }))
      }
    }

    const copied: string[] = []
    try {
      for (const p of toCopy) {
        const dest = to.absPath(p)
        await mkdir(dirname(dest), { recursive: true })
        copied.push(dest)
        await cp(from.absPath(p), dest, { recursive: true, force: false, errorOnExist: true })
      }
      await git.importPaths(
        toInfo.root,
        fromInfo.root,
        toCopy,
        t('Movió "{name}" desde "{vault}"', { name: baseName(rel), vault: fromInfo.name })
      )
    } catch (e) {
      // El origen sigue intacto: se deshace la copia a medias.
      for (const dest of copied) await rm(dest, { recursive: true, force: true }).catch(() => {})
      throw e
    }

    // Si otro programa editó el origen mientras se copiaba, esa edición queda versionada.
    await git.commit(fromInfo.root, t('Antes de mover "{name}"', { name: baseName(rel) }))
    // Un adjunto se va del origen sólo si ninguna nota que se queda lo nombra.
    const unused = [...used].filter(
      (a) => !otherTexts.some((x) => x.includes(baseName(a)) || x.includes(encodeURIComponent(baseName(a))))
    )
    try {
      for (const p of [rel, ...unused]) await rm(from.absPath(p), { recursive: true, force: true, maxRetries: 3 })
    } catch {
      throw new Error(t('Se copió al otro cuaderno, pero no se pudo quitar de este. Cerrá los programas que lo usen y eliminalo a mano.'))
    }
    await git.commit(fromInfo.root, t('Movió "{name}" a "{vault}"', { name: baseName(rel), vault: toInfo.name }))
  }))
}

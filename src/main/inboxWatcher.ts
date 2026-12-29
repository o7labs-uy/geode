import { BrowserWindow, ipcMain, shell } from 'electron'
import { mkdir, readFile } from 'node:fs/promises'
import { IPC, type ExternalChange, type InboxDraft, type InboxMode, type InboxMove, type InboxProject, type InboxProposal, type InboxResult, type InboxState, type InboxSuggestion } from '@shared/ipc'
import { t } from '@shared/i18n'
import type { Converse } from './services/agent'
import type { GitService } from './services/git'
import {
  applyInbox,
  checkAction,
  classifyInbox,
  dateOf,
  getInboxConfig,
  listInbox,
  resumeInbox,
  setInboxConfig,
  suggestProject,
  versionOf
} from './services/inbox'
import { VaultService } from './services/vault'

export interface InboxDeps {
  /** El cuaderno abierto. */
  vault: VaultService
  git: GitService
  /** Motor de IA que eligió el usuario, sin herramientas. */
  converse: Converse
  aiReady: () => Promise<boolean>
  /** Respaldo tras una versión nueva (nunca lanza). */
  backup: (root: string) => Promise<void>
}

const POLL_MS = 1500
/** En automático, cuánto tiene que llevar quieto un archivo: otro programa puede seguir escribiéndolo. */
const QUIET_MS = 30_000
const AI_TIMEOUT_MS = 180_000

/**
 * Conecta la bandeja con la ventana: la lista en vivo (se sondea, como
 * `startExternalChangeWatcher`: `fs.watch` no es confiable en todos los SO), la
 * propuesta de la IA y el modo automático.
 */
export function setupInbox({ vault, git, converse, aiReady, backup }: InboxDeps): void {
  /** Copia fija del cuaderno abierto: si el usuario cambia de cuaderno a mitad, nada se cruza. */
  const current = async (): Promise<VaultService> => {
    const info = vault.getInfo()
    if (!info) throw new Error(t('No hay cuaderno abierto'))
    const fixed = new VaultService()
    await fixed.setRoot(info.root)
    return fixed
  }
  const rootOf = (v: VaultService): string => v.getInfo()!.root
  const stateOf = async (v: VaultService): Promise<InboxState> => {
    const config = await getInboxConfig(v)
    return { root: rootOf(v), config, items: await listInbox(v, config) }
  }
  const send = (channel: string, payload: InboxState | ExternalChange): void => {
    for (const w of BrowserWindow.getAllWindows()) if (!w.isDestroyed()) w.webContents.send(channel, payload)
  }

  /**
   * Lo que ya se le pidió a la IA (o está en curso), por contenido y proyectos:
   * volver a abrir un archivo no paga otra llamada.
   * ponytail: viven hasta cerrar la app; guardarlas en disco si el costo molesta.
   */
  const drafts = new Map<string, Promise<unknown>>()

  const ask = async <T>(
    v: VaultService,
    file: string,
    mode: InboxMode,
    read: (source: string, projects: InboxProject[], converse: Converse, signal: AbortSignal) => Promise<T>
  ): Promise<{ version: string; answer: T }> => {
    const { config, items } = await stateOf(v)
    const item = items.find((i) => i.path === file)
    if (!item) throw new Error(t('Ese archivo ya no está en la bandeja: {path}', { path: file }))
    if (config.projects.length === 0) throw new Error(t('Elegí qué carpetas son proyectos en Ajustes → Bandeja.'))
    if (!(await aiReady())) throw new Error(t('Activá la IA en Ajustes para que Geode proponga cómo ordenarlo.'))
    const abs = v.absPath(file)
    const key = JSON.stringify([mode, abs, item.version, config.projects])
    let answer = drafts.get(key) as Promise<T> | undefined
    if (!answer) {
      answer = readFile(abs, 'utf8').then((source) =>
        read(source, config.projects, converse, AbortSignal.timeout(AI_TIMEOUT_MS))
      )
      drafts.set(key, answer)
      answer.catch(() => drafts.delete(key)) // un error sí se puede reintentar
    }
    return { version: item.version, answer: await answer }
  }
  const propose = async (v: VaultService, file: string): Promise<InboxDraft> => {
    const { version, answer } = await ask(v, file, 'transcript', classifyInbox)
    return { version, date: await dateOf(v.absPath(file)), proposal: answer }
  }
  const suggest = async (v: VaultService, file: string): Promise<InboxSuggestion> => {
    const { version, answer } = await ask(v, file, 'file', suggestProject)
    return { version, project: answer }
  }

  /** Último estado avisado a la ventana. */
  let last = ''
  const apply = async (v: VaultService, file: string, version: string, action: InboxProposal | InboxMove): Promise<InboxResult> => {
    const { root, config, items } = await stateOf(v)
    if (items.some((i) => i.path === file) && (await versionOf(v.absPath(file))) !== version) {
      throw new Error(t('El archivo cambió desde que se leyó. Volvé a leerlo antes de guardar.'))
    }
    const result = await applyInbox(git, root, config, file, action)
    // Sin esperar a la red. Al terminar se vuelve a avisar, para que la ventana muestre el respaldo al día.
    void backup(root).then(() => (last = ''))
    return result
  }

  ipcMain.handle(IPC.inboxState, async () => (vault.getInfo() ? stateOf(await current()) : null))
  ipcMain.handle(IPC.inboxSetConfig, async (_e, config: unknown) => {
    const v = await current()
    await setInboxConfig(v, config)
    return stateOf(v)
  })
  ipcMain.handle(IPC.inboxPropose, async (_e, file: unknown) => propose(await current(), String(file)))
  ipcMain.handle(IPC.inboxSuggest, async (_e, file: unknown) => suggest(await current(), String(file)))
  ipcMain.handle(IPC.inboxApply, async (_e, file: unknown, version: unknown, action: unknown) =>
    apply(await current(), String(file), String(version), checkAction(action))
  )
  ipcMain.handle(IPC.inboxOpenFolder, async () => {
    const v = await current()
    const dir = v.absPath((await getInboxConfig(v)).inbox)
    await mkdir(dir, { recursive: true })
    if (await shell.openPath(dir)) throw new Error(t('No se pudo abrir la carpeta de la bandeja'))
  })

  /** Lo que el modo automático ya intentó: si quedó esperando o falló, no se le vuelve a pedir a la IA. */
  const tried = new Set<string>()
  const runAuto = async (v: VaultService, state: InboxState): Promise<void> => {
    const { root, config, items } = state
    if (!config.auto || config.projects.length === 0) return
    const next = items.find((i) => Date.now() - i.arrived > QUIET_MS && !tried.has(`${root}|${i.path}|${i.version}`))
    if (!next || !(await aiReady())) return
    tried.add(`${root}|${next.path}|${next.version}`)
    // Con algo dudoso decide el usuario.
    let version: string
    let action: InboxProposal | InboxMove
    if (config.mode === 'file') {
      const found = await suggest(v, next.path)
      if (found.project === null) return
      version = found.version
      action = { folder: found.project }
    } else {
      const found = await propose(v, next.path)
      if (found.proposal.topics.length === 0 || found.proposal.topics.some((x) => x.project === null)) return
      version = found.version
      action = found.proposal
    }
    // También decide el usuario si cambió los ajustes mientras tanto.
    if (JSON.stringify(await getInboxConfig(v)) !== JSON.stringify(config)) return
    const { notes, saved } = await apply(v, next.path, version, action)
    if (vault.getInfo()?.root === root) {
      send(IPC.vaultExternalChange, { paths: [...notes, saved], author: t('La bandeja') })
    }
  }

  let resumed = ''
  let listing = false
  let working = false
  setInterval(() => {
    if (listing || !vault.getInfo()) return
    listing = true
    void (async () => {
      const v = await current()
      const root = rootOf(v)
      if (resumed !== root) {
        resumed = root
        await resumeInbox(git, root).catch((e) => console.warn('[bandeja] no se pudo retomar lo que quedó a medias:', e))
      }
      const state = await stateOf(v)
      if (vault.getInfo()?.root !== root) return
      const now = JSON.stringify(state)
      if (now !== last) {
        last = now
        send(IPC.inboxChanged, state)
      }
      if (working) return
      working = true
      void runAuto(v, state)
        .catch((e) => console.warn('[bandeja] el modo automático no pudo:', e instanceof Error ? e.message : e))
        .finally(() => (working = false))
    })()
      .catch(() => {}) // la carpeta del cuaderno no está (disco externo, etc.): se reintenta en la próxima pasada
      .finally(() => (listing = false))
  }, POLL_MS)
}

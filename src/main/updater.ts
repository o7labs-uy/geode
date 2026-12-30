import { app } from 'electron'
import electronUpdater from 'electron-updater'
import type { UpdateState } from '@shared/ipc'

/**
 * Actualizaciones desde los releases de GitHub (configurados en
 * electron-builder.yml). Windows y Linux descargan solos y se instalan al
 * reiniciar; macOS sólo avisa, porque sin firmar el sistema no deja reemplazar la app.
 */
const CHECK_EVERY_MS = 6 * 60 * 60_000
export const RELEASES_URL = 'https://github.com/chewax/geode/releases/latest'

let state: UpdateState = { status: 'idle', version: null }
let notify: (s: UpdateState) => void = () => {}

function set(status: UpdateState['status'], version: string | null = state.version): void {
  state = { status, version }
  notify(state)
}

export function updateState(): UpdateState {
  return state
}

/** Arranca la búsqueda periódica. Sin empaquetar no hay contra qué comparar: queda en 'unsupported'. */
export function setupUpdater(onChange: (s: UpdateState) => void): void {
  notify = onChange
  // En Linux sólo el AppImage sabe reemplazarse a sí mismo.
  if (!app.isPackaged || (process.platform === 'linux' && !process.env.APPIMAGE)) {
    set('unsupported')
    return
  }
  const { autoUpdater } = electronUpdater
  const canInstall = process.platform !== 'darwin'
  autoUpdater.autoDownload = canInstall
  autoUpdater.autoInstallOnAppQuit = canInstall
  autoUpdater.on('update-available', (i) => set(canInstall ? 'downloading' : 'available', i.version))
  autoUpdater.on('update-not-available', () => set('latest', null))
  autoUpdater.on('update-downloaded', (i) => set('ready', i.version))
  autoUpdater.on('error', (e) => {
    console.warn('[updater]', e.message)
    // Una versión ya descargada se puede instalar igual.
    if (state.status !== 'ready') set('error', null)
  })
  void checkForUpdates()
  setInterval(() => void checkForUpdates(), CHECK_EVERY_MS)
}

export async function checkForUpdates(): Promise<UpdateState> {
  if (!['unsupported', 'checking', 'downloading', 'ready'].includes(state.status)) {
    set('checking', null)
    // El fallo (sin internet, p. ej.) ya llega por el evento 'error'.
    await electronUpdater.autoUpdater.checkForUpdates().catch(() => null)
  }
  return state
}

/** Cierra, instala en silencio y vuelve a abrir. Quien llama ya guardó todo. */
export function installUpdate(): void {
  electronUpdater.autoUpdater.quitAndInstall(true, true)
}

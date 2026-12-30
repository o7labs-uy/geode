import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { CloudDownload, CloudOff, Plus, X, Lock, Globe, RefreshCw, Cloud, HardDrive, FolderCog, AlertTriangle } from 'lucide-react'
import type { DeviceFlowStart, GithubRepoInfo, VaultInfo } from '@shared/ipc'
import { t } from '@shared/i18n'

/** Pestañas del diálogo: local (sin cuenta), traer de GitHub o crear con respaldo. */
export type NewNotebookMode = 'local' | 'clone' | 'create'

// Electron envuelve los rejects de IPC como "Error invoking remote method '<canal>': Error: <msg>".
const IPC_WRAPPER = /^Error invoking remote method '[^']*':\s*(?:[A-Za-z]*Error:\s*)?/

/** Mensaje de error sin el envoltorio de IPC de Electron. */
export function cleanError(e: unknown): string {
  return e instanceof Error ? e.message.replace(IPC_WRAPPER, '').trim() : String(e)
}

/** Une carpeta + nombre con el separador de la ruta (\ en Windows, / en el resto). */
export function joinPath(dir: string, name: string): string {
  const sep = dir.includes('\\') ? '\\' : '/'
  return dir.endsWith(sep) ? dir + name : dir + sep + name
}

/**
 * Diálogo "Nuevo cuaderno". Por defecto crea un cuaderno LOCAL (versionado con
 * git, sin cuenta ni nube): el respaldo en GitHub es opcional y vive en las otras
 * dos pestañas (traer uno respaldado / crear uno ya respaldado), que recién ahí
 * piden conectar la cuenta. La carpeta la elige el usuario en un diálogo nativo
 * (lo abre el main). onReady recibe el cuaderno listo para abrirlo.
 */
export function NewVaultDialog({
  githubConnected,
  initialMode = 'local',
  onReady,
  onClose
}: {
  githubConnected: boolean
  initialMode?: NewNotebookMode
  onReady: (info: VaultInfo) => void
  onClose: () => void
}): JSX.Element {
  const [connected, setConnected] = useState(githubConnected)
  const [device, setDevice] = useState<DeviceFlowStart | null>(null)
  const [connecting, setConnecting] = useState(false)
  const [mode, setMode] = useState<NewNotebookMode>(initialMode)
  const [repos, setRepos] = useState<GithubRepoInfo[] | null>(null)
  const [selected, setSelected] = useState<string | null>(null) // cloneUrl elegida
  const [name, setName] = useState('')
  const [isPrivate, setIsPrivate] = useState(true)
  const [busy, setBusy] = useState(false)
  // Carpeta donde se va a crear el cuaderno (adentro, una subcarpeta con su nombre).
  // null = todavía no llegó la ubicación por defecto del main.
  const [location, setLocation] = useState<string | null>(null)
  const [customLocation, setCustomLocation] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const connect = async (): Promise<void> => {
    setConnecting(true)
    setError(null)
    try {
      setDevice(await window.geode.github.startDeviceFlow()) // abre github.com + muestra código
      await window.geode.github.completeDeviceFlow() // espera la autorización
      setConnected(true)
      setDevice(null)
    } catch (e) {
      setError(cleanError(e))
    } finally {
      setConnecting(false)
    }
  }

  useEffect(() => {
    void window.geode.vault.defaultLocation().then((d) => setLocation((cur) => cur ?? d))
  }, [])

  // En la ventana y no en el diálogo: tiene que andar aunque no haya nada enfocado.
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])

  // Elige la ubicación (no crea nada): el cuaderno se crea recién con "Crear y abrir".
  const chooseLocation = async (): Promise<void> => {
    try {
      const picked = await window.geode.vault.pickLocation()
      if (picked) {
        setLocation(picked)
        setCustomLocation(true)
      }
    } catch (e) {
      setError(cleanError(e))
    }
  }

  useEffect(() => {
    if (!connected || mode !== 'clone') return
    let cancelled = false
    setRepos(null)
    setError(null)
    void (async () => {
      try {
        const list = await window.geode.github.listRepos()
        if (!cancelled) setRepos(list)
      } catch (e) {
        if (!cancelled) setError(cleanError(e))
      }
    })()
    return () => {
      cancelled = true
    }
  }, [connected, mode])

  const doClone = async (): Promise<void> => {
    if (!selected) return
    setBusy(true)
    setError(null)
    try {
      const info = await window.geode.vault.cloneFromGithub(selected)
      if (info) onReady(info) // null = el usuario canceló el diálogo de carpeta
    } catch (e) {
      setError(cleanError(e))
    } finally {
      setBusy(false)
    }
  }

  // Cuaderno local: sin GitHub, en `<ubicación>/<nombre>`.
  const doCreateLocal = async (): Promise<void> => {
    setBusy(true)
    setError(null)
    try {
      const info = await window.geode.vault.createLocal(name.trim(), customLocation ? location ?? undefined : undefined)
      if (info) onReady(info)
    } catch (e) {
      setError(cleanError(e))
    } finally {
      setBusy(false)
    }
  }

  const doCreate = async (): Promise<void> => {
    if (!name.trim()) return
    setBusy(true)
    setError(null)
    try {
      const info = await window.geode.vault.createWithRepo(name.trim(), isPrivate, customLocation ? location ?? undefined : undefined)
      if (info) onReady(info)
    } catch (e) {
      setError(cleanError(e))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div className="modal newvault-modal" role="dialog" aria-modal="true" aria-label={t('Nuevo cuaderno')} onClick={(e) => e.stopPropagation()}>
        <div className="nv-head">
          <h2>{t('Nuevo cuaderno')}</h2>
          <button className="icon-btn" onClick={onClose} aria-label={t('Cerrar')}>
            <X size={16} />
          </button>
        </div>

        <div className="nv-tabs" role="group" aria-label={t('Nuevo cuaderno')}>
          <button aria-pressed={mode === 'local'} onClick={() => setMode('local')}>
            <HardDrive size={14} /> {t('En este equipo')}
          </button>
          <button aria-pressed={mode === 'clone'} onClick={() => setMode('clone')}>
            <CloudDownload size={14} /> {t('Traer de la nube')}
          </button>
          <button aria-pressed={mode === 'create'} onClick={() => setMode('create')}>
            <Cloud size={14} /> {t('Crear en la nube')}
          </button>
        </div>

        {mode === 'local' ? (
          <div className="nv-body nv-pane">
            <label className="nv-label" htmlFor="nv-name">{t('Nombre del cuaderno')}</label>
            <input
              id="nv-name"
              className="nv-input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !busy && location) void doCreateLocal()
              }}
              placeholder={t('mi-cuaderno')}
              autoFocus
            />
            <span className="nv-label">{t('Ubicación')}</span>
            <div className="nv-location">
              <span className="nv-location-path" title={location ?? ''}>
                {location ? joinPath(location, name.trim() || t('Cuaderno')) : '…'}
              </span>
              <button disabled={busy} onClick={() => void chooseLocation()}>
                <FolderCog size={14} /> {t('Cambiar…')}
              </button>
            </div>
            <p className="hint">
              {t('Todo su historial queda en tu equipo. No hace falta ninguna cuenta: podés respaldarlo en la nube cuando quieras.')}
            </p>
            <div className="nv-actions">
              <button onClick={onClose}>{t('Cancelar')}</button>
              <button className="primary" disabled={busy || !location} onClick={() => void doCreateLocal()}>
                {busy ? <RefreshCw size={14} className="spin" /> : <Plus size={14} />} {t('Crear y abrir')}
              </button>
            </div>
          </div>
        ) : !connected ? (
          <div className="nv-body nv-pane">
            <div className="nv-connect">
              <Cloud size={28} strokeWidth={1.5} />
              {device ? (
                <>
                  <p>{t('Escribí este código en la página que se abrió:')}</p>
                  <b className="nv-code">{device.userCode}</b>
                  <p className="hint">{t('Esperando autorización…')}</p>
                </>
              ) : (
                <p>{t('Para respaldar o traer cuadernos de la nube, conectá tu cuenta.')}</p>
              )}
            </div>
            <div className="nv-actions">
              <button onClick={onClose}>{t('Cancelar')}</button>
              {!device && (
                <button className="primary" disabled={connecting} onClick={() => void connect()}>
                  {connecting && <RefreshCw size={14} className="spin" />} {t('Conectar mi cuenta')}
                </button>
              )}
            </div>
          </div>
        ) : mode === 'clone' ? (
          <div className="nv-body nv-pane">
            {!repos ? (
              <p className="plugin-empty">{t('Buscando tus cuadernos respaldados…')}</p>
            ) : repos.length === 0 ? (
              <p className="plugin-empty">{t('Todavía no tenés cuadernos respaldados en tu cuenta.')}</p>
            ) : (
              <ul className="nv-repos">
                {repos.map((r) => (
                  <li
                    key={r.fullName}
                    className={`nv-repo${selected === r.cloneUrl ? ' sel' : ''}`}
                    onClick={() => setSelected(r.cloneUrl)}
                  >
                    <span className="nv-repo-name">{r.fullName}</span>
                    <span className="nv-repo-vis">
                      {r.private ? (
                        <>
                          <Lock size={11} /> {t('privado')}
                        </>
                      ) : (
                        <>
                          <Globe size={11} /> {t('público')}
                        </>
                      )}
                    </span>
                  </li>
                ))}
              </ul>
            )}
            <p className="hint">{t('Vas a elegir una carpeta vacía en tu equipo donde guardar la copia.')}</p>
            <div className="nv-actions">
              <button onClick={onClose}>{t('Cancelar')}</button>
              <button className="primary" disabled={!selected || busy} onClick={() => void doClone()}>
                {busy ? <RefreshCw size={14} className="spin" /> : <CloudDownload size={14} />} {t('Traer y abrir')}
              </button>
            </div>
          </div>
        ) : (
          <div className="nv-body nv-pane">
            <label className="nv-label" htmlFor="nv-name">{t('Nombre del cuaderno')}</label>
            <input
              id="nv-name"
              className="nv-input"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t('mi-cuaderno')}
              autoFocus
            />
            <label className="nv-check">
              <input
                type="checkbox"
                checked={isPrivate}
                onChange={(e) => setIsPrivate(e.target.checked)}
              />
              {t('Privado (solo vos lo ves)')}
            </label>
            <span className="nv-label">{t('Ubicación')}</span>
            <div className="nv-location">
              <span className="nv-location-path" title={location ?? ''}>
                {location ? joinPath(location, name.trim() || t('Cuaderno')) : '…'}
              </span>
              <button disabled={busy} onClick={() => void chooseLocation()}>
                <FolderCog size={14} /> {t('Cambiar…')}
              </button>
            </div>
            <div className="nv-actions">
              <button onClick={onClose}>{t('Cancelar')}</button>
              <button className="primary" disabled={!name.trim() || busy || !location} onClick={() => void doCreate()}>
                {busy ? <RefreshCw size={14} className="spin" /> : <Plus size={14} />} {t('Crear y abrir')}
              </button>
            </div>
          </div>
        )}
        {error && (
          <p className="modal-error">
            {mode === 'local' ? <AlertTriangle size={14} /> : <CloudOff size={14} />} {error}
          </p>
        )}
      </div>
    </div>
  )
}

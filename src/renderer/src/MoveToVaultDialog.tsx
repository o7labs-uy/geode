import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { FolderCog, FolderOutput } from 'lucide-react'
import type { TreeNode, VaultInfo } from '@shared/ipc'
import { t } from '@shared/i18n'
import { cleanError, joinPath } from './NewVaultDialog'

/** Valor del selector para "Nuevo cuaderno…" (ninguna ruta es vacía). */
const NEW = ''

interface MoveToVaultDialogProps {
  /** Nota o carpeta que se mueve. */
  node: TreeNode
  /** Cuadernos posibles (sin el actual; puede no haber ninguno). */
  vaults: VaultInfo[]
  /** Hace el traslado; si lanza, el diálogo muestra el error y sigue abierto. */
  onConfirm: (target: VaultInfo, backup: boolean) => Promise<void>
  /** Hay cuenta de GitHub conectada: se puede respaldar el cuaderno nuevo. */
  githubConnected: boolean
  onClose: () => void
}

/** Elige a qué cuaderno (existente o nuevo) mover una nota o carpeta. No se cierra mientras se mueve. */
export function MoveToVaultDialog({ node, vaults, onConfirm, githubConnected, onClose }: MoveToVaultDialogProps): JSX.Element {
  const [root, setRoot] = useState(vaults[0]?.root ?? NEW)
  const [name, setName] = useState('')
  const [location, setLocation] = useState<string | null>(null)
  /** Cuaderno creado acá: si el traslado falla, reintentar no crea otro. */
  const [created, setCreated] = useState<VaultInfo | null>(null)
  const [backup, setBackup] = useState(true)
  const [moving, setMoving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const close = (): void => { if (!moving) onClose() }

  const options = created && !vaults.some((v) => v.root === created.root) ? [created, ...vaults] : vaults
  /** El destino es nuevo (por crear, o creado en un intento anterior que falló). */
  const isNew = root === NEW || root === created?.root
  const ready = root !== NEW || (name.trim() !== '' && location !== null)

  useEffect(() => {
    void window.geode.vault.defaultLocation().then((d) => setLocation((cur) => cur ?? d))
  }, [])

  const chooseLocation = async (): Promise<void> => {
    try {
      const picked = await window.geode.vault.pickLocation()
      if (picked) setLocation(picked)
    } catch (e) {
      setError(cleanError(e))
    }
  }

  const move = async (): Promise<void> => {
    if (!ready || moving) return
    setMoving(true)
    setError(null)
    try {
      let target = options.find((v) => v.root === root) ?? null
      if (root === NEW) {
        target = await window.geode.vault.createLocal(name.trim(), location ?? undefined, false)
        if (target) {
          setCreated(target)
          setRoot(target.root)
        }
      }
      if (!target) throw new Error(t('No se pudo mover el elemento.'))
      await onConfirm(target, isNew && githubConnected && backup)
    } catch (e) {
      setError(cleanError(e))
      setMoving(false)
    }
  }

  return (
    <div className="modal-overlay" onClick={close}>
      <div
        className="modal"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => { if (e.key === 'Escape') { e.preventDefault(); close() } }}
      >
        <h2>
          <FolderOutput size={18} />{' '}
          {t('Mover "{name}" a otro cuaderno', { name: node.isDir ? node.name : node.name.replace(/\.md$/i, '') })}
        </h2>
        <label className="field-label" htmlFor="move-to-vault">{t('Cuaderno de destino')}</label>
        <select
          id="move-to-vault"
          className="text-input"
          autoFocus
          disabled={moving}
          value={root}
          onChange={(e) => setRoot(e.target.value)}
        >
          {/* La ruta distingue cuadernos con el mismo nombre. */}
          {options.map((v) => <option key={v.root} value={v.root}>{`${v.name} — ${v.root}`}</option>)}
          <option value={NEW}>{t('Nuevo cuaderno…')}</option>
        </select>
        {root === NEW && (
          <>
            <label className="field-label" htmlFor="move-new-name">{t('Nombre del cuaderno')}</label>
            <input
              id="move-new-name"
              className="text-input"
              autoFocus
              disabled={moving}
              value={name}
              onChange={(e) => setName(e.target.value)}
              onKeyDown={(e) => { if (e.key === 'Enter') void move() }}
            />
            <label className="field-label">{t('Ubicación')}</label>
            <div className="nv-location">
              <span className="nv-location-path" title={location ?? ''}>
                {location ? joinPath(location, name.trim() || t('Cuaderno')) : '…'}
              </span>
              <button disabled={moving} onClick={() => void chooseLocation()}>
                <FolderCog size={14} /> {t('Cambiar…')}
              </button>
            </div>
          </>
        )}
        {isNew && (
          <>
            <label className="remove-vault-check">
              <input
                type="checkbox"
                checked={githubConnected && backup}
                disabled={!githubConnected || moving}
                onChange={(e) => setBackup(e.target.checked)}
              />
              {t('Respaldar en GitHub (repositorio privado)')}
            </label>
            {!githubConnected && <p className="hint">{t('Conectá tu cuenta de GitHub en Ajustes')}</p>}
          </>
        )}
        <p className="modal-sub">
          {t('Se mueve con su historial y las imágenes que usa. Los enlaces desde notas que se quedan acá dejarán de funcionar.')}
        </p>
        <p className="modal-sub">
          {t('Este cuaderno conserva las versiones anteriores en su historial, y un agente con acceso a él todavía puede leerlas.')}
        </p>
        {error && <p className="modal-error" role="alert">{error}</p>}
        <div className="modal-actions">
          <button disabled={moving} onClick={close}>{t('Cancelar')}</button>
          <button className="primary" disabled={moving || !ready} onClick={() => void move()}>
            {moving ? t('Moviendo…') : root === NEW ? t('Crear y mover') : t('Mover')}
          </button>
        </div>
      </div>
    </div>
  )
}

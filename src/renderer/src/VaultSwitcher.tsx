import type { JSX } from 'react'
import { Check, FolderOpen, CloudDownload, Plus, Trash2 } from 'lucide-react'
import type { VaultInfo } from '@shared/ipc'
import { t } from '@shared/i18n'

export interface VaultSwitcherProps {
  /** Cuaderno activo (para marcarlo con el check). */
  current: VaultInfo
  /** Cuadernos conocidos a listar. */
  vaults: VaultInfo[]
  /** Cambiar a un cuaderno ya conocido por su ruta. */
  onSwitch: (root: string) => void
  /** "Abrir carpeta…": abre una carpeta existente como cuaderno. */
  onManage: () => void
  /** "Nuevo cuaderno…" / "Traer de GitHub…": abre el diálogo de cuaderno nuevo en esa pestaña. */
  onNew: (mode: 'local' | 'clone') => void
  /** Da de baja un cuaderno: abre el diálogo de confirmación de baja. */
  onRemove: (vault: VaultInfo) => void
}

/**
 * Lista de cuadernos (check en el activo) y las acciones "Nuevo cuaderno…" (local,
 * sin cuenta), "Abrir carpeta…" y "Traer de GitHub…". Es la vista Cuadernos de la
 * barra lateral.
 */
export function VaultSwitcher({
  current,
  vaults,
  onSwitch,
  onManage,
  onNew,
  onRemove
}: VaultSwitcherProps): JSX.Element {
  return (
    <ul className="vault-menu vault-panel">
      {vaults.map((v) => (
        <li
          key={v.root}
          className={v.root === current.root ? 'sel' : ''}
          title={v.root}
          onClick={() => {
            if (v.root !== current.root) onSwitch(v.root)
          }}
        >
          <span className="vault-menu-name">{v.name}</span>
          {v.root === current.root && <Check size={14} />}
          <button
            className="icon-btn vault-menu-remove"
            title={t('Quitar cuaderno…')}
            onClick={(e) => {
              e.stopPropagation()
              onRemove(v)
            }}
          >
            <Trash2 size={14} />
          </button>
        </li>
      ))}
      <li className="vault-menu-sep" />
      <li
        className="vault-menu-manage"
        onClick={() => {
          onNew('local')
        }}
      >
        <Plus size={14} /> {t('Nuevo cuaderno…')}
      </li>
      <li
        className="vault-menu-manage"
        onClick={() => {
          onManage()
        }}
      >
        <FolderOpen size={14} /> {t('Abrir carpeta…')}
      </li>
      <li
        className="vault-menu-manage"
        onClick={() => {
          onNew('clone')
        }}
      >
        <CloudDownload size={14} /> {t('Traer de GitHub…')}
      </li>
    </ul>
  )
}

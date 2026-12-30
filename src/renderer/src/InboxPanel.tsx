import type { JSX } from 'react'
import { FolderOpen, Settings, Trash2 } from 'lucide-react'
import type { InboxItem, InboxState } from '@shared/ipc'
import { displayName } from '@shared/links'
import { intlLocale, t } from '@shared/i18n'
import { FolderField } from './InboxSettings'

/** Hora de llegada si es de hoy; si no, el día. */
function when(ms: number): string {
  const d = new Date(ms)
  return d.toDateString() === new Date().toDateString()
    ? d.toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleDateString(intlLocale(), { day: 'numeric', month: 'numeric' })
}

export interface InboxFolderProps {
  state: InboxState
  /** Carpetas del cuaderno, para sugerirlas. */
  folders: string[]
  onSave: (folder: string) => void
  onOpenFolder: () => void
  /** Ajustes → Bandeja: proyectos, transcripciones y modo automático. */
  onOpenSettings: () => void
}

/** Configuración de la bandeja a mano: qué carpeta es, abrirla y el resto de los ajustes. */
export function InboxFolder({ state, folders, onSave, onOpenFolder, onOpenSettings }: InboxFolderProps): JSX.Element {
  const { root, config } = state
  // Ruta completa: es donde hay que dejar los archivos.
  const full = [root, ...config.inbox.split('/')].join(root.includes('\\') ? '\\' : '/')
  return (
    <div className="inbox-config">
      <FolderField id="inbox-view-folder" label={t('Carpeta')} value={config.inbox} folders={folders} onSave={onSave} />
      <p className="inbox-folder">{full}</p>
      <button onClick={onOpenFolder}><FolderOpen size={14} /> {t('Abrir la carpeta')}</button>
      <button onClick={onOpenSettings}><Settings size={14} /> {t('Proyectos y más ajustes')}</button>
    </div>
  )
}

export interface InboxPanelProps {
  items: InboxItem[]
  openPath: string | null
  /** Durante el viaje en el tiempo no se ordena nada. */
  disabled: boolean
  onOpen: (path: string) => void
  /** Pide eliminarlo (la app confirma antes). */
  onDelete: (path: string) => void
}

/** Lo que otros programas dejaron en la carpeta de la bandeja y todavía no se ordenó. */
export function InboxPanel({ items, openPath, disabled, onOpen, onDelete }: InboxPanelProps): JSX.Element {
  if (items.length === 0) {
    return (
      <div className="tree-empty">
        <p>{t('Nada por ordenar. Los archivos Markdown (.md) que dejes en la carpeta de la bandeja aparecen acá.')}</p>
      </div>
    )
  }
  return (
    <ul className="inbox-list">
      {items.map((i) => (
        <li key={i.path} className="inbox-row">
          <button
            className={`inbox-item${i.path === openPath ? ' active' : ''}`}
            aria-current={i.path === openPath}
            title={i.path}
            disabled={disabled}
            onClick={() => onOpen(i.path)}
            onKeyDown={(e) => {
              if (e.key !== 'Delete') return
              e.preventDefault()
              onDelete(i.path)
            }}
          >
            <span className="inbox-item-head">
              <span className="inbox-item-name">{displayName(i.path)}</span>
              <span className="inbox-item-time">{when(i.arrived)}</span>
            </span>
            <span className="inbox-item-preview">{i.preview}</span>
          </button>
          {!disabled && (
            <button
              className="node-del"
              title={t('Eliminar')}
              aria-label={t('Eliminar {name}', { name: displayName(i.path) })}
              onClick={() => onDelete(i.path)}
            >
              <Trash2 size={13} />
            </button>
          )}
        </li>
      ))}
    </ul>
  )
}

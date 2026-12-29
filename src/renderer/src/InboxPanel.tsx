import type { JSX } from 'react'
import { Trash2 } from 'lucide-react'
import type { InboxItem } from '@shared/ipc'
import { displayName } from '@shared/links'
import { intlLocale, t } from '@shared/i18n'

/** Hora de llegada si es de hoy; si no, el día. */
function when(ms: number): string {
  const d = new Date(ms)
  return d.toDateString() === new Date().toDateString()
    ? d.toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })
    : d.toLocaleDateString(intlLocale(), { day: 'numeric', month: 'numeric' })
}

export interface InboxPanelProps {
  items: InboxItem[]
  /** Carpeta de la bandeja, para explicar de dónde sale la lista. */
  folder: string
  openPath: string | null
  /** Durante el viaje en el tiempo no se ordena nada. */
  disabled: boolean
  onOpen: (path: string) => void
  /** Pide eliminarlo (la app confirma antes). */
  onDelete: (path: string) => void
}

/** Lo que otros programas dejaron en la carpeta de la bandeja y todavía no se ordenó. */
export function InboxPanel({ items, folder, openPath, disabled, onOpen, onDelete }: InboxPanelProps): JSX.Element {
  if (items.length === 0) {
    return (
      <div className="tree-empty">
        <p>{t('Lo que otros programas dejen en la carpeta «{folder}» aparece acá.', { folder })}</p>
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

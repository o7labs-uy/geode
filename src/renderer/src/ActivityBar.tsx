import type { JSX } from 'react'
import { Files, Inbox, NotebookTabs, PanelLeftClose, PanelLeftOpen, Settings as SettingsIcon, type LucideIcon } from 'lucide-react'
import { t } from '@shared/i18n'

/** Vistas de la barra lateral. */
export type SidebarViewId = 'notas' | 'bandeja' | 'cuadernos'

export interface ActivityBarProps {
  /** Vista activa de la barra lateral. */
  view: SidebarViewId
  onView: (view: SidebarViewId) => void
  /** Barra lateral oculta: queda sólo este riel. */
  collapsed: boolean
  onToggleCollapsed: () => void
  /** Atajo vigente para ocultarla, ya legible. */
  toggleKey: string
  /** Archivos sin ordenar en la bandeja (0 = sin contador). */
  inboxCount: number
  /** Abre el diálogo de ajustes. */
  onOpenSettings: () => void
}

/**
 * Barra de actividad vertical estilo VSCode: riel fino en el borde izquierdo de
 * la ventana, separado del sidebar. Aloja los accesos globales (cuadernos, ajustes)
 * anclados abajo, de modo que NO se desplazan al colapsar/expandir las secciones
 * del sidebar (que era la regresión del footer). Arriba van las vistas de la barra
 * lateral (notas, bandeja); lo que abre a la derecha va en la barra de pestañas.
 */
export function ActivityBar({ view, onView, collapsed, onToggleCollapsed, toggleKey, inboxCount, onOpenSettings }: ActivityBarProps): JSX.Element {
  const viewButton = (id: SidebarViewId, label: string, Icon: LucideIcon, count = 0): JSX.Element => {
    const name = count > 0 ? `${label}: ${t('{n} sin ordenar', { n: count })}` : label
    const shown = view === id && !collapsed
    return (
      <button
        className={`activity-btn${shown ? ' active' : ''}`}
        title={name}
        aria-label={name}
        aria-pressed={shown}
        onClick={() => onView(id)}
      >
        <Icon size={20} />
        {count > 0 && <span className="activity-count" aria-hidden="true">{count > 99 ? '99+' : count}</span>}
      </button>
    )
  }
  const ToggleIcon = collapsed ? PanelLeftOpen : PanelLeftClose
  return (
    <nav className="activity-bar" aria-label={t('Barra de actividad')}>
      {/* Zona superior: vistas del cuaderno. */}
      <div className="activity-bar-top">
        <button
          className="activity-btn"
          title={t('Mostrar u ocultar la barra lateral ({key})', { key: toggleKey })}
          aria-label={t('Mostrar u ocultar la barra lateral')}
          aria-expanded={!collapsed}
          onClick={onToggleCollapsed}
        >
          <ToggleIcon size={20} />
        </button>
        {viewButton('notas', t('Notas'), Files)}
        {viewButton('bandeja', t('Bandeja'), Inbox, inboxCount)}
      </div>

      {/* Zona inferior: accesos globales anclados al borde inferior. */}
      <div className="activity-bar-bottom">
        {viewButton('cuadernos', t('Cuadernos'), NotebookTabs)}
        <hr className="activity-sep" />
        <button
          className="activity-btn"
          title={t('Ajustes')}
          aria-label={t('Ajustes')}
          onClick={onOpenSettings}
        >
          <SettingsIcon size={20} />
        </button>
      </div>
    </nav>
  )
}

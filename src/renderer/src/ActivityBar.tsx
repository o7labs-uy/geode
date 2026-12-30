import type { JSX } from 'react'
import { Bot, Files, Inbox, NotebookTabs, Settings as SettingsIcon, type LucideIcon } from 'lucide-react'
import { t } from '@shared/i18n'

/** Vistas de la barra lateral. */
export type SidebarViewId = 'notas' | 'bandeja' | 'cuadernos'

export interface ActivityBarProps {
  /** Vista activa de la barra lateral. */
  view: SidebarViewId
  onView: (view: SidebarViewId) => void
  /** Archivos sin ordenar en la bandeja (0 = sin contador). */
  inboxCount: number
  /** Muestra u oculta el agente. */
  onToggleAgent: () => void
  agentOpen: boolean
  /** Atajo del agente, para el tooltip. */
  agentKey: string
  /** Abre el diálogo de ajustes. */
  onOpenSettings: () => void
}

/**
 * Barra de actividad vertical estilo VSCode: riel fino en el borde izquierdo de
 * la ventana, separado del sidebar. Aloja los accesos globales (cuadernos, ajustes)
 * anclados abajo, de modo que NO se desplazan al colapsar/expandir las secciones
 * del sidebar (que era la regresión del footer). Arriba van las vistas de la barra
 * lateral (notas, bandeja) y el agente.
 */
export function ActivityBar({ view, onView, inboxCount, onToggleAgent, agentOpen, agentKey, onOpenSettings }: ActivityBarProps): JSX.Element {
  const viewButton = (id: SidebarViewId, label: string, Icon: LucideIcon, count = 0): JSX.Element => {
    const name = count > 0 ? `${label}: ${t('{n} sin ordenar', { n: count })}` : label
    return (
      <button
        className={`activity-btn${view === id ? ' active' : ''}`}
        title={name}
        aria-label={name}
        aria-pressed={view === id}
        onClick={() => onView(id)}
      >
        <Icon size={20} />
        {count > 0 && <span className="activity-count" aria-hidden="true">{count > 99 ? '99+' : count}</span>}
      </button>
    )
  }
  return (
    <nav className="activity-bar" aria-label={t('Barra de actividad')}>
      {/* Zona superior: vistas del cuaderno y el agente. */}
      <div className="activity-bar-top">
        {viewButton('notas', t('Notas'), Files)}
        {viewButton('bandeja', t('Bandeja'), Inbox, inboxCount)}
        <button
          className={`activity-btn${agentOpen ? ' active' : ''}`}
          title={t('Preguntarle al agente ({key})', { key: agentKey })}
          aria-label={t('Preguntarle al agente')}
          aria-pressed={agentOpen}
          onClick={onToggleAgent}
        >
          <Bot size={20} />
        </button>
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

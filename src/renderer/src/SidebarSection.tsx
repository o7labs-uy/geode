import { useState, useCallback } from 'react'
import type { JSX, ReactNode } from 'react'
import { ChevronDown, ChevronRight } from 'lucide-react'
import { t } from '@shared/i18n'

export interface SidebarSectionProps {
  /** Identificador estable; sirve de clave de persistencia del colapso. */
  id: string
  /** Etiqueta de la cabecera, en mayúsculas (estilo VSCode-Explorer). */
  title: string
  /** Contador siempre visible en la cabecera (0 o ausente = no se muestra). */
  count?: { value: number; label: string }
  /** Acciones alineadas a la derecha de la cabecera; se revelan al hacer hover. */
  actions?: ReactNode
  /** Si el cuerpo crece para llenar el alto disponible del sidebar. */
  flex?: boolean
  /** Arranca colapsada hasta que la persona la abra. */
  startCollapsed?: boolean
  /** Contenido de la sección (p. ej. el árbol de notas). */
  children: ReactNode
}

/**
 * Sección colapsable reutilizable estilo VSCode-Explorer: cabecera compacta con
 * twisty a la izquierda, etiqueta en mayúsculas y acciones a la derecha visibles
 * al hover; el cuerpo se oculta con display:none al colapsar (sin desmontar, para
 * conservar el estado interno de expansión de sus hijos, p. ej. FileTree).
 *
 * Posee su propio estado de colapso y lo persiste en localStorage bajo la clave
 * `geode.section.${id}.collapsed`, siguiendo el idioma de `geode.sidebarWidth`.
 * Lista para acoger la sección Timeline (Fase 2) con id="timeline" sin cambios.
 */
export function SidebarSection({
  id,
  title,
  count,
  actions,
  flex,
  startCollapsed,
  children
}: SidebarSectionProps): JSX.Element {
  const key = `geode.section.${id}.collapsed`
  const [collapsed, setCollapsed] = useState<boolean>(() => {
    // Cualquier valor ausente o manipulado degrada al estado inicial.
    const saved = localStorage.getItem(key)
    return startCollapsed ? saved !== '0' : saved === '1'
  })

  const toggle = useCallback((): void => {
    setCollapsed((v) => {
      const next = !v
      localStorage.setItem(key, next ? '1' : '0')
      return next
    })
  }, [key])

  return (
    <section className={`sidebar-section${flex && !collapsed ? ' flex' : ''}`}>
      <div className="sidebar-section-header">
        {/* El toggle es un <button> nativo (Enter/Space funcionan sin manejar
            teclas a mano) que cubre twisty + etiqueta y el espacio flexible: un
            click en cualquier punto de la cabecera —salvo las acciones— alterna
            el colapso. Las acciones son hermanas (no anidadas) para evitar
            <button> dentro de <button> y que su activación por teclado dispare
            también el toggle. */}
        <button
          type="button"
          className="sidebar-section-toggle"
          aria-expanded={!collapsed}
          aria-label={
            collapsed ? t('Expandir sección {title}', { title }) : t('Colapsar sección {title}', { title })
          }
          onClick={toggle}
        >
          {collapsed ? (
            <ChevronRight className="twisty" size={14} />
          ) : (
            <ChevronDown className="twisty" size={14} />
          )}
          <span className="sidebar-section-label">{title}</span>
        </button>
        {count && count.value > 0 && <span className="sidebar-section-count" aria-label={count.label}>{count.value}</span>}
        {/* Las acciones solo existen cuando la sección está expandida. */}
        {!collapsed && actions && <div className="sidebar-section-actions">{actions}</div>}
      </div>
      <div className="sidebar-section-body" style={collapsed ? { display: 'none' } : undefined}>
        {children}
      </div>
    </section>
  )
}

export interface SidebarViewProps {
  /** Etiqueta de la cabecera, en mayúsculas. */
  title: string
  children: ReactNode
}

/** Vista que ocupa toda la barra lateral (se elige en el riel): misma cabecera, sin colapso. */
export function SidebarView({ title, children }: SidebarViewProps): JSX.Element {
  return (
    <section className="sidebar-view">
      <div className="sidebar-section-header">
        <h2 className="sidebar-view-title">{title}</h2>
      </div>
      <div className="sidebar-view-body">{children}</div>
    </section>
  )
}

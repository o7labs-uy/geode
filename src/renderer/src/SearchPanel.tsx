import { t } from '@shared/i18n'
import { useEffect, useMemo, useRef, useState } from 'react'
import type { JSX } from 'react'
import { FileText, Loader2, Search, X } from 'lucide-react'
import type { MeaningHit, SearchResult } from '@shared/ipc'
import { useMeaning } from './Meaning'
import { dirName, displayName } from '@shared/links'
import { parseQuery } from '@shared/query'

export interface SearchPanelProps {
  /** Cambia para re-enfocar el input (al reabrir con Ctrl+Shift+F). */
  focusNonce: number
  /** Durante el viaje en el tiempo la búsqueda se deshabilita (busca en el presente). */
  disabled: boolean
  /** Abre una nota y, si viene, selecciona la coincidencia. `beside`: en el panel de al lado. */
  onOpen: (path: string, at?: { line: number; col: number; length: number }, beside?: boolean) => void
  onClose: () => void
  /** Consulta a cargar desde afuera (p. ej. click en un #tag); cambia el nonce para reaplicar. */
  seed?: { text: string; nonce: number } | null
}

const DEBOUNCE_MS = 220

/**
 * Búsqueda de texto completo en la bóveda (Ctrl+Shift+F). Ignora mayúsculas y
 * tildes. Los resultados se agrupan por nota; un click abre la nota con la
 * coincidencia seleccionada.
 */
export function SearchPanel({ focusNonce, disabled, onOpen, onClose, seed }: SearchPanelProps): JSX.Element {
  const [query, setQuery] = useState('')
  const [results, setResults] = useState<SearchResult[] | null>(null)
  /** Notas que hablan de lo buscado aunque no usen esas palabras. */
  const [hits, setHits] = useState<MeaningHit[]>([])
  const meaning = useMeaning()
  /** Al terminar de leer las notas, lo que ya estaba escrito se busca de nuevo. */
  const topicsReady = meaning?.phase === 'ready'
  const [loading, setLoading] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const inputRef = useRef<HTMLInputElement>(null)
  const seqRef = useRef(0)
  /**
   * Resultados descartados por el usuario (estilo VSCode): claves `ruta` para una
   * nota entera o `ruta:línea:col` para una coincidencia. Sólo ocultan de la
   * lista; se olvidan al cambiar la consulta.
   */
  const [dismissed, setDismissed] = useState<Set<string>>(() => new Set())

  useEffect(() => {
    inputRef.current?.focus()
    inputRef.current?.select()
  }, [focusNonce])

  useEffect(() => {
    if (seed) setQuery(seed.text)
  }, [seed])

  useEffect(() => {
    setDismissed(new Set())
  }, [query])

  const dismiss = (key: string): void => setDismissed((prev) => new Set(prev).add(key))

  /** Resultados visibles: sin las notas ni coincidencias descartadas. */
  const visible = useMemo(() => {
    if (!results) return null
    return results
      .filter((r) => !dismissed.has(r.path))
      .map((r) => ({ ...r, matches: r.matches.filter((m) => !dismissed.has(`${r.path}:${m.line}:${m.col}`)) }))
      // Una nota que sólo coincidía por contenido y perdió todas sus coincidencias, se va.
      .filter((r) => r.nameMatch || r.matches.length > 0)
  }, [results, dismissed])

  useEffect(() => {
    const q = query.trim()
    if (!q || disabled) {
      setResults(null)
      setHits([])
      setLoading(false)
      return
    }
    setLoading(true)
    const seq = ++seqRef.current
    const id = window.setTimeout(async () => {
      try {
        const res = await window.geode.vault.search(q)
        if (seq !== seqRef.current) return // llegó una consulta más nueva
        setResults(res)
        setHits([])
        setError(null)
        // Las palabras exactas van primero y sin esperar; el tema llega después.
        const { text, filters } = parseQuery(q)
        const byTopic = text && filters.length === 0 ? await window.geode.meaning.search(text).catch(() => []) : []
        if (seq !== seqRef.current) return
        setHits(byTopic.filter((h) => !res.some((r) => r.path === h.path)))
      } catch (e) {
        if (seq !== seqRef.current) return
        setError(e instanceof Error ? e.message : t('No se pudo buscar'))
      } finally {
        if (seq === seqRef.current) setLoading(false)
      }
    }, DEBOUNCE_MS)
    return () => window.clearTimeout(id)
  }, [query, disabled, topicsReady])

  const related = hits.filter((h) => !dismissed.has(h.path))
  const total = visible?.reduce((n, r) => n + r.matches.length, 0) ?? 0

  return (
    <div
      className="search-panel"
      onKeyDown={(e) => {
        if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return
        const stops = [inputRef.current, ...e.currentTarget.querySelectorAll<HTMLElement>('.search-file-head, .search-match')]
        const at = stops.indexOf(document.activeElement as HTMLElement & HTMLInputElement)
        const next = stops[at + (e.key === 'ArrowDown' ? 1 : -1)]
        if (at < 0 || !next) return
        e.preventDefault()
        next.focus()
      }}
    >
      <div className="search-input">
        <Search size={14} />
        <input
          ref={inputRef}
          value={query}
          disabled={disabled}
          placeholder={disabled ? t('Volvé al presente para buscar') : t('Buscar en todas las notas…')}
          aria-label={t('Buscar en todas las notas')}
          onChange={(e) => setQuery(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Escape') {
              e.preventDefault()
              if (query) setQuery('')
              else onClose()
            } else if (e.key === 'Enter' && visible?.[0]) {
              onOpen(visible[0].path, visible[0].matches[0], e.ctrlKey || e.metaKey)
            } else if (e.key === 'Enter' && related[0]) {
              onOpen(related[0].path, spot(related[0]), e.ctrlKey || e.metaKey)
            }
          }}
        />
        {loading ? (
          <Loader2 size={14} className="spin" />
        ) : query ? (
          <button className="icon-btn search-clear" title={t('Limpiar')} aria-label={t('Limpiar búsqueda')} onClick={() => setQuery('')}>
            <X size={12} />
          </button>
        ) : null}
      </div>

      {error && <p className="modal-error">{error}</p>}

      {!query.trim() && !disabled && (
        <div className="search-hint">
          <p>{t('También podés filtrar:')}</p>
          <ul>
            <li><code>estado:pendiente</code> {t('por propiedad')}</li>
            <li><code>fecha:&gt;2026-01-01</code> {t('mayor, menor (>, <, >=, <=)')}</li>
            <li><code>#trabajo</code> {t('por etiqueta')}</li>
            <li><code>-estado:hecho</code> {t('excluir')}</li>
          </ul>
        </div>
      )}

      {visible && (
        <div className="search-summary">
          <span>
            {visible.length === 0
              ? related.length > 0
                ? t('Ninguna nota dice «{query}». Las más cercanas por tema:', { query: query.trim() })
                : t('Sin resultados')
              : total === 1
                ? visible.length === 1
                  ? t('{total} coincidencia en {notes} nota', { total, notes: visible.length })
                  : t('{total} coincidencia en {notes} notas', { total, notes: visible.length })
                : visible.length === 1
                  ? t('{total} coincidencias en {notes} nota', { total, notes: visible.length })
                  : t('{total} coincidencias en {notes} notas', { total, notes: visible.length })}
          </span>
          {dismissed.size > 0 && (
            <button className="link-btn search-restore" onClick={() => setDismissed(new Set())}>
              {t('Mostrar descartados')}
            </button>
          )}
        </div>
      )}

      {visible && visible.length > 0 && (
        <ul className="search-results">
          {visible.map((r) => (
            <li key={r.path} className="search-file">
              <div className="search-row">
                <button className="search-file-head" title={r.path} onClick={(e) => onOpen(r.path, r.matches[0], e.ctrlKey || e.metaKey)}>
                  <FileText size={13} />
                  <span className="search-file-name">{displayName(r.path)}</span>
                  {dirName(r.path) && <span className="search-file-dir">{dirName(r.path)}</span>}
                  {r.matches.length > 0 && <span className="search-count">{r.matches.length}</span>}
                </button>
                <button
                  className="icon-btn search-dismiss"
                  title={t('Descartar esta nota de los resultados')}
                  aria-label={t('Descartar {name} de los resultados', { name: displayName(r.path) })}
                  onClick={() => dismiss(r.path)}
                >
                  <X size={12} />
                </button>
              </div>
              {r.matches.length > 0 && (
                <ul className="search-matches">
                  {r.matches.map((m) => (
                    <li key={`${m.line}:${m.col}`} className="search-row">
                      <button className="search-match" onClick={(e) => onOpen(r.path, m, e.ctrlKey || e.metaKey)}>
                        <span>{m.before}</span>
                        <mark>{m.text}</mark>
                        <span>{m.after}</span>
                      </button>
                      <button
                        className="icon-btn search-dismiss"
                        title={t('Descartar esta coincidencia')}
                        aria-label={t('Descartar esta coincidencia')}
                        onClick={() => dismiss(`${r.path}:${m.line}:${m.col}`)}
                      >
                        <X size={12} />
                      </button>
                    </li>
                  ))}
                </ul>
              )}
            </li>
          ))}
        </ul>
      )}

      {visible && related.length > 0 && (
        <>
          {visible.length > 0 && <div className="search-summary"><span>{t('Cercanas por tema')}</span></div>}
          <ul className="search-results">
            {related.map((h) => (
              <li key={h.path} className="search-file">
                <div className="search-row">
                  <button className="search-file-head" title={h.path} onClick={(e) => onOpen(h.path, spot(h), e.ctrlKey || e.metaKey)}>
                    <FileText size={13} />
                    <span className="search-file-name">{displayName(h.path)}</span>
                    {dirName(h.path) && <span className="search-file-dir">{dirName(h.path)}</span>}
                  </button>
                  <button
                    className="icon-btn search-dismiss"
                    title={t('Descartar esta nota de los resultados')}
                    aria-label={t('Descartar {name} de los resultados', { name: displayName(h.path) })}
                    onClick={() => dismiss(h.path)}
                  >
                    <X size={12} />
                  </button>
                </div>
                <p className="search-topic">{h.text}</p>
              </li>
            ))}
          </ul>
        </>
      )}

      {visible && meaning && !meaning.enabled && (
        <div className="search-hint">
          <p>{t('¿No recordás las palabras? Geode puede leer tus notas y encontrarlas por tema, sin que salgan de esta computadora.')}</p>
          <button onClick={() => void window.geode.meaning.set({ enabled: true })}>{t('Activar (descarga 135 MB)')}</button>
        </div>
      )}
    </div>
  )
}

/** Dónde pararse al abrir una nota encontrada por tema. */
function spot(h: MeaningHit): { line: number; col: number; length: number } {
  return { line: h.line, col: 0, length: h.length }
}

import { useEffect, useMemo, useRef, useState } from 'react'
import type { JSX } from 'react'
import type { EditorView } from '@codemirror/view'
import { ChevronLeft, ChevronRight, History, Undo2, X } from 'lucide-react'
import { blockAt, compareLines, scopeOf, type NoteTimeline, type RewindHistory, type RewindStop, type Scope } from '@shared/rewind'
import { splitFrontmatter } from '@shared/obsidian'
import { intlLocale, t } from '@shared/i18n'
import { relativeDate } from './time/labels'

/** Lo que se está por volver atrás: el alcance, sus versiones y el texto de partida. */
export interface RewindTarget {
  text: string
  scope: Scope
  history: RewindHistory
}

function scopeName(scope: Scope): string {
  if (scope.kind === 'note') return t('Toda la nota')
  return scope.kind === 'section' ? `«${scope.title}»` : t('Este fragmento')
}

/** Fecha exacta de una versión, en el idioma de la app. */
export function stopDate(ts: number): string {
  return new Date(ts).toLocaleString(intlLocale(), { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' })
}

// ── Reloj al pasar el mouse ─────────────────────────────────────────────────

interface Hover {
  scope: Scope
  top: number
  bottom: number
}

/** Dónde está cada línea en pantalla, en el editor o en la vista previa. */
function geometry(
  body: HTMLElement,
  view: EditorView | null
): { area: DOMRect; lineAt(y: number): number; range(s: Scope): [number, number] } | null {
  if (view) {
    return {
      area: view.scrollDOM.getBoundingClientRect(),
      lineAt: (y) => view.state.doc.lineAt(view.lineBlockAtHeight(y - view.documentTop).from).number - 1,
      range: (s) => {
        const at = (line: number): number => view.state.doc.line(Math.min(line, view.state.doc.lines)).from
        return [
          view.documentTop + view.lineBlockAt(at(s.start + 1)).top,
          view.documentTop + view.lineBlockAt(at(s.end)).bottom
        ]
      }
    }
  }
  const page = body.querySelector('.md-preview')
  if (!page) return null
  const els = [...page.querySelectorAll<HTMLElement>('[data-line]')].map((el) => ({
    line: Number(el.dataset.line),
    box: el.getBoundingClientRect()
  }))
  return {
    area: page.getBoundingClientRect(),
    lineAt: (y) => els.find((e) => y >= e.box.top && y <= e.box.bottom)?.line ?? -1,
    range: (s) => {
      const inside = els.filter((e) => e.line >= s.start && e.line < s.end)
      return [inside[0].box.top, inside[inside.length - 1].box.bottom]
    }
  }
}

/**
 * Un solo reloj por vez en el margen, junto a la parte bajo el mouse. Sólo
 * aparece si esa parte tiene versiones anteriores; mientras se escribe, se esconde.
 */
export function RewindHandle({
  text,
  getView,
  loadTimeline,
  onOpen
}: {
  text: string
  getView: () => EditorView | null
  loadTimeline: () => Promise<NoteTimeline | null>
  onOpen: (scope: Scope) => void
}): JSX.Element {
  const rootRef = useRef<HTMLDivElement>(null)
  const [hover, setHover] = useState<Hover | null>(null)
  const latest = useRef({ text, getView, loadTimeline })
  latest.current = { text, getView, loadTimeline }

  useEffect(() => setHover(null), [text])

  useEffect(() => {
    const body = rootRef.current?.parentElement
    if (!body) return
    let line = -1
    let seq = 0
    const hide = (): void => {
      line = -1
      seq++
      setHover(null)
    }
    const move = async (e: MouseEvent): Promise<void> => {
      // Sobre el propio reloj no se recalcula: es de la parte que ya se eligió.
      if ((e.target as HTMLElement).closest('.rw-handle')) return
      const geo = geometry(body, latest.current.getView())
      if (e.buttons || !geo || e.clientY < geo.area.top || e.clientY > geo.area.bottom) return hide()
      const at = geo.lineAt(e.clientY)
      if (at === line) return
      line = at
      const mine = ++seq
      const now = latest.current.text
      const tl = await latest.current.loadTimeline()
      if (mine !== seq || now !== latest.current.text) return
      const blocks = tl?.blocks(now) ?? []
      const index = blockAt(blocks, at)
      const scope = index < 0 ? null : scopeOf(blocks, index)
      if (!tl || !scope || !tl.history(now, scope, true).stops.length) return setHover(null)
      const [top, bottom] = geo.range(scope)
      const origin = body.getBoundingClientRect().top
      setHover({
        scope,
        top: Math.max(top, geo.area.top) - origin,
        bottom: Math.min(bottom, geo.area.bottom) - origin
      })
    }
    const onMove = (e: MouseEvent): void => void move(e)
    body.addEventListener('mousemove', onMove)
    body.addEventListener('mouseleave', hide)
    body.addEventListener('keydown', hide)
    body.addEventListener('scroll', hide, true)
    return () => {
      seq++
      body.removeEventListener('mousemove', onMove)
      body.removeEventListener('mouseleave', hide)
      body.removeEventListener('keydown', hide)
      body.removeEventListener('scroll', hide, true)
    }
  }, [])

  const label = hover && t('Volver atrás: {name}', { name: scopeName(hover.scope) })
  return (
    <div ref={rootRef} className="rw-layer">
      {hover && label && (
        <>
          <button
            className="rw-handle"
            style={{ top: hover.top }}
            title={label}
            aria-label={label}
            tabIndex={-1} // con teclado: menú contextual o paleta de comandos
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => onOpen(hover.scope)}
          >
            <History size={14} />
          </button>
          <div className="rw-shade" style={{ top: hover.top, height: hover.bottom - hover.top }} />
        </>
      )}
    </div>
  )
}

// ── Comparar y volver ───────────────────────────────────────────────────────

/** La nota en el presente, con una parte comparada contra sus versiones anteriores. */
export function RewindView({
  target,
  onApply,
  onWhole,
  onClose
}: {
  target: RewindTarget
  onApply: (stop: RewindStop) => Promise<void>
  /** Pasar a la nota entera (cuando la parte no se reconoce más atrás). */
  onWhole: () => void
  onClose: () => void
}): JSX.Element {
  const { text, scope, history } = target
  const { stops, lost } = history
  /** Posición en la cinta; `stops.length` es el presente. */
  const [pos, setPos] = useState(stops.length - 1)
  const [busy, setBusy] = useState(false)
  const scopeRef = useRef<HTMLDivElement>(null)
  const sliderRef = useRef<HTMLInputElement>(null)
  const stop = stops[pos] ?? null

  const { before, now, after } = useMemo(() => {
    const lines = text.split('\n')
    const props = splitFrontmatter(text)?.end ?? 0
    const first = text.slice(0, props).split('\n').length - 1
    return scope.kind === 'note'
      ? { before: '', now: text, after: '' }
      : {
          before: lines.slice(first, scope.start).join('\n'),
          now: lines.slice(scope.start, scope.end).join('\n'),
          after: lines.slice(scope.end).join('\n')
        }
  }, [text, scope])
  const diff = useMemo(() => compareLines(now, stop ? stop.text : now), [now, stop])

  useEffect(() => {
    if (scope.kind !== 'note') scopeRef.current?.scrollIntoView({ block: 'center' })
    sliderRef.current?.focus()
  }, [scope])

  const apply = async (): Promise<void> => {
    if (!stop) return
    setBusy(true)
    try {
      await onApply(stop)
    } finally {
      setBusy(false)
    }
  }

  const when = stop ? stopDate(stop.timestamp) : t('Ahora')
  const message = stop?.message.split('\n')[0].trim()
  return (
    <section
      className="rw-view"
      aria-label={t('Volver atrás: {name}', { name: scopeName(scope) })}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || busy) return
        e.preventDefault()
        e.stopPropagation()
        onClose()
      }}
    >
      <div className="rw-doc" tabIndex={0}>
        {before && <div className="rw-rest">{before}</div>}
        <div className="rw-scope" ref={scopeRef}>
          {diff.map((line, i) => (
            <div key={i} className={`rw-line${/^#{1,6}\s/.test(line[0]?.text ?? '') ? ' heading' : ''}`}>
              {line.map((p, k) =>
                p.op === 'back' ? <ins key={k}>{p.text}</ins> : p.op === 'gone' ? <del key={k}>{p.text}</del> : <span key={k}>{p.text}</span>
              )}
              {'\u200b'}
            </div>
          ))}
        </div>
        {after && <div className="rw-rest">{after}</div>}
      </div>

      <footer className="rw-bar">
        <div className="rw-info">
          <History size={14} />
          <strong>{scopeName(scope)}</strong>
          <span aria-live="polite" title={message}>
            {stop ? `${when} · ${relativeDate(stop.timestamp)}` : when}
          </span>
          <span className="rw-legend">
            <ins>{t('vuelve')}</ins> <del>{t('se va')}</del>
          </span>
        </div>
        <div className="rw-ribbon">
          <button className="icon-btn" aria-label={t('Versión anterior')} title={t('Versión anterior')} disabled={pos === 0} onClick={() => setPos(pos - 1)}>
            <ChevronLeft size={14} />
          </button>
          <div className="rw-track">
            <input
              ref={sliderRef}
              type="range"
              min={0}
              max={stops.length}
              step={1}
              value={pos}
              aria-label={t('Versiones')}
              aria-valuetext={when}
              onChange={(e) => setPos(Number(e.target.value))}
            />
            {/* Una marca por versión, mientras se puedan distinguir. */}
            {stops.length <= 40 && (
              <div className="rw-ticks" aria-hidden>
                {[...stops, null].map((_, i) => <i key={i} className={i === pos ? 'on' : undefined} />)}
              </div>
            )}
          </div>
          <button className="icon-btn" aria-label={t('Versión siguiente')} title={t('Versión siguiente')} disabled={!stop} onClick={() => setPos(pos + 1)}>
            <ChevronRight size={14} />
          </button>
          <span className="rw-now">{t('Ahora')}</span>
          <button disabled={busy} onClick={onClose}>{t('Cancelar')}</button>
          <button className="primary" disabled={!stop || busy} onClick={() => void apply()}>
            <Undo2 size={14} /> {t('Volver aquí')}
          </button>
        </div>
        {lost && pos === 0 && (
          <p className="rw-lost">
            {t('Más atrás no se reconoce esta parte.')}{' '}
            <button className="link-btn" onClick={onWhole}>{t('Ver la nota entera')}</button>
          </p>
        )}
      </footer>
    </section>
  )
}

/** Aviso al pie tras volver atrás, con la salida a mano. */
export function RewindUndo({
  scope,
  timestamp,
  onUndo,
  onClose
}: {
  scope: Scope
  timestamp: number
  onUndo: () => void
  onClose: () => void
}): JSX.Element {
  return (
    <div className="rw-undo" role="status">
      <History size={14} />
      <span>{t('{name}: se volvió a la versión del {date}.', { name: scopeName(scope), date: stopDate(timestamp) })}</span>
      <button onClick={onUndo}>{t('Deshacer')}</button>
      <button className="icon-btn" title={t('Cerrar')} aria-label={t('Cerrar')} onClick={onClose}>
        <X size={13} />
      </button>
    </div>
  )
}

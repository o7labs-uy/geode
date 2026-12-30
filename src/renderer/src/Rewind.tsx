import { useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react'
import type { JSX } from 'react'
import type { EditorView } from '@codemirror/view'
import { ChevronLeft, ChevronRight, History, TextQuote, Undo2, X } from 'lucide-react'
import { blockAt, compareLines, scopeOf, type Deleted, type NoteTimeline, type RewindHistory, type RewindStop, type Scope } from '@shared/rewind'
import { splitFrontmatter } from '@shared/obsidian'
import { intlLocale, t } from '@shared/i18n'
import { relativeDate } from './time/labels'

/** Lo que se está por volver atrás: el alcance, sus versiones y el texto de partida. */
export interface RewindTarget {
  text: string
  scope: Scope
  history: RewindHistory
}

export function scopeName(scope: Scope): string {
  if (scope.kind === 'note') return t('Toda la nota')
  return scope.kind === 'section' ? `«${scope.title}»` : t('Este fragmento')
}

/** Fecha exacta de una versión, en el idioma de la app. */
export function stopDate(ts: number): string {
  return new Date(ts).toLocaleString(intlLocale(), { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' })
}

// ── Reloj al pasar el mouse ─────────────────────────────────────────────────

interface Hover {
  /** Parte que se puede volver atrás; null si no cambió. */
  scope: Scope | null
  top: number
  bottom: number
  /** Lo que se borró justo después de esta parte, y dónde estaba. */
  gone: Gone[]
  goneAt: number
}

/** Algo borrado y el bloque actual detrás del cual vuelve (-1 = al principio). */
export interface Gone extends Deleted {
  after: number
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
      return inside.length ? [inside[0].box.top, inside[inside.length - 1].box.bottom] : [page.getBoundingClientRect().top, page.getBoundingClientRect().top]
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
  onOpen,
  onBringBack
}: {
  text: string
  getView: () => EditorView | null
  loadTimeline: () => Promise<NoteTimeline | null>
  onOpen: (scope: Scope) => void
  onBringBack: (gone: Gone) => void
}): JSX.Element {
  const rootRef = useRef<HTMLDivElement>(null)
  const [hover, setHover] = useState<Hover | null>(null)
  /** Con la tarjeta de lo borrado abierta, el mouse ya no cambia de parte. */
  const [open, setOpen] = useState(false)
  const openRef = useRef(open)
  openRef.current = open
  const latest = useRef({ text, getView, loadTimeline })
  latest.current = { text, getView, loadTimeline }

  useEffect(() => {
    setHover(null)
    setOpen(false)
  }, [text])

  useEffect(() => {
    const body = rootRef.current?.parentElement
    if (!body) return
    let line = -1
    let seq = 0
    const hide = (): void => {
      line = -1
      seq++
      setHover(null)
      setOpen(false)
    }
    const leave = (): void => {
      if (!openRef.current) hide()
    }
    const move = async (e: MouseEvent): Promise<void> => {
      // Sobre el propio reloj no se recalcula: es de la parte que ya se eligió.
      if (openRef.current || (e.target as HTMLElement).closest('.rw-handle')) return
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
      if (!tl || at < 0) return setHover(null)
      const index = blockAt(blocks, at)
      const found = index < 0 ? null : scopeOf(blocks, index)
      const scope = found && tl.history(now, found, true).stops.length ? found : null
      // En un renglón vacío, lo borrado es lo que seguía al bloque de arriba.
      const above = index < 0 ? blocks.filter((b) => b.end <= at).length - 1 : index
      const deleted = tl.deleted(now)
      const gone = (above <= 0 ? [-1, above] : [above]).filter((k, i, all) => all.indexOf(k) === i)
        .flatMap((after) => (deleted.get(after) ?? []).map((d) => ({ ...d, after })))
      if (!scope && !gone.length) return setHover(null)
      const origin = body.getBoundingClientRect().top
      const [top, bottom] = geo.range(scope ?? { kind: 'block', start: at, end: at + 1, title: '' })
      const goneAt = above < 0 ? top : geo.range({ kind: 'block', start: blocks[above].start, end: blocks[above].end, title: '' })[1]
      setHover({
        scope,
        top: Math.max(top, geo.area.top) - origin,
        bottom: Math.min(bottom, geo.area.bottom) - origin,
        gone: goneAt < geo.area.bottom ? gone : [],
        goneAt: goneAt - origin
      })
    }
    const onMove = (e: MouseEvent): void => void move(e)
    const onScroll = (e: Event): void => {
      if (!(e.target as HTMLElement).closest?.('.rw-gone')) hide()
    }
    body.addEventListener('mousemove', onMove)
    body.addEventListener('mouseleave', leave)
    body.addEventListener('keydown', hide)
    body.addEventListener('scroll', onScroll, true)
    return () => {
      seq++
      body.removeEventListener('mousemove', onMove)
      body.removeEventListener('mouseleave', leave)
      body.removeEventListener('keydown', hide)
      body.removeEventListener('scroll', onScroll, true)
    }
  }, [])

  const label = hover?.scope && t('Volver atrás: {name}', { name: scopeName(hover.scope) })
  const goneLabel = t('Acá había algo que se borró')
  return (
    <div ref={rootRef} className="rw-layer">
      {hover?.scope && label && (
        <>
          <button
            className="rw-handle"
            style={{ top: hover.top }}
            title={label}
            aria-label={label}
            tabIndex={-1} // con teclado: menú contextual o paleta de comandos
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => hover.scope && onOpen(hover.scope)}
          >
            <History size={14} />
          </button>
          <div className="rw-shade" style={{ top: hover.top, height: hover.bottom - hover.top }} />
        </>
      )}
      {hover && hover.gone.length > 0 && (
        <>
          <button
            className="rw-handle rw-gap"
            style={{ top: hover.goneAt }}
            title={goneLabel}
            aria-label={goneLabel}
            aria-expanded={open}
            tabIndex={-1}
            onMouseDown={(e) => e.preventDefault()}
            onClick={() => setOpen(!open)}
          >
            <TextQuote size={14} />
          </button>
          <div className="rw-cut" style={{ top: hover.goneAt }} />
          {open && <GoneCard gone={hover.gone} at={hover.goneAt} onBringBack={onBringBack} onClose={() => setOpen(false)} />}
        </>
      )}
    </div>
  )
}

/** Lo que se borró en ese lugar, con la opción de traerlo de vuelta. */
function GoneCard({
  gone,
  at,
  onBringBack,
  onClose
}: {
  gone: Gone[]
  at: number
  onBringBack: (gone: Gone) => void
  onClose: () => void
}): JSX.Element {
  const ref = useRef<HTMLDivElement>(null)
  // Hacia abajo si entra; si no, hacia arriba.
  const [up, setUp] = useState(false)
  useLayoutEffect(() => {
    const el = ref.current
    const room = el?.parentElement?.clientHeight ?? 0
    if (el) setUp(at + 28 + el.offsetHeight > room && at > room / 2)
    el?.querySelector('button')?.focus()
  }, [at])
  useEffect(() => {
    const away = (e: MouseEvent): void => {
      if (!(e.target as HTMLElement).closest('.rw-gone, .rw-gap')) onClose()
    }
    document.addEventListener('mousedown', away)
    return () => document.removeEventListener('mousedown', away)
  }, [onClose])
  return (
    <div
      ref={ref}
      className="rw-gone"
      role="dialog"
      aria-label={t('Lo que se borró acá')}
      style={up ? { bottom: `calc(100% - ${at - 4}px)` } : { top: at + 28 }}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return
        e.stopPropagation()
        onClose()
      }}
    >
      {gone.map((g, i) => (
        <div key={i} className="rw-gone-item">
          <div className="rw-gone-text">{g.text}</div>
          <div className="rw-gone-foot">
            <span title={relativeDate(g.timestamp)}>{t('Estaba el {date}', { date: stopDate(g.timestamp) })}</span>
            <button className="primary" onClick={() => onBringBack(g)}>
              <Undo2 size={14} /> {t('Traerlo de vuelta')}
            </button>
          </div>
        </div>
      ))}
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

/** Aviso al pie tras cambiar la nota de una vez, con la salida a mano. */
export function RewindUndo({ message, onUndo, onClose }: { message: string; onUndo: () => void; onClose: () => void }): JSX.Element {
  return (
    <div className="rw-undo" role="status">
      <History size={14} />
      <span>{message}</span>
      <button onClick={onUndo}>{t('Deshacer')}</button>
      <button className="icon-btn" title={t('Cerrar')} aria-label={t('Cerrar')} onClick={onClose}>
        <X size={13} />
      </button>
    </div>
  )
}

import { useEffect, useId, useMemo, useRef, useState } from 'react'
import type { JSX } from 'react'
import { Maximize, Minus, Plus, Search } from 'lucide-react'
import { adjacency, GraphLayout, nearby, type NoteGraph } from '@shared/graphLayout'
import { displayName } from '@shared/links'
import { t } from '@shared/i18n'

/** Mapa del cuaderno: cada nota es un punto y cada enlace, una línea. */
export function MapView({
  refreshKey,
  start,
  onOpen
}: {
  refreshKey: number
  /** Nota de la que se parte (la última abierta). */
  start: string | null
  onOpen: (path: string) => void
}): JSX.Element {
  const [all, setAll] = useState<NoteGraph | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [selected, setSelected] = useState<string | null>(start)
  const [near, setNear] = useState(false)
  const [query, setQuery] = useState('')
  const listId = useId()

  useEffect(() => {
    let live = true
    window.geode.vault.graph().then(
      (g) => {
        if (!live) return
        // Guardar una nota no siempre cambia sus enlaces: si es igual, no se reacomoda.
        setAll((prev) => (prev && JSON.stringify(prev) === JSON.stringify(g) ? prev : g))
        setError(null)
      },
      (e) => live && setError(e instanceof Error ? e.message : t('No se pudieron leer las notas'))
    )
    return () => {
      live = false
    }
  }, [refreshKey])

  const at = all && selected ? all.nodes.indexOf(selected) : -1
  const graph = useMemo(() => (all && near && at >= 0 ? nearby(all, at, 2) : all), [all, near, at])
  const linked = useMemo(() => (all && at >= 0 ? [...adjacency(all)[at]].map((i) => all.nodes[i]) : []), [all, at])

  const find = (name: string): void => {
    setQuery(name)
    const hit = all?.nodes.find((p) => p === name || displayName(p) === name)
    if (hit) setSelected(hit)
  }

  if (error) return <p className="modal-error" role="alert">{error}</p>
  if (!all || !graph) return <div className="placeholder">{t('Leyendo enlaces…')}</div>
  if (!all.nodes.length) return <div className="placeholder">{t('Este cuaderno no tiene notas todavía.')}</div>
  return (
    <div className="map-view">
      <div className="map-find">
        <Search size={14} />
        <input
          className="text-input"
          list={listId}
          value={query}
          placeholder={t('Buscar una nota en el mapa')}
          aria-label={t('Buscar una nota en el mapa')}
          onChange={(e) => find(e.target.value)}
        />
        <datalist id={listId}>{all.nodes.slice(0, 2000).map((p) => <option key={p} value={displayName(p)}>{p}</option>)}</datalist>
      </div>
      <Canvas graph={graph} selected={at >= 0 ? selected : null} onSelect={setSelected} onOpen={onOpen} />
      <footer className="map-foot">
        {at >= 0 && selected ? (
          <>
            <div className="map-info" aria-live="polite">
              <strong>{displayName(selected)}</strong>{' '}
              {linked.length === 0 ? (
                t('Sin enlaces todavía.')
              ) : (
                <>
                  {linked.length === 1 ? t('1 enlace. Se conecta con') : t('{n} enlaces. Se conecta con', { n: linked.length })}{' '}
                  {linked.slice(0, 5).map((p, i) => (
                    <span key={p}>
                      {i > 0 && ', '}
                      <button className="link-btn" title={p} onClick={() => setSelected(p)}>{displayName(p)}</button>
                    </span>
                  ))}
                  {linked.length > 5 && ` ${t('y {n} más', { n: linked.length - 5 })}`}
                </>
              )}
            </div>
            <button aria-pressed={near} onClick={() => setNear(!near)}>{near ? t('Ver todo el mapa') : t('Ver solo lo cercano')}</button>
            <button className="primary" onClick={() => onOpen(selected)}>{t('Abrir nota')}</button>
          </>
        ) : (
          <div className="map-info">
            {all.links.length ? t('Elegí una nota para ver con qué se conecta.') : t('Todavía no hay enlaces. Escribí [[ en una nota para conectarla con otra.')}
          </div>
        )}
      </footer>
    </div>
  )
}

interface View {
  x: number
  y: number
  zoom: number
}

function Canvas({
  graph,
  selected,
  onSelect,
  onOpen
}: {
  graph: NoteGraph
  selected: string | null
  onSelect: (path: string) => void
  onOpen: (path: string) => void
}): JSX.Element {
  const ref = useRef<HTMLCanvasElement>(null)
  const layout = useMemo(() => new GraphLayout(graph), [graph])
  const near = useMemo(() => adjacency(graph), [graph])
  const names = useMemo(() => graph.nodes.map((p) => displayName(p)), [graph])
  const view = useRef<View>({ x: 0, y: 0, zoom: 1 })
  /** Mientras nadie lo movió, el mapa entero se mantiene a la vista. */
  const touched = useRef(false)
  const hover = useRef(-1)
  const redraw = useRef<() => void>(() => {})
  const [pointing, setPointing] = useState(false)
  const at = selected ? graph.nodes.indexOf(selected) : -1
  const atRef = useRef(at)
  atRef.current = at

  const radius = (i: number): number => 4 + Math.min(8, Math.sqrt(near[i].length) * 1.6)

  useEffect(() => {
    const canvas = ref.current
    const ctx = canvas?.getContext('2d')
    if (!canvas || !ctx) return
    touched.current = false
    let frame = 0
    const { x, y } = layout

    const fit = (): void => {
      const [w, h] = [canvas.clientWidth, canvas.clientHeight]
      if (!x.length || !w) return
      let [x0, x1, y0, y1] = [Infinity, -Infinity, Infinity, -Infinity]
      for (let i = 0; i < x.length; i++) {
        x0 = Math.min(x0, x[i])
        x1 = Math.max(x1, x[i])
        y0 = Math.min(y0, y[i])
        y1 = Math.max(y1, y[i])
      }
      const zoom = Math.min(1.6, (w - 120) / Math.max(1, x1 - x0), (h - 90) / Math.max(1, y1 - y0))
      view.current = { x: (x0 + x1) / 2, y: (y0 + y1) / 2, zoom: Math.max(0.05, zoom) }
    }

    const draw = (): void => {
      const [w, h, dpr] = [canvas.clientWidth, canvas.clientHeight, window.devicePixelRatio || 1]
      if (canvas.width !== Math.round(w * dpr) || canvas.height !== Math.round(h * dpr)) {
        canvas.width = Math.round(w * dpr)
        canvas.height = Math.round(h * dpr)
      }
      if (!touched.current) fit()
      const css = getComputedStyle(canvas)
      const color = (name: string): string => css.getPropertyValue(name).trim()
      const [accent, muted, text, line, bg] = ['--accent', '--muted', '--text', '--border', '--bg'].map(color)
      const v = view.current
      const sx = (i: number): number => (x[i] - v.x) * v.zoom + w / 2
      const sy = (i: number): number => (y[i] - v.y) * v.zoom + h / 2
      const focus = hover.current >= 0 ? hover.current : atRef.current
      const lit = new Set(focus >= 0 ? [focus, ...near[focus]] : [])
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, w, h)

      for (const on of [false, true]) {
        ctx.strokeStyle = on ? accent : line
        ctx.lineWidth = on ? 1.5 : 1
        ctx.beginPath()
        for (const [a, b] of graph.links) {
          if ((a === focus || b === focus) !== on) continue
          ctx.moveTo(sx(a), sy(a))
          ctx.lineTo(sx(b), sy(b))
        }
        ctx.stroke()
      }
      const size = Math.min(1.4, Math.max(0.5, v.zoom))
      for (let i = 0; i < x.length; i++) {
        ctx.globalAlpha = focus >= 0 && !lit.has(i) ? 0.45 : 1
        ctx.fillStyle = lit.has(i) ? accent : muted
        ctx.beginPath()
        ctx.arc(sx(i), sy(i), radius(i) * size, 0, 7)
        ctx.fill()
        if (i === atRef.current) {
          ctx.strokeStyle = text
          ctx.lineWidth = 2
          ctx.stroke()
        }
      }
      ctx.globalAlpha = 1

      // Nombres: primero los que importan; los que se pisarían no se escriben.
      const order = x.length > 4000 ? [...lit] : [...lit, ...near.map((_, i) => i).sort((a, b) => near[b].length - near[a].length)]
      const used: [number, number, number, number][] = []
      ctx.font = '12px system-ui, sans-serif'
      ctx.textAlign = 'center'
      ctx.lineWidth = 3
      ctx.strokeStyle = bg
      for (const i of new Set(order)) {
        if (used.length > 120) break
        const name = names[i].length > 28 ? `${names[i].slice(0, 27)}…` : names[i]
        const half = ctx.measureText(name).width / 2 + 4
        const [cx, cy] = [sx(i), sy(i) + radius(i) * size + 14]
        const box: [number, number, number, number] = [cx - half, cy - 12, cx + half, cy + 4]
        if (box[2] < 0 || box[0] > w || box[3] < 0 || box[1] > h) continue
        if (used.some((u) => u[0] < box[2] && u[2] > box[0] && u[1] < box[3] && u[3] > box[1])) continue
        used.push(box)
        ctx.strokeText(name, cx, cy)
        ctx.fillStyle = lit.has(i) || focus < 0 ? text : muted
        ctx.fillText(name, cx, cy)
      }
    }
    redraw.current = draw

    // Sin animaciones: se muestra ya acomodado.
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) while (layout.tick()) { /* hasta quedar quieto */ }
    const step = (): void => {
      let moving = true
      for (let i = 0; i < 3 && moving; i++) moving = layout.tick()
      draw()
      if (moving) frame = requestAnimationFrame(step)
    }
    step()

    const size = new ResizeObserver(draw)
    size.observe(canvas)
    const theme = new MutationObserver(draw)
    theme.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    // React registra `wheel` como pasivo: así se puede evitar que la página se mueva.
    const wheel = (e: WheelEvent): void => {
      e.preventDefault()
      const box = canvas.getBoundingClientRect()
      zoomAt(Math.exp(-e.deltaY * 0.0015), e.clientX - box.left, e.clientY - box.top)
    }
    canvas.addEventListener('wheel', wheel, { passive: false })
    return () => {
      cancelAnimationFrame(frame)
      size.disconnect()
      theme.disconnect()
      canvas.removeEventListener('wheel', wheel)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [graph, layout, near, names])

  // La nota elegida se trae a la vista si quedó afuera.
  useEffect(() => {
    const canvas = ref.current
    if (canvas && at >= 0 && touched.current) {
      const v = view.current
      const [px, py] = [(layout.x[at] - v.x) * v.zoom, (layout.y[at] - v.y) * v.zoom]
      if (Math.abs(px) > canvas.clientWidth / 2 - 30 || Math.abs(py) > canvas.clientHeight / 2 - 30) {
        view.current = { ...v, x: layout.x[at], y: layout.y[at] }
      }
    }
    redraw.current()
  }, [at, layout])

  const zoomAt = (factor: number, px?: number, py?: number): void => {
    const canvas = ref.current
    if (!canvas) return
    const v = view.current
    const zoom = Math.max(0.05, Math.min(6, v.zoom * factor))
    const [dx, dy] = [(px ?? canvas.clientWidth / 2) - canvas.clientWidth / 2, (py ?? canvas.clientHeight / 2) - canvas.clientHeight / 2]
    view.current = { zoom, x: v.x + dx / v.zoom - dx / zoom, y: v.y + dy / v.zoom - dy / zoom }
    touched.current = true
    redraw.current()
  }

  const nodeAt = (e: { clientX: number; clientY: number }): number => {
    const canvas = ref.current
    if (!canvas) return -1
    const box = canvas.getBoundingClientRect()
    const v = view.current
    const px = (e.clientX - box.left - box.width / 2) / v.zoom + v.x
    const py = (e.clientY - box.top - box.height / 2) / v.zoom + v.y
    let [best, dist] = [-1, 14 / v.zoom]
    for (let i = 0; i < layout.x.length; i++) {
      const d = Math.hypot(layout.x[i] - px, layout.y[i] - py)
      if (d < dist) [best, dist] = [i, d]
    }
    return best
  }

  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null)
  return (
    <div className="map-stage">
      <canvas
        ref={ref}
        className={pointing ? 'pointing' : undefined}
        role="img"
        aria-label={t('Mapa con {n} notas y {links} enlaces', { n: graph.nodes.length, links: graph.links.length })}
        onPointerDown={(e) => {
          if (e.button !== 0) return
          drag.current = { x: e.clientX, y: e.clientY, moved: false }
          e.currentTarget.setPointerCapture(e.pointerId)
        }}
        onPointerMove={(e) => {
          const d = drag.current
          if (d) {
            if (!d.moved && Math.hypot(e.clientX - d.x, e.clientY - d.y) < 4) return
            const v = view.current
            view.current = { ...v, x: v.x - (e.clientX - d.x) / v.zoom, y: v.y - (e.clientY - d.y) / v.zoom }
            drag.current = { x: e.clientX, y: e.clientY, moved: true }
            touched.current = true
            redraw.current()
            return
          }
          const hit = nodeAt(e)
          if (hit === hover.current) return
          hover.current = hit
          setPointing(hit >= 0)
          redraw.current()
        }}
        onPointerUp={(e) => {
          const d = drag.current
          drag.current = null
          const hit = d && !d.moved ? nodeAt(e) : -1
          if (hit >= 0) onSelect(graph.nodes[hit])
        }}
        onPointerLeave={() => {
          if (hover.current < 0) return
          hover.current = -1
          setPointing(false)
          redraw.current()
        }}
        onDoubleClick={(e) => {
          const hit = nodeAt(e)
          if (hit >= 0) onOpen(graph.nodes[hit])
        }}
      />
      <div className="map-zoom">
        <button className="icon-btn" title={t('Acercar')} aria-label={t('Acercar')} onClick={() => zoomAt(1.4)}><Plus size={13} /></button>
        <button className="icon-btn" title={t('Alejar')} aria-label={t('Alejar')} onClick={() => zoomAt(1 / 1.4)}><Minus size={13} /></button>
        <button
          className="icon-btn"
          title={t('Ver todo')}
          aria-label={t('Ver todo')}
          onClick={() => {
            touched.current = false
            redraw.current()
          }}
        >
          <Maximize size={13} />
        </button>
      </div>
    </div>
  )
}

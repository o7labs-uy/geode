import { describe, expect, it } from 'vitest'
import { arrange, columnsOf, COL_TASKS, daysUntil, newView, parseViews, textOf, type NoteRow } from '../src/shared/views'
import { GraphLayout, nearby, type NoteGraph } from '../src/shared/graphLayout'

const row = (path: string, props: NoteRow['props'], done = 0, total = 0): NoteRow => ({ path, props, tasks: { done, total } })
const ROWS = [
  row('Web.md', { Estado: 'activo', entrega: '2026-08-14' }, 5, 9),
  row('App.md', { estado: 'activo', entrega: '2026-07-01' }),
  row('Marca.md', { estado: 'cerrado', cliente: '[[Vega|Vega SA]]' }),
  row('Suelta.md', {})
]

describe('notas en tabla', () => {
  it('agrupa sin distinguir mayúsculas, ordena por fecha y deja lo vacío al final', () => {
    const view = { ...newView('Proyectos'), group: 'estado', sort: { key: 'entrega', desc: false } }
    expect(arrange(ROWS, view).map((g) => [g.name, g.rows.map((r) => r.path)])).toEqual([
      ['activo', ['App.md', 'Web.md']],
      ['cerrado', ['Marca.md']],
      ['', ['Suelta.md']]
    ])
    const desc = arrange(ROWS, { ...newView('x'), sort: { key: 'entrega', desc: true } })[0].rows
    expect(desc.map((r) => r.path)).toEqual(['Web.md', 'App.md', 'Marca.md', 'Suelta.md'])
  })

  it('una lista pone la nota en cada grupo; las columnas salen de lo más usado', () => {
    const rows = [row('a.md', { tema: ['x', 'y'] }), row('b.md', { tema: 'y' })]
    expect(arrange(rows, { ...newView(''), group: 'tema' }).map((g) => [g.name, g.rows.length])).toEqual([['x', 1], ['y', 2]])
    expect(columnsOf(newView(''), ROWS)).toEqual(['Estado', 'entrega', 'cliente', COL_TASKS])
  })

  it('fechas, enlaces y vistas guardadas raras', () => {
    const today = new Date(2026, 6, 24, 23, 30)
    expect(daysUntil('2026-08-14', today)).toBe(21)
    expect(daysUntil('2026-07-24T10:00', today)).toBe(0)
    expect(daysUntil('2026-02-31', today)).toBe(null)
    expect(daysUntil('mañana', today)).toBe(null)
    expect(textOf('[[Vega|Vega SA]] y [[Otra]]')).toBe('Vega SA y Otra')
    expect(parseViews([null, { name: 'A', columns: [1, 'x'], sort: 3 }, { name: 'A' }, 7])).toEqual([{ ...newView('A'), columns: ['x'] }])
    expect(parseViews({})).toEqual([])
  })
})

describe('mapa de enlaces', () => {
  const g: NoteGraph = { nodes: ['a', 'b', 'c', 'd', 'e'], links: [[0, 1], [1, 2], [2, 3]] }

  it('deja sólo lo cercano, con sus enlaces', () => {
    expect(nearby(g, 1, 1)).toEqual({ nodes: ['a', 'b', 'c'], links: [[0, 1], [1, 2]] })
    expect(nearby(g, 4, 2)).toEqual({ nodes: ['e'], links: [] })
  })

  it('lo enlazado queda cerca, se detiene y siempre da igual', () => {
    const n = 300
    const big: NoteGraph = {
      nodes: Array.from({ length: n }, (_, i) => String(i)),
      links: Array.from({ length: n - 1 }, (_, i): [number, number] => [i + 1, Math.floor(i / 6)])
    }
    const run = (): GraphLayout => {
      const l = new GraphLayout(big)
      while (l.tick()) { /* hasta quedar quieto */ }
      return l
    }
    const l = run()
    const d = (a: number, b: number): number => Math.hypot(l.x[a] - l.x[b], l.y[a] - l.y[b])
    const mean = (v: number[]): number => v.reduce((a, b) => a + b, 0) / v.length
    const linked = mean(big.links.map(([a, b]) => d(a, b)))
    const any = mean(big.nodes.map((_, i) => d(i, (i * 7 + 150) % n)))
    expect(l.x.every(Number.isFinite)).toBe(true)
    expect(linked).toBeLessThan(any / 2)
    expect([...run().x]).toEqual([...l.x])
  })
})

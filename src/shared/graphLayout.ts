/** Enlaces entre notas: `links` son pares de índices de `nodes`. */
export interface NoteGraph {
  nodes: string[]
  links: [number, number][]
}

/** Vecinos de cada nota. */
export function adjacency(g: NoteGraph): number[][] {
  const out: number[][] = g.nodes.map(() => [])
  for (const [a, b] of g.links) {
    out[a].push(b)
    out[b].push(a)
  }
  return out
}

/** Lo que está a `depth` enlaces o menos de `from`, con índices nuevos. */
export function nearby(g: NoteGraph, from: number, depth: number): NoteGraph {
  const next = adjacency(g)
  const kept = new Set([from])
  let edge = [from]
  for (let d = 0; d < depth; d++) {
    edge = edge.flatMap((i) => next[i]).filter((i) => !kept.has(i) && kept.add(i))
  }
  const ids = [...kept].sort((a, b) => a - b)
  const at = new Map(ids.map((id, i) => [id, i]))
  return {
    nodes: ids.map((i) => g.nodes[i]),
    links: g.links.filter(([a, b]) => at.has(a) && at.has(b)).map(([a, b]) => [at.get(a)!, at.get(b)!])
  }
}

const LINK = 70
const REACH = 160

/**
 * Acomoda las notas: las enlazadas se atraen, las cercanas se separan. Sin azar: el
 * mismo cuaderno se ve siempre igual. La repulsión mira sólo celdas vecinas, así que
 * el costo crece con la cantidad de notas y no con su cuadrado.
 */
export class GraphLayout {
  readonly x: Float64Array
  readonly y: Float64Array
  private readonly vx: Float64Array
  private readonly vy: Float64Array
  private readonly degree: number[]
  /** Cuánto se mueve todavía; al llegar a 0 quedó quieto. */
  heat = 1

  constructor(private readonly graph: NoteGraph) {
    const n = graph.nodes.length
    this.x = new Float64Array(n)
    this.y = new Float64Array(n)
    this.vx = new Float64Array(n)
    this.vy = new Float64Array(n)
    this.degree = adjacency(graph).map((a) => a.length)
    // Las más enlazadas arrancan en el centro de una espiral.
    const order = this.degree.map((_, i) => i).sort((a, b) => this.degree[b] - this.degree[a] || a - b)
    order.forEach((id, k) => {
      const r = 26 * Math.sqrt(k + 0.5)
      this.x[id] = r * Math.cos(k * 2.39996)
      this.y[id] = r * Math.sin(k * 2.39996)
    })
  }

  /** Un paso. Devuelve si sigue moviéndose. */
  tick(): boolean {
    if (this.heat < 0.01) return false
    const { x, y, vx, vy, heat, degree } = this
    const n = x.length
    for (const [a, b] of this.graph.links) {
      const dx = x[b] - x[a]
      const dy = y[b] - y[a]
      const d = Math.hypot(dx, dy) || 1
      // La nota con muchos enlaces se mueve menos.
      const pull = ((d - LINK) / d) * 0.5 * heat / Math.min(degree[a], degree[b])
      const share = degree[a] / (degree[a] + degree[b])
      vx[b] -= dx * pull * share
      vy[b] -= dy * pull * share
      vx[a] += dx * pull * (1 - share)
      vy[a] += dy * pull * (1 - share)
    }
    const cells = new Map<string, number[]>()
    const cell = (v: number): number => Math.floor(v / REACH)
    for (let i = 0; i < n; i++) {
      const key = `${cell(x[i])},${cell(y[i])}`
      const list = cells.get(key)
      if (list) list.push(i)
      else cells.set(key, [i])
    }
    for (let i = 0; i < n; i++) {
      const [cx, cy] = [cell(x[i]), cell(y[i])]
      for (let gx = cx - 1; gx <= cx + 1; gx++) {
        for (let gy = cy - 1; gy <= cy + 1; gy++) {
          for (const j of cells.get(`${gx},${gy}`) ?? []) {
            if (j <= i) continue
            const dx = x[j] - x[i] || 0.1
            const dy = y[j] - y[i] || 0.1
            const d2 = Math.max(dx * dx + dy * dy, 25)
            if (d2 > REACH * REACH) continue
            const push = (900 * heat) / d2
            vx[i] -= dx * push
            vy[i] -= dy * push
            vx[j] += dx * push
            vy[j] += dy * push
          }
        }
      }
    }
    for (let i = 0; i < n; i++) {
      vx[i] = (vx[i] - x[i] * 0.02 * heat) * 0.6
      vy[i] = (vy[i] - y[i] * 0.02 * heat) * 0.6
      x[i] += Math.max(-40, Math.min(40, vx[i]))
      y[i] += Math.max(-40, Math.min(40, vy[i]))
    }
    this.heat *= 0.98
    return true
  }
}

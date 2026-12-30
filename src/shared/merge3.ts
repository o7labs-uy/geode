import { diffArrays } from 'diff'

/**
 * Junta dos versiones de una nota que cambiaron por separado. Módulo PURO, con tests.
 * Lo que cambió en un solo lado se resuelve solo; lo que cambió en los dos en el mismo
 * lugar queda como una elección.
 */
export type Piece =
  | { kind: 'text'; lines: string[] }
  | { kind: 'choice'; mine: string[]; theirs: string[] }

export type Pick = 'mine' | 'theirs' | 'both'

/** Un tramo de la base ([from, to)) y por qué renglones se cambió. */
interface Hunk {
  from: number
  to: number
  lines: string[]
}

function hunks(base: string[], next: string[]): Hunk[] {
  const out: Hunk[] = []
  let at = 0
  let open: Hunk | null = null
  for (const part of diffArrays(base, next)) {
    if (!part.added && !part.removed) {
      at += part.value.length
      open = null
      continue
    }
    if (!open) out.push((open = { from: at, to: at, lines: [] }))
    if (part.removed) open.to = at += part.value.length
    else open.lines.push(...part.value)
  }
  return out
}

/** Cómo queda [from, to) de la base con los cambios de un lado aplicados. */
function apply(base: string[], own: Hunk[], from: number, to: number): string[] {
  const out: string[] = []
  let at = from
  for (const h of own) {
    out.push(...base.slice(at, h.from), ...h.lines)
    at = h.to
  }
  return [...out, ...base.slice(at, to)]
}

const same = (a: string[], b: string[]): boolean => a.length === b.length && a.every((l, i) => l === b[i])

/**
 * `base` null = no se sabe de dónde salieron: cada diferencia es una elección.
 * `onlyTheirs`: qué hacer con lo que cambió sólo del otro lado.
 */
export function merge3(base: string | null, mine: string, theirs: string, onlyTheirs: 'take' | 'ask'): Piece[] {
  const b = (base ?? mine).split('\n')
  const ours = hunks(b, mine.split('\n'))
  const others = hunks(b, theirs.split('\n'))
  const out: Piece[] = []
  const text = (lines: string[]): void => {
    if (!lines.length) return
    const last = out[out.length - 1]
    if (last?.kind === 'text') last.lines.push(...lines)
    else out.push({ kind: 'text', lines: [...lines] })
  }
  let at = 0
  let i = 0
  let j = 0
  while (i < ours.length || j < others.length) {
    const from = Math.min(ours[i]?.from ?? Infinity, others[j]?.from ?? Infinity)
    let to = from
    const [i0, j0] = [i, j]
    // El tramo crece mientras algún cambio de cualquiera de los dos lados lo toque.
    for (let grew = true; grew; ) {
      grew = false
      if (ours[i] && ours[i].from <= to) (to = Math.max(to, ours[i++].to)), (grew = true)
      if (others[j] && others[j].from <= to) (to = Math.max(to, others[j++].to)), (grew = true)
    }
    text(b.slice(at, from))
    const m = apply(b, ours.slice(i0, i), from, to)
    const o = apply(b, others.slice(j0, j), from, to)
    if (same(m, o) || j === j0) text(m)
    else if (i === i0 && onlyTheirs === 'take') text(o)
    else out.push({ kind: 'choice', mine: m, theirs: o })
    at = to
  }
  text(b.slice(at))
  return out
}

/** Los dos, uno debajo del otro, como párrafos separados. */
function both(p: { mine: string[]; theirs: string[] }): string[] {
  const gap = p.mine.length && p.theirs.length && p.mine[p.mine.length - 1].trim() && p.theirs[0].trim() ? [''] : []
  return [...p.mine, ...gap, ...p.theirs]
}

/** Arma la nota con lo elegido en cada diferencia (por orden). */
export function resolve(pieces: Piece[], picks: Pick[]): string {
  let n = 0
  return pieces
    .flatMap((p) => {
      if (p.kind === 'text') return p.lines
      const pick = picks[n++]
      return pick === 'both' ? both(p) : p[pick]
    })
    .join('\n')
}

/** Copia que dejó la sincronización: "Nota (versión de la nube 2).md" → "Nota.md", o null. */
export function cloudOriginal(path: string): string | null {
  const m = /^(.+) \((?:versión de la nube|cloud version)(?: \d+)?\)(\.md)$/i.exec(path)
  return m ? m[1] + m[2] : null
}

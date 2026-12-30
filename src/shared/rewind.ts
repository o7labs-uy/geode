import { diffArrays, diffLines, diffWordsWithSpace } from 'diff'
import { Lexer } from 'marked'
import type { NoteVersionText } from './ipc'
import { splitFrontmatter } from './obsidian'

/**
 * Volver atrás una nota, una sección o un bloque. Módulo PURO, con tests.
 * Una sección va desde su título hasta el siguiente del mismo nivel o superior; un
 * bloque es un párrafo, una lista entera, una tabla o un bloque de código.
 */
export interface Block {
  /** Líneas (0-based, `end` exclusivo) en el texto completo. */
  start: number
  end: number
  /** Nivel del título, o 0 si no es un título. */
  level: number
  /** Texto Markdown del bloque (en un título, sólo su texto). */
  text: string
}

export type ScopeKind = 'note' | 'section' | 'block'

export interface Scope {
  kind: ScopeKind
  start: number
  end: number
  /** Título de la sección ('' en los demás). */
  title: string
}

/** Una versión anterior de un alcance: cuándo se escribió y qué decía. */
export interface RewindStop {
  oid: string
  timestamp: number
  message: string
  text: string
}

export interface RewindHistory {
  /** Más viejo → más nuevo; no incluye el presente. */
  stops: RewindStop[]
  /** Más atrás no se pudo reconocer el alcance: seguir sería adivinar. */
  lost: boolean
}

export const normalizeEol = (s: string): string => s.replace(/\r\n?/g, '\n')

/** Bloques de primer nivel de la nota, sin las propiedades. */
export function parseBlocks(text: string): Block[] {
  let pos = splitFrontmatter(text)?.end ?? 0
  let line = countLines(text, 0, pos)
  const out: Block[] = []
  for (const tok of new Lexer({ gfm: true }).lex(text.slice(pos))) {
    const raw = tok.raw.trim()
    if (!raw) continue
    // marked recorta algunos `raw`: se ubica cada uno en el texto en vez de sumar largos.
    const at = text.indexOf(raw, pos)
    if (at < 0) continue
    line += countLines(text, pos, at)
    const end = line + countLines(raw, 0, raw.length) + 1
    out.push(
      tok.type === 'heading'
        ? { start: line, end, level: tok.depth as number, text: String(tok.text).trim() }
        : { start: line, end, level: 0, text: raw }
    )
    pos = at + raw.length
    line = end - 1
  }
  return out
}

function countLines(s: string, from: number, to: number): number {
  let n = 0
  for (let i = from; i < to; i++) if (s.charCodeAt(i) === 10) n++
  return n
}

/** Índice del bloque que contiene la línea, o -1 (línea en blanco, propiedades). */
export function blockAt(blocks: Block[], line: number): number {
  return blocks.findIndex((b) => line >= b.start && line < b.end)
}

/** Título de la sección más chica que contiene la línea, o -1. */
export function headingAt(blocks: Block[], line: number): number {
  let found = -1
  blocks.forEach((b, i) => {
    if (b.level > 0 && b.start <= line) found = i
  })
  return found
}

/** Alcance que abarca el bloque: su sección si es un título, si no el bloque solo. */
export function scopeOf(blocks: Block[], index: number): Scope {
  const b = blocks[index]
  if (!b.level) return { kind: 'block', start: b.start, end: b.end, title: '' }
  let last = index
  while (last + 1 < blocks.length && !(blocks[last + 1].level > 0 && blocks[last + 1].level <= b.level)) last++
  return { kind: 'section', start: b.start, end: blocks[last].end, title: b.text }
}

const slice = (text: string, s: { start: number; end: number }): string =>
  text.split('\n').slice(s.start, s.end).join('\n')

/** Cambia sólo ese alcance; el resto de la nota queda igual. */
export function replaceScope(text: string, scope: Scope, next: string): string {
  if (scope.kind === 'note') return next
  const lines = text.split('\n')
  return [...lines.slice(0, scope.start), next, ...lines.slice(scope.end)].join('\n')
}

/** Parecido entre dos textos (0 a 1) por palabras en común. */
function similarity(a: string, b: string): number {
  const words = (s: string): string[] => s.toLowerCase().match(/[\p{L}\p{N}]+/gu) ?? []
  const wa = words(a)
  const wb = words(b)
  if (!wa.length || !wb.length) return a.trim() === b.trim() ? 1 : 0
  const count = new Map<string, number>()
  for (const w of wa) count.set(w, (count.get(w) ?? 0) + 1)
  let common = 0
  for (const w of wb) {
    const n = count.get(w) ?? 0
    if (n > 0) {
      common++
      count.set(w, n - 1)
    }
  }
  return (2 * common) / (wa.length + wb.length)
}

/** Por cada bloque nuevo: el viejo idéntico, o el tramo viejo que reemplazó. */
type Link = { same: number } | { from: number; to: number }

function align(newer: Block[], older: Block[]): Link[] {
  const key = (b: Block): string => `${b.level} ${b.text}`
  const out: Link[] = []
  let o = 0
  let removed = { from: 0, to: 0 }
  // diff puede dar lo agregado antes que lo quitado: se completa al cerrar el tramo.
  let added = 0
  const close = (): void => {
    for (; added > 0; added--) out.push(removed)
    removed = { from: o, to: o }
  }
  for (const part of diffArrays(older.map(key), newer.map(key))) {
    if (part.added) added += part.value.length
    else if (part.removed) {
      o += part.value.length
      removed.to = o
    } else {
      close()
      for (let i = 0; i < part.value.length; i++) out.push({ same: o++ })
      removed = { from: o, to: o }
    }
  }
  close()
  return out
}

/** Algo que estuvo en la nota y ya no está. */
export interface Deleted {
  text: string
  /** Última versión que lo tenía. */
  timestamp: number
}

/** Vuelve a poner `gone` detrás del bloque `after` (-1 = al principio, tras las propiedades). */
export function insertAfter(text: string, blocks: Block[], after: number, gone: string): string {
  const lines = text.split('\n')
  const at = after >= 0 ? blocks[after].end : (blocks[0]?.start ?? lines.length)
  const head = lines.slice(0, at)
  const tail = lines.slice(at)
  if (head.length && head[head.length - 1].trim()) head.push('')
  if (tail.length && tail[0].trim()) tail.unshift('')
  return [...head, gone, ...tail].join('\n')
}

/** Historial ya leído de una nota; reconoce cada parte hacia atrás, versión por versión. */
export class NoteTimeline {
  private readonly versions: NoteVersionText[]
  private readonly parsed = new Map<number, Block[]>()
  private readonly links = new Map<number, Link[]>()
  private present: { text: string; blocks: Block[]; link: Link[] | null } | null = null

  /** `versions`: más viejo → más nuevo. */
  constructor(versions: NoteVersionText[]) {
    this.versions = versions.map((v) => ({ ...v, text: normalizeEol(v.text) }))
  }

  /** Bloques del texto actual (se recuerda el último). */
  blocks(text: string): Block[] {
    if (this.present?.text !== text) this.present = { text, blocks: parseBlocks(text), link: null }
    return this.present.blocks
  }

  private blocksAt(i: number): Block[] {
    let b = this.parsed.get(i)
    if (!b) this.parsed.set(i, (b = parseBlocks(this.versions[i].text)))
    return b
  }

  /** Bloque de la versión `i` que corresponde a `index` de la siguiente. */
  private follow(newer: Block[], index: number, i: number, link: Link[]): number | 'lost' | 'born' {
    const older = this.blocksAt(i)
    const l = link[index]
    if ('same' in l) return l.same
    const b = newer[index]
    // Movido de lugar: el mismo texto, sin ambigüedad en ninguna de las dos versiones.
    const twin = (list: Block[]): number[] =>
      list.flatMap((x, k) => (!!x.level === !!b.level && x.text === b.text ? [k] : []))
    const moved = twin(older)
    if (moved.length === 1 && twin(newer).length === 1) return moved[0]

    const candidates: { k: number; score: number }[] = []
    for (let k = l.from; k < l.to; k++) {
      const c = older[k]
      if (!!c.level !== !!b.level) continue
      // Si ese título sigue existiendo, no es éste con otro nombre.
      if (c.level && newer.some((x) => x.level > 0 && x.text === c.text)) continue
      let score = similarity(b.text, c.text)
      if (b.level) {
        const body = similarity(this.body(newer, index), this.body(older, k))
        score = Math.max(score, body)
      }
      candidates.push({ k, score })
    }
    if (!candidates.length) return 'born'
    candidates.sort((x, y) => y.score - x.score)
    const [best, second] = candidates
    return best.score >= 0.5 && (!second || best.score - second.score >= 0.1) ? best.k : 'lost'
  }

  /** Contenido de la sección sin su título. */
  private body(blocks: Block[], index: number): string {
    const s = scopeOf(blocks, index)
    return blocks.filter((b) => b.start > s.start && b.start < s.end).map((b) => b.text).join('\n')
  }

  /** Versiones de ese alcance hacia atrás. Con `onlyFirst`, corta en la primera distinta. */
  history(text: string, scope: Scope, onlyFirst = false): RewindHistory {
    const stops: RewindStop[] = []
    const blocks = this.blocks(text)
    let index = scope.kind === 'note' ? -1 : blocks.findIndex((b) => b.start === scope.start)
    let newer = blocks
    let last = scope.kind === 'note' ? text : slice(text, scope)
    let lost = false
    for (let i = this.versions.length - 1; i >= 0; i--) {
      const v = this.versions[i]
      let here = v.text
      if (scope.kind !== 'note') {
        const older = this.blocksAt(i)
        const next = this.follow(newer, index, i, this.linkTo(i, newer))
        if (typeof next !== 'number') {
          lost = next === 'lost'
          break
        }
        index = next
        newer = older
        here = slice(v.text, scopeOf(older, index))
      }
      const stop = { oid: v.oid, timestamp: v.timestamp, message: v.message, text: here }
      if (here !== last) {
        stops.push(stop)
        if (onlyFirst) break
      } else if (stops.length) stops[stops.length - 1] = stop // la fecha es la de cuando se escribió
      last = here
    }
    return { stops: stops.reverse(), lost }
  }

  /**
   * Lo que se borró y no volvió, por lugar: la clave es el índice del bloque actual
   * detrás del cual estaba (-1 = al principio). De lo más nuevo a lo más viejo.
   */
  deleted(text: string): Map<number, Deleted[]> {
    if (this.gone?.text !== text) this.gone = { text, found: this.findDeleted(text) }
    return this.gone.found
  }
  private gone: { text: string; found: Map<number, Deleted[]> } | null = null

  private findDeleted(text: string): Map<number, Deleted[]> {
    const present = this.blocks(text)
    const out = new Map<number, Deleted[]>()
    /** Bloque actual al que corresponde (o detrás del cual estaba) cada bloque de `newer`. */
    let anchors = present.map((_, k) => k)
    let newer = present
    for (let i = this.versions.length - 1; i >= 0; i--) {
      const older = this.blocksAt(i)
      const link = this.linkTo(i, newer)
      const at: (number | undefined)[] = older.map(() => undefined)
      /** Tramos donde no se sabe qué reemplazó a qué: ahí no se afirma que algo se borró. */
      const unsure = new Set<number>()
      newer.forEach((_, k) => {
        const found = this.follow(newer, k, i, link)
        if (typeof found === 'number') at[found] ??= anchors[k]
        const l = link[k]
        if (found === 'lost' && 'from' in l) for (let o = l.from; o < l.to; o++) unsure.add(o)
      })
      let before = -1
      let run: Block[] = []
      const flush = (): void => {
        const gone = run.map((b) => (b.level ? `${'#'.repeat(b.level)} ${b.text}` : b.text)).join('\n\n')
        run = []
        if ((gone.match(/[\p{L}\p{N}]+/gu) ?? []).length < 3) return
        const v = this.versions[i]
        const list = out.get(before) ?? []
        if (list.length < 5 && !list.some((d) => similarity(d.text, gone) >= 0.6)) {
          list.push({ text: gone, timestamp: v.timestamp })
          out.set(before, list)
        }
      }
      const resolved = older.map((b, o) => {
        const here = at[o]
        if (here !== undefined) {
          flush()
          return (before = here)
        }
        const alive = present.some((p) => !!p.level === !!b.level && similarity(p.text, b.text) >= 0.5)
        if (unsure.has(o) || alive) flush()
        else run.push(b)
        return before
      })
      flush()
      anchors = resolved
      newer = older
    }
    return out
  }

  /** Alineación de la versión `i` con la siguiente (o con el presente). */
  private linkTo(i: number, newer: Block[]): Link[] {
    if (i === this.versions.length - 1 && this.present) {
      return (this.present.link ??= align(newer, this.blocksAt(i)))
    }
    let l = this.links.get(i)
    if (!l) this.links.set(i, (l = align(newer, this.blocksAt(i))))
    return l
  }
}

/** Tramo de una línea: igual, vuelve del pasado, o se va del presente. */
export interface DiffPart {
  op: 'same' | 'back' | 'gone'
  text: string
}

/** Líneas para comparar el presente con una versión anterior. */
export function compareLines(present: string, past: string): DiffPart[][] {
  const out: DiffPart[][] = []
  const lines = (s: string): string[] => s.replace(/\n$/, '').split('\n')
  let gone: string[] = []
  const flushGone = (): void => {
    for (const l of gone) out.push([{ op: 'gone', text: l }])
    gone = []
  }
  // Con salto final en ambos: si no, la última línea difiere sólo por eso.
  for (const part of diffLines(present + '\n', past + '\n')) {
    if (part.removed) gone = lines(part.value)
    else if (part.added) {
      const back = lines(part.value)
      if (gone.length === back.length) {
        back.forEach((l, i) => {
          if (similarity(l, gone[i]) >= 0.5) {
            out.push(
              diffWordsWithSpace(gone[i], l).map((w) => ({
                op: w.added ? 'back' : w.removed ? 'gone' : 'same',
                text: w.value
              }))
            )
          } else out.push([{ op: 'gone', text: gone[i] }], [{ op: 'back', text: l }])
        })
        gone = []
      } else {
        flushGone()
        for (const l of back) out.push([{ op: 'back', text: l }])
      }
    } else {
      flushGone()
      for (const l of lines(part.value)) out.push([{ op: 'same', text: l }])
    }
  }
  flushGone()
  return out
}

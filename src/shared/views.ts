import { displayName } from './links'
import { foldQuery } from './search'

/** Pestañas que no son una nota: el mapa y las vistas en tabla. */
export const MAP_PATH = 'geode:mapa'
const TABLE_PREFIX = 'geode:tabla/'
export const tablePath = (name: string): string => TABLE_PREFIX + name
export const tableName = (path: string): string | null => (path.startsWith(TABLE_PREFIX) ? path.slice(TABLE_PREFIX.length) : null)
export const isSpecialPath = (path: string): boolean => path === MAP_PATH || path.startsWith(TABLE_PREFIX)

/** Columnas que no son una propiedad escrita en la nota. */
export const COL_NOTE = '@nota'
export const COL_TASKS = '@tareas'
export const COL_FOLDER = '@carpeta'

export type CellValue = string | string[] | boolean | null

/** Una nota con lo que se puede mostrar de ella en la tabla. */
export interface NoteRow {
  path: string
  props: Record<string, CellValue>
  tasks: { done: number; total: number }
}

/** Vista guardada: qué notas y cómo se ordenan. */
export interface TableView {
  name: string
  /** Sólo las notas de esta carpeta ('' = todas). */
  folder: string
  /** Mismo lenguaje que la búsqueda: `estado:activo #cliente`. */
  query: string
  /** null = las propiedades más usadas. */
  columns: string[] | null
  group: string | null
  sort: { key: string; desc: boolean }
}

export const newView = (name: string): TableView => ({
  name,
  folder: '',
  query: '',
  columns: null,
  group: null,
  sort: { key: COL_NOTE, desc: false }
})

/** Propiedades que aparecen en las notas, de la más usada a la menos (sin distinguir mayúsculas). */
export function propertyKeys(rows: NoteRow[]): string[] {
  const count = new Map<string, { key: string; n: number }>()
  for (const r of rows) {
    for (const key of Object.keys(r.props)) {
      const id = foldQuery(key)
      const hit = count.get(id)
      if (hit) hit.n++
      else count.set(id, { key, n: 1 })
    }
  }
  return [...count.values()].sort((a, b) => b.n - a.n || a.key.localeCompare(b.key)).map((c) => c.key)
}

export function columnsOf(view: TableView, rows: NoteRow[]): string[] {
  if (view.columns) return view.columns
  const keys = propertyKeys(rows).filter((k) => !['tags', 'aliases', 'cssclasses'].includes(foldQuery(k)))
  return [...keys.slice(0, 4), ...(rows.some((r) => r.tasks.total > 0) ? [COL_TASKS] : [])]
}

export function valueOf(row: NoteRow, key: string): CellValue {
  if (key === COL_NOTE) return displayName(row.path)
  if (key === COL_FOLDER) return row.path.includes('/') ? row.path.slice(0, row.path.lastIndexOf('/')) : ''
  if (key === COL_TASKS) return row.tasks.total ? String(row.tasks.done / row.tasks.total) : null
  const id = foldQuery(key)
  const own = Object.keys(row.props).find((k) => foldQuery(k) === id)
  return own === undefined ? null : row.props[own]
}

/** Texto de una celda; '' si está vacía. Los `[[enlaces]]` se muestran por su nombre. */
export function textOf(value: CellValue): string {
  const one = (v: string): string => v.replace(/\[\[([^\]|]*\|)?([^\]]*)\]\]/g, '$2')
  if (value === null) return ''
  if (typeof value === 'boolean') return String(value)
  return Array.isArray(value) ? value.map(one).join(', ') : one(value)
}

/** Días desde `today` hasta una fecha `AAAA-MM-DD`, o null si no es una fecha. */
export function daysUntil(value: CellValue, today: Date): number | null {
  const m = typeof value === 'string' ? /^(\d{4})-(\d{2})-(\d{2})(?:$|[T ])/.exec(value) : null
  if (!m) return null
  const at = Date.UTC(+m[1], +m[2] - 1, +m[3])
  // Un 31 de febrero no es una fecha.
  if (new Date(at).getUTCDate() !== +m[3]) return null
  return Math.round((at - Date.UTC(today.getFullYear(), today.getMonth(), today.getDate())) / 86_400_000)
}

function compare(a: string, b: string): number {
  const [x, y] = [Number(a), Number(b)]
  return Number.isFinite(x) && Number.isFinite(y) ? x - y : a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true })
}

/** Filas en grupos, ordenadas. Lo que no tiene valor va siempre al final. */
export function arrange(rows: NoteRow[], view: TableView): { name: string; rows: NoteRow[] }[] {
  const order = (key: string, desc: boolean) => (a: NoteRow, b: NoteRow): number => {
    const [x, y] = [textOf(valueOf(a, key)), textOf(valueOf(b, key))]
    if (!x || !y) return x === y ? 0 : x ? -1 : 1
    return desc ? compare(y, x) : compare(x, y)
  }
  const byName = order(COL_NOTE, false)
  const byKey = order(view.sort.key, view.sort.desc)
  const sorted = [...rows].sort((a, b) => byKey(a, b) || byName(a, b) || a.path.localeCompare(b.path))
  if (!view.group) return [{ name: '', rows: sorted }]
  const groups = new Map<string, { name: string; rows: NoteRow[] }>()
  for (const r of sorted) {
    const value = valueOf(r, view.group)
    // Una nota con varios valores (una lista) está en cada uno.
    const names = Array.isArray(value) && value.length ? value.map((v) => textOf(v)) : [textOf(value)]
    for (const name of new Set(names)) {
      const id = foldQuery(name)
      const g = groups.get(id)
      if (g) g.rows.push(r)
      else groups.set(id, { name, rows: [r] })
    }
  }
  return [...groups.values()].sort((a, b) => (!a.name || !b.name ? (a.name ? -1 : b.name ? 1 : 0) : compare(a.name, b.name)))
}

/** Lee las vistas guardadas; lo que no se entiende se ignora. */
export function parseViews(raw: unknown): TableView[] {
  if (!Array.isArray(raw)) return []
  const seen = new Set<string>()
  return raw.flatMap((v: Partial<TableView> | null) => {
    if (!v || typeof v.name !== 'string' || !v.name || seen.has(v.name)) return []
    seen.add(v.name)
    const text = (x: unknown): string => (typeof x === 'string' ? x : '')
    const sort = v.sort && typeof v.sort.key === 'string' ? { key: v.sort.key, desc: v.sort.desc === true } : newView('').sort
    const columns = Array.isArray(v.columns) ? v.columns.filter((c): c is string => typeof c === 'string') : null
    return [{ name: v.name, folder: text(v.folder), query: text(v.query), columns, group: text(v.group) || null, sort }]
  })
}

import { useEffect, useMemo, useState } from 'react'
import type { JSX } from 'react'
import { ArrowDown, ArrowUp, SlidersHorizontal, Trash2 } from 'lucide-react'
import { displayName } from '@shared/links'
import { intlLocale, t } from '@shared/i18n'
import {
  arrange, COL_FOLDER, COL_NOTE, COL_TASKS, columnsOf, daysUntil, propertyKeys, textOf, valueOf,
  type NoteRow, type TableView as View
} from '@shared/views'

// ponytail: sin filas virtuales; hacerlas si alguien junta más de mil notas en una vista.
const MAX_ROWS = 1000

function columnName(key: string): string {
  if (key === COL_NOTE) return t('Nota')
  if (key === COL_TASKS) return t('Tareas')
  if (key === COL_FOLDER) return t('Carpeta')
  return key
}

/** Notas de un cuaderno en filas, con sus propiedades como columnas. */
export function TableView({
  view,
  names,
  folders,
  refreshKey,
  openPath,
  onChange,
  onRemove,
  onOpen
}: {
  view: View
  /** Nombres ya usados por otras vistas. */
  names: string[]
  folders: string[]
  refreshKey: number
  /** Nota abierta al lado, para marcar su fila. */
  openPath: string | null
  onChange: (next: View) => void
  onRemove: () => void
  onOpen: (path: string) => void
}): JSX.Element {
  const [rows, setRows] = useState<NoteRow[] | null>(null)
  const [error, setError] = useState<string | null>(null)
  // Recién creada: se abre con los ajustes a la vista.
  const [adjusting, setAdjusting] = useState(!view.columns && !view.group && !view.query && !view.folder)
  const [name, setName] = useState(view.name)
  const [query, setQuery] = useState(view.query)

  useEffect(() => {
    let live = true
    window.geode.vault.table(view.folder, view.query).then(
      (r) => {
        if (!live) return
        setRows(r)
        setError(null)
      },
      (e) => live && setError(e instanceof Error ? e.message : t('No se pudieron leer las notas'))
    )
    return () => {
      live = false
    }
  }, [view.folder, view.query, refreshKey])

  // El filtro se aplica cuando se deja de escribir.
  useEffect(() => {
    if (query === view.query) return
    const id = window.setTimeout(() => onChange({ ...view, query }), 300)
    return () => window.clearTimeout(id)
  }, [query, view, onChange])

  const columns = useMemo(() => columnsOf(view, rows ?? []), [view, rows])
  const keys = useMemo(() => [...new Set([...propertyKeys(rows ?? []), ...columns.filter((c) => !c.startsWith('@')), COL_TASKS, COL_FOLDER])], [rows, columns])
  const groups = useMemo(() => arrange(rows ?? [], view), [rows, view])
  const shown = [COL_NOTE, ...columns]
  const taken = names.includes(name.trim())

  const rename = (): void => {
    const clean = name.trim().replace(/\//g, '-')
    if (!clean || taken) setName(view.name)
    else if (clean !== view.name) onChange({ ...view, name: clean })
  }
  const sortBy = (key: string): void =>
    onChange({ ...view, sort: { key, desc: view.sort.key === key ? !view.sort.desc : false } })

  let left = MAX_ROWS
  return (
    <div className="table-view">
      <header className="tv-head">
        <h2>{view.name}</h2>
        <span className="tv-count" role="status">
          {rows && (rows.length === 1 ? t('1 nota') : t('{n} notas', { n: rows.length }))}
        </span>
        <button aria-expanded={adjusting} onClick={() => setAdjusting(!adjusting)}>
          <SlidersHorizontal size={14} /> {t('Ajustar')}
        </button>
      </header>

      {adjusting && (
        <div className="tv-adjust">
          <label>
            {t('Nombre')}
            <input
              className="text-input"
              value={name}
              aria-invalid={taken}
              onChange={(e) => setName(e.target.value)}
              onBlur={rename}
              onKeyDown={(e) => e.key === 'Enter' && rename()}
            />
            {taken && <span className="tv-error" role="alert">{t('Ya hay una vista con ese nombre.')}</span>}
          </label>
          <label>
            {t('Carpeta')}
            <select className="text-input" value={view.folder} onChange={(e) => onChange({ ...view, folder: e.target.value })}>
              <option value="">{t('Todo el cuaderno')}</option>
              {[...new Set([...folders, ...(view.folder ? [view.folder] : [])])].map((f) => <option key={f} value={f}>{f}</option>)}
            </select>
          </label>
          <label>
            {t('Sólo las que cumplan')}
            <input className="text-input" value={query} placeholder={t('estado:activo #cliente')} onChange={(e) => setQuery(e.target.value)} />
          </label>
          <label>
            {t('Agrupar por')}
            <select className="text-input" value={view.group ?? ''} onChange={(e) => onChange({ ...view, group: e.target.value || null })}>
              <option value="">{t('Sin agrupar')}</option>
              {keys.filter((k) => k !== COL_TASKS).map((k) => <option key={k} value={k}>{columnName(k)}</option>)}
            </select>
          </label>
          <fieldset>
            <legend>{t('Columnas')}</legend>
            {keys.map((k) => (
              <label key={k} className="tv-check">
                <input
                  type="checkbox"
                  checked={columns.includes(k)}
                  onChange={(e) => onChange({ ...view, columns: e.target.checked ? [...columns, k] : columns.filter((c) => c !== k) })}
                />
                {columnName(k)}
              </label>
            ))}
          </fieldset>
          <button className="tv-remove" onClick={onRemove}>
            <Trash2 size={14} /> {t('Quitar esta vista')}
          </button>
        </div>
      )}

      {error && <p className="modal-error" role="alert">{error}</p>}
      {rows?.length === 0 && !error && (
        <div className="tree-empty">
          <p>{view.query || view.folder ? t('Ninguna nota cumple con lo que pediste.') : t('Este cuaderno no tiene notas todavía.')}</p>
        </div>
      )}
      {!!rows?.length && (
        <div className="tv-scroll" tabIndex={0} role="region" aria-label={view.name}>
          <table>
            <thead>
              <tr>
                {shown.map((c) => {
                  const on = view.sort.key === c
                  return (
                    <th key={c} scope="col" aria-sort={on ? (view.sort.desc ? 'descending' : 'ascending') : undefined}>
                      <button onClick={() => sortBy(c)} title={t('Ordenar por {name}', { name: columnName(c) })}>
                        {columnName(c)}
                        {on && (view.sort.desc ? <ArrowDown size={12} /> : <ArrowUp size={12} />)}
                      </button>
                    </th>
                  )
                })}
              </tr>
            </thead>
            {groups.map((g) => {
              const part = g.rows.slice(0, left)
              left -= part.length
              if (!part.length) return null
              return (
                <tbody key={g.name}>
                  {view.group && (
                    <tr className="tv-group">
                      <th colSpan={shown.length} scope="rowgroup">
                        {g.name || t('Sin {name}', { name: columnName(view.group) })} <span>{g.rows.length}</span>
                      </th>
                    </tr>
                  )}
                  {part.map((r) => (
                    <tr key={r.path} className={r.path === openPath ? 'active' : undefined} onClick={() => onOpen(r.path)}>
                      <th scope="row">
                        <button title={r.path}>{displayName(r.path)}</button>
                      </th>
                      {columns.map((c) => <td key={c}><Cell row={r} column={c} /></td>)}
                    </tr>
                  ))}
                </tbody>
              )
            })}
          </table>
          {rows.length > MAX_ROWS && <p className="hint">{t('Se muestran las primeras {n}. Filtrá para ver el resto.', { n: MAX_ROWS })}</p>}
        </div>
      )}
    </div>
  )
}

function Cell({ row, column }: { row: NoteRow; column: string }): JSX.Element | null {
  if (column === COL_TASKS) {
    const { done, total } = row.tasks
    if (!total) return null
    return (
      <span className="tv-tasks">
        <progress value={done} max={total} aria-hidden /> {done}/{total}
      </span>
    )
  }
  const value = valueOf(row, column)
  if (typeof value === 'boolean') return <>{value ? t('Sí') : t('No')}</>
  const days = daysUntil(value, new Date())
  if (days === null) return <>{textOf(value)}</>
  const [y, m, d] = textOf(value).split(/[-T ]/).map(Number)
  const date = new Date(y, m - 1, d)
  const sameYear = y === new Date().getFullYear()
  return (
    <span className="tv-date" title={textOf(value)}>
      {date.toLocaleDateString(intlLocale(), { day: 'numeric', month: 'short', year: sameYear ? undefined : 'numeric' })}
      {Math.abs(days) <= 60 && <small>{new Intl.RelativeTimeFormat(intlLocale(), { numeric: 'auto' }).format(days, 'day')}</small>}
    </span>
  )
}

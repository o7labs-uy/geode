import type { JSX } from 'react'
import { Table2, Waypoints } from 'lucide-react'
import { MAP_PATH, tablePath, type TableView } from '@shared/views'
import { t } from '@shared/i18n'

/** Otras formas de mirar el cuaderno: el mapa de enlaces y las tablas guardadas. */
export function ViewsPanel({
  views,
  openPath,
  disabled,
  onOpen
}: {
  views: TableView[]
  openPath: string | null
  disabled?: boolean
  onOpen: (path: string) => void
}): JSX.Element {
  const item = (path: string, name: string, Icon: typeof Table2): JSX.Element => (
    <li key={path} className={`bookmark-item${path === openPath ? ' active' : ''}`}>
      <button className="bookmark-open" disabled={disabled} onClick={() => onOpen(path)}>
        <Icon size={14} />
        <span className="bookmark-name">{name}</span>
      </button>
    </li>
  )
  return (
    <ul className="bookmarks-list">
      {item(MAP_PATH, t('Mapa de enlaces'), Waypoints)}
      {views.map((v) => item(tablePath(v.name), v.name, Table2))}
    </ul>
  )
}

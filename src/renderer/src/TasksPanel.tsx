import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { displayName } from '@shared/links'
import type { NoteTask } from '@shared/tasks'
import { t } from '@shared/i18n'

export interface TasksPanelProps {
  /** Cambia cuando algo se guardó o cambió el árbol: recalcular. */
  refreshKey: number
  disabled: boolean
  /** Cuántas quedan, para la cabecera de la sección. */
  onCount: (n: number) => void
  onOpen: (path: string, line: number) => void
  /** Marca la tarea como hecha en su nota. */
  onDone: (task: NoteTask) => Promise<void>
}

/** Sección TAREAS: las casillas sin marcar de todo el cuaderno, agrupadas por nota. */
export function TasksPanel({ refreshKey, disabled, onCount, onOpen, onDone }: TasksPanelProps): JSX.Element {
  const [tasks, setTasks] = useState<NoteTask[] | null>(null)

  useEffect(() => {
    if (disabled) return
    let cancelled = false
    const id = window.setTimeout(() => {
      window.geode.vault.tasks().then(
        (res) => { if (!cancelled) setTasks(res) },
        () => { if (!cancelled) setTasks([]) }
      )
    }, tasks === null ? 0 : 1000)
    return () => {
      cancelled = true
      window.clearTimeout(id)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [refreshKey, disabled])

  const count = disabled ? 0 : tasks?.length ?? 0
  useEffect(() => onCount(count), [count, onCount])

  if (disabled) return <div className="tree-empty"><p>{t('Disponible en el presente.')}</p></div>
  if (tasks === null) return <div className="tree-empty"><p>{t('Buscando tareas…')}</p></div>
  if (tasks.length === 0) {
    return <div className="tree-empty"><p>{t('No hay tareas pendientes. Escribí «- [ ] algo» en una nota para crear una.')}</p></div>
  }

  const byNote = new Map<string, NoteTask[]>()
  for (const task of tasks) byNote.set(task.path, [...(byNote.get(task.path) ?? []), task])

  return (
    <div className="tasks-panel">
      {[...byNote].map(([path, list]) => (
        <section key={path}>
          <h4 className="tasks-note" title={path}>{displayName(path)}</h4>
          <ul className="tasks-list">
            {list.map((task) => (
              <li key={task.line} className="task-row">
                <input
                  type="checkbox"
                  checked={false}
                  aria-label={t('Marcar como hecha: {text}', { text: task.text })}
                  onChange={() => {
                    setTasks((prev) => prev?.filter((x) => x !== task) ?? null)
                    void onDone(task)
                  }}
                />
                <button title={task.text} onClick={() => onOpen(path, task.line)}>{task.text}</button>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  )
}

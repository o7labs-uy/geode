import { maskCode } from './links'
import { splitFrontmatter } from './obsidian'

/** Tareas `- [ ]` / `- [x]` de una nota. Módulo PURO (main + renderer), con tests. */
export interface Task {
  /** Línea (0-based) en el texto completo de la nota. */
  line: number
  done: boolean
  /** Texto de la tarea, sin la viñeta ni la casilla. */
  text: string
}

/** Una tarea pendiente con la nota donde está. */
export interface NoteTask extends Task {
  path: string
}

/** Viñeta (también dentro de citas `>`), casilla y texto no vacío: lo mismo que dibuja la vista previa. */
const TASK = /^((?:[ \t]*>)*[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+\[)([ xX])(\][ \t]+)(\S.*)$/

/** Tareas de la nota en orden; ignora el código, los `%%comentarios%%` y las propiedades. */
export function extractTasks(text: string): Task[] {
  const blank = (s: string): string => s.replace(/[^\n]/g, ' ')
  const start = splitFrontmatter(text)?.end ?? 0
  const masked = blank(text.slice(0, start)) + maskCode(text).slice(start).replace(/%%[\s\S]*?%%/g, blank)
  const maskedLines = masked.split('\n')
  const out: Task[] = []
  text.split('\n').forEach((raw, line) => {
    const m = TASK.exec(raw.replace(/\r$/, ''))
    // La casilla tiene que seguir visible tras enmascarar: si no, es código o un comentario.
    if (m && maskedLines[line][m[1].length - 1] === '[') out.push({ line, done: m[2] !== ' ', text: m[4].trim() })
  })
  return out
}

/**
 * Marca o desmarca la tarea de `line`. Con `expected`, sólo si sigue siendo la
 * misma tarea (la nota pudo cambiar desde que se listó). null si no hay nada que tocar.
 */
export function toggleTask(text: string, line: number, expected?: Task): string | null {
  const task = extractTasks(text).find((x) => x.line === line)
  if (!task || (expected && (task.text !== expected.text || task.done !== expected.done))) return null
  const lines = text.split('\n')
  lines[line] = lines[line].replace(TASK_BOX, (_m, pre: string) => `${pre}${task.done ? ' ' : 'x'}`)
  return lines.join('\n')
}

const TASK_BOX = /^((?:[ \t]*>)*[ \t]*(?:[-*+]|\d{1,9}[.)])[ \t]+\[)[ xX]/

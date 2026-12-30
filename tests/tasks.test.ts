import { describe, expect, it } from 'vitest'
import { extractTasks, toggleTask } from '../src/shared/tasks'

const NOTE = [
  '---',
  'estado: x',
  '---',
  '# Lista',
  '- [ ] comprar `pan`',
  '  1. [x] anidada',
  '> - [ ] en una cita',
  '```',
  '- [ ] en código',
  '```',
  '%%',
  '- [ ] en un comentario',
  '%%',
  '- [ ]',
  '- [ ] última'
].join('\n')

describe('tareas', () => {
  it('encuentra las tareas e ignora código, comentarios y casillas vacías', () => {
    expect(extractTasks(NOTE)).toEqual([
      { line: 4, done: false, text: 'comprar `pan`' },
      { line: 5, done: true, text: 'anidada' },
      { line: 6, done: false, text: 'en una cita' },
      { line: 14, done: false, text: 'última' }
    ])
  })

  it('marca y desmarca tocando sólo la casilla', () => {
    const once = toggleTask(NOTE, 4)!
    expect(once.split('\n')[4]).toBe('- [x] comprar `pan`')
    expect(toggleTask(once, 4)).toBe(NOTE)
    expect(toggleTask('- [ ] a\r\n- [ ] b\r\n', 1)).toBe('- [ ] a\r\n- [x] b\r\n')
  })

  it('no toca nada si la línea ya no es esa tarea', () => {
    expect(toggleTask(NOTE, 3)).toBeNull()
    expect(toggleTask(NOTE, 4, { line: 4, done: false, text: 'otra' })).toBeNull()
    expect(toggleTask(NOTE, 5, { line: 5, done: false, text: 'anidada' })).toBeNull()
  })
})

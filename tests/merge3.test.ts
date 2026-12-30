import { describe, expect, it } from 'vitest'
import { cloudOriginal, merge3, resolve } from '../src/shared/merge3'

const base = '# Web\n\nUna ronda.\n\n## Plazo\n\nSeis semanas.\n'

describe('juntar dos versiones de una nota', () => {
  it('lo que cambió de un solo lado no se pregunta', () => {
    const mine = base.replace('# Web', '# Sitio')
    const theirs = base.replace('Seis', 'Ocho')
    const p = merge3(base, mine, theirs, 'take')
    expect(p.some((x) => x.kind === 'choice')).toBe(false)
    expect(resolve(p, [])).toBe(mine.replace('Seis', 'Ocho'))
  })

  it('el mismo renglón en los dos lados es una elección', () => {
    const mine = base.replace('Una ronda.', 'Dos rondas.')
    const theirs = base.replace('Una ronda.', 'Una ronda y soporte.')
    const p = merge3(base, mine, theirs, 'ask')
    expect(p.filter((x) => x.kind === 'choice')).toEqual([{ kind: 'choice', mine: ['Dos rondas.'], theirs: ['Una ronda y soporte.'] }])
    expect(resolve(p, ['mine'])).toBe(mine)
    expect(resolve(p, ['theirs'])).toBe(theirs)
    expect(resolve(p, ['both'])).toBe(base.replace('Una ronda.', 'Dos rondas.\n\nUna ronda y soporte.'))
  })

  it('el mismo cambio en los dos lados, y sin base conocida', () => {
    const next = base.replace('Seis', 'Ocho')
    expect(resolve(merge3(base, next, next, 'ask'), [])).toBe(next)
    const p = merge3(null, base, next, 'ask')
    expect(p.filter((x) => x.kind === 'choice')).toHaveLength(1)
    expect(resolve(p, ['theirs'])).toBe(next)
    expect(resolve(p, ['mine'])).toBe(base)
  })

  it('borrar de un lado y editar del otro se pregunta', () => {
    const p = merge3('a\nb\nc', 'a\nc', 'a\nB\nc', 'take')
    expect(p).toContainEqual({ kind: 'choice', mine: [], theirs: ['B'] })
    expect(resolve(p, ['mine'])).toBe('a\nc')
  })

  it('agregar al final de los dos lados no pierde nada', () => {
    const p = merge3('a', 'a\nmío', 'a\nsuyo', 'take')
    expect(resolve(p, ['both'])).toBe('a\nmío\n\nsuyo')
  })

  it('reconoce la copia de la nube en los dos idiomas', () => {
    expect(cloudOriginal('a/Nota (versión de la nube).md')).toBe('a/Nota.md')
    expect(cloudOriginal('Nota (cloud version 2).md')).toBe('Nota.md')
    expect(cloudOriginal('Nota (borrador).md')).toBe(null)
  })
})

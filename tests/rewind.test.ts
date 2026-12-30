import { describe, expect, it } from 'vitest'
import { compareLines, headingAt, insertAfter, NoteTimeline, parseBlocks, replaceScope, scopeOf } from '../src/shared/rewind'

const timeline = (...texts: string[]): NoteTimeline =>
  new NoteTimeline(texts.map((text, i) => ({ oid: `v${i}`, message: '', timestamp: i, author: '', text })))

/** Historial de la parte que empieza en la línea `needle`. */
function hist(tl: NoteTimeline, now: string, needle: string): { oids: string[]; texts: string[]; lost: boolean } {
  const blocks = tl.blocks(now)
  const line = now.split('\n').indexOf(needle)
  const h = tl.history(now, scopeOf(blocks, blocks.findIndex((b) => line >= b.start && line < b.end)))
  return { oids: h.stops.map((s) => s.oid), texts: h.stops.map((s) => s.text), lost: h.lost }
}

const NOTE = '---\nx: 1\n---\n# Web\n\nIntro.\n\n## Páginas\n\n- Inicio\n- Blog\n\n### Carrito\n\nDos pasos.\n\n## Celular\n\nChico.\n'

describe('volver atrás por partes', () => {
  it('ubica bloques y secciones por línea', () => {
    const b = parseBlocks(NOTE)
    expect(b.map((x) => [x.start, x.end, x.level])).toEqual([
      [3, 4, 1], [5, 6, 0], [7, 8, 2], [9, 11, 0], [12, 13, 3], [14, 15, 0], [16, 17, 2], [18, 19, 0]
    ])
    expect(scopeOf(b, 2)).toEqual({ kind: 'section', start: 7, end: 15, title: 'Páginas' })
    expect(scopeOf(b, 4)).toMatchObject({ start: 12, end: 15 })
    expect(b[headingAt(b, 14)].text).toBe('Carrito')
  })

  it('un # dentro de código no abre una sección', () => {
    expect(parseBlocks('```\n# no\n\n## tampoco\n```\n\n# sí').map((b) => b.level)).toEqual([0, 1])
  })

  it('sólo cuenta las versiones donde cambió esa parte, con la fecha en que se escribió', () => {
    const a = NOTE.replace('- Blog', '- Notas')
    const b = a.replace('Chico.', 'Grande.')
    const tl = timeline(a, b, NOTE)
    expect(hist(tl, NOTE, '## Páginas')).toMatchObject({ oids: ['v0'], lost: false })
    expect(hist(tl, NOTE, '## Celular').oids).toEqual(['v0', 'v1'])
    expect(hist(tl, NOTE, 'Intro.').oids).toEqual([])
  })

  it('volver una sección no toca el resto', () => {
    const old = NOTE.replace('- Blog', '- Notas').replace('Chico.', 'Grande.')
    const tl = timeline(old, NOTE)
    const blocks = tl.blocks(NOTE)
    const scope = scopeOf(blocks, 2)
    const past = tl.history(NOTE, scope).stops[0].text
    expect(replaceScope(NOTE, scope, past)).toBe(NOTE.replace('- Blog', '- Notas'))
  })

  it('reconoce una sección renombrada, y si duda lo dice', () => {
    const now = '# A\n\n## Páginas\n\nuno dos tres cuatro\n'
    expect(hist(timeline('# A\n\n## Hojas\n\nuno dos tres cuatro\n'), now, '## Páginas')).toMatchObject({
      oids: ['v0'],
      lost: false
    })
    expect(hist(timeline('# A\n\n## Otra cosa\n\nnada que ver\n'), now, '## Páginas')).toMatchObject({
      oids: [],
      lost: true
    })
  })

  it('distingue secciones con el mismo título y sigue a las que se mueven', () => {
    const dup = '## Lunes\n\n### Notas\n\na1\n\n## Martes\n\n### Notas\n\nb1\n'
    const now = dup.replace('b1', 'b2')
    expect(hist(timeline(dup), now, '### Notas').oids).toEqual([])
    const moved = '## B\n\nb\n\n## A\n\na nueva\n'
    expect(hist(timeline('## A\n\na\n\n## B\n\nb\n'), moved, '## A').texts).toEqual(['## A\n\na'])
  })

  it('sigue un párrafo editado y no confunde uno nuevo con otro', () => {
    const old = 'El carrito va en tres pasos.\n\nFin.\n'
    const now = 'El carrito va en dos pasos.\n\nFin.\n\nRecién escrito.\n'
    const tl = timeline(old)
    expect(hist(tl, now, 'El carrito va en dos pasos.').texts).toEqual(['El carrito va en tres pasos.'])
    expect(hist(tl, now, 'Recién escrito.')).toMatchObject({ oids: [], lost: false })
  })

  it('lee igual las notas con saltos de línea de Windows', () => {
    expect(hist(timeline(NOTE.replace(/\n/g, '\r\n')), NOTE, '## Páginas').oids).toEqual([])
  })

  it('la comparación reconstruye los dos textos', () => {
    const now = 'uno dos tres\nigual\nse va'
    const past = 'uno dos cuatro\nigual\nvuelve otra\ny otra más'
    const lines = compareLines(now, past)
    const side = (skip: string): string =>
      lines.map((l) => l.filter((p) => p.op !== skip)).filter((l) => l.length).map((l) => l.map((p) => p.text).join('')).join('\n')
    expect(side('back')).toBe(now)
    expect(side('gone')).toBe(past)
  })
})

describe('párrafos borrados', () => {
  const V = '# Web\n\nIntro del sitio.\n\nContacto: Lucía, de compras.\n\nPlazo de seis semanas.\n'
  const NOW = V.replace('Contacto: Lucía, de compras.\n\n', '')

  it('quedan donde estaban y vuelven a su lugar', () => {
    const tl = timeline(V, NOW)
    const gone = tl.deleted(NOW)
    expect([...gone]).toEqual([[1, [{ text: 'Contacto: Lucía, de compras.', timestamp: 0 }]]])
    expect(insertAfter(NOW, tl.blocks(NOW), 1, gone.get(1)![0].text)).toBe(V)
  })

  it('no confunde lo editado, lo movido ni lo que volvió', () => {
    expect(timeline(V, V).deleted(V.replace('seis', 'ocho')).size).toBe(0)
    const moved = '# Web\n\nPlazo de seis semanas.\n\nIntro del sitio.\n\nContacto: Lucía, de compras.\n'
    expect(timeline(V).deleted(moved).size).toBe(0)
    expect(timeline(V, NOW, V).deleted(V).size).toBe(0)
  })

  it('sigue el lugar aunque el resto haya cambiado después', () => {
    const later = NOW.replace('Intro del sitio.', 'Intro del sitio nuevo.') + '\nUn cierre más largo acá.\n'
    expect([...timeline(V, NOW, later).deleted(later).keys()]).toEqual([1])
  })

  it('una sección entera es una sola cosa; al principio va tras las propiedades', () => {
    const full = '---\nx: 1\n---\nPrimero, un aviso largo.\n\n## Precio\n\nDos rondas de cambios.\n\n## Fin\n\nChau a todos.\n'
    const cut = '---\nx: 1\n---\n## Fin\n\nChau a todos.\n'
    const tl = timeline(full, cut)
    const gone = tl.deleted(cut).get(-1)!
    expect(gone.map((g) => g.text)).toEqual(['Primero, un aviso largo.\n\n## Precio\n\nDos rondas de cambios.'])
    expect(insertAfter(cut, tl.blocks(cut), -1, gone[0].text)).toBe(full.replace('---\nPrimero', '---\n\nPrimero'))
  })
})

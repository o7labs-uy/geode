import { describe, expect, it } from 'vitest'
import { spellWords } from '../src/shared/spell'

const words = (text: string): string[] => spellWords(text).map((w) => w.word)

describe('spellWords', () => {
  it('toma la prosa y conserva las posiciones', () => {
    const text = '---\ntitulo: herror\n---\n# Canción `cod` y más'
    expect(words(text)).toEqual(['Canción', 'más'])
    for (const w of spellWords(text)) expect(text.slice(w.from, w.from + w.word.length)).toBe(w.word)
  })
  it('saltea código, enlaces, direcciones, etiquetas y fórmulas', () => {
    expect(words('```\nxx yy\n```\nver [[Notta]] #etiqeta https://exmple.com/aa ana@corre.uy foto.png $alpa$ <span>')).toEqual(['ver'])
    expect(words('un [texto](ruta/larga.md) ![pie](x.png)')).toEqual(['un', 'texto', 'pie'])
  })
  it('saltea siglas, camelCase y palabras con números', () => {
    expect(words('ONU iPhone h2o talle_xl don’t bien')).toEqual(["don't", 'bien'])
  })
  it('un precio no esconde el texto que sigue', () => {
    expect(words('de $5 pasa a $10 hoy')).toContain('pasa')
  })
})

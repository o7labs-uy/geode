/** Qué palabras de una nota Markdown pasan por el corrector. Puro: lo prueba tests/spell.test.ts. */
import { WIKILINK_SOURCE, maskCode } from './links'
import { splitFrontmatter } from './obsidian'

export interface SpellWord {
  word: string
  /** Posición en el texto de la nota. */
  from: number
}

/** Lo que no es prosa: fórmulas, enlaces, direcciones, archivos, HTML y etiquetas. */
const NOT_PROSE = [
  /\$\$[\s\S]*?\$\$|\$[^\s$](?:[^\n$]*[^\s$])?\$/g,
  new RegExp(WIKILINK_SOURCE, 'g'),
  /\]\([^)\n]*\)|^\s*\[[^\]\n]+\]:.*$/gm,
  /<\/?[a-zA-Z!][^>\n]*>/g,
  /\b(?:https?:\/\/|www\.)\S+|\S+@\S+/g,
  /[\p{L}\p{N}_-]+\.[a-z]{2,4}(?![\p{L}\p{N}])/gu,
  /(^|[\s(])#[\p{L}\p{N}_\-/]+/gu
]

/** Palabras de la prosa, sin siglas, camelCase ni las que llevan números. */
export function spellWords(text: string): SpellWord[] {
  const blank = (s: string): string => s.replace(/[^\n]/g, ' ')
  const end = splitFrontmatter(text)?.end ?? 0
  let prose = blank(text.slice(0, end)) + maskCode(text.slice(end))
  for (const re of NOT_PROSE) prose = prose.replace(re, blank)
  const words: SpellWord[] = []
  for (const m of prose.matchAll(/[\p{L}\p{M}\p{N}_]+(?:['’]\p{L}+)*/gu)) {
    if (m[0].length < 2 || /[\p{N}_]/u.test(m[0]) || /.\p{Lu}/u.test(m[0])) continue
    words.push({ word: m[0].replaceAll('’', "'"), from: m.index })
  }
  return words
}

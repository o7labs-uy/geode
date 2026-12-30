import { EditorState, StateField, type Extension, type Range } from '@codemirror/state'
import { Decoration, EditorView, WidgetType, type DecorationSet } from '@codemirror/view'
import { diffLines } from 'diff'
import { splitFrontmatter } from '@shared/obsidian'
import { t } from '@shared/i18n'

/** Un cambio del borrador: qué renglones son nuevos y qué decía ahí la nota. */
export interface DraftChange {
  /** Primer renglón (desde 1) y cuántos son; 0 = sólo se quitó. */
  line: number
  count: number
  before: string
}

/** Cambios de `text` respecto de `base`, por renglones. */
export function draftChanges(base: string, text: string): DraftChange[] {
  const out: DraftChange[] = []
  let line = 1
  let open: DraftChange | null = null
  // Con salto final en ambos: si no, la última línea difiere sólo por eso.
  for (const part of diffLines(base + '\n', text + '\n')) {
    if (!part.added && !part.removed) {
      line += part.count
      open = null
      continue
    }
    if (!open) out.push((open = { line, count: 0, before: '' }))
    if (part.removed) open.before = part.value.replace(/\n$/, '')
    else {
      open.count = part.count
      line += part.count
    }
  }
  // Agregar o quitar renglones en blanco no es un cambio que mostrar.
  const lines = text.split('\n')
  return out.filter((c) => c.before.trim() || lines.slice(c.line - 1, c.line - 1 + c.count).some((l) => l.trim()))
}

class BeforeWidget extends WidgetType {
  constructor(readonly text: string) {
    super()
  }
  eq(other: BeforeWidget): boolean {
    return other.text === this.text
  }
  toDOM(): HTMLElement {
    const el = document.createElement('div')
    el.className = 'cm-draft-before'
    const label = document.createElement('span')
    label.textContent = t('Antes decía:')
    el.append(label, ` ${this.text.trim()}`)
    return el
  }
  ignoreEvent(): boolean {
    return false
  }
}

/** Muestra, sobre cada cambio del borrador, lo que dice la nota. */
export function draftMarks(base: string): Extension {
  const build = (state: EditorState): DecorationSet => {
    const text = state.doc.toString()
    const props = splitFrontmatter(text)?.end ?? 0
    const marks: Range<Decoration>[] = []
    for (const c of draftChanges(base, text)) {
      const at = state.doc.line(Math.min(c.line, state.doc.lines))
      if (at.from < props) continue // las propiedades se ven en su panel
      if (c.before.trim()) {
        const past = c.line > state.doc.lines
        marks.push(Decoration.widget({ widget: new BeforeWidget(c.before), block: true, side: past ? 1 : -1 }).range(past ? at.to : at.from))
      }
      for (let i = 0; i < c.count && c.line + i <= state.doc.lines; i++) {
        marks.push(Decoration.line({ class: 'cm-draft-new' }).range(state.doc.line(c.line + i).from))
      }
    }
    return Decoration.set(marks, true)
  }
  return StateField.define<DecorationSet>({
    create: build,
    // ponytail: compara la nota entera en cada tecla; acotar al tramo editado si se nota en notas enormes.
    update: (marks, tr) => (tr.docChanged ? build(tr.state) : marks),
    provide: (f) => EditorView.decorations.from(f)
  })
}

import { StateEffect, StateField, type EditorState, type Extension } from '@codemirror/state'
import { Decoration, EditorView, ViewPlugin, type DecorationSet, type ViewUpdate } from '@codemirror/view'
import { spellWords } from '@shared/spell'

/** Palabra subrayada y dónde está. */
export interface Misspelled {
  word: string
  from: number
  to: number
}

/** Lo que ya contestó el corrector (palabra → está mal). Lo comparten todos los editores. */
const verdicts = new Map<string, boolean>()
const editors = new Set<Checker>()

const setMarks = StateEffect.define<DecorationSet>()
const mark = Decoration.mark({ class: 'cm-spell' })

const marksField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(marks, tr) {
    marks = marks.map(tr.changes)
    for (const e of tr.effects) if (e.is(setMarks)) marks = e.value
    return marks
  },
  provide: (f) => EditorView.decorations.from(f)
})

class Checker {
  private timer = 0
  /** Se está escribiendo: la palabra del cursor todavía no se juzga. */
  private typing = false

  constructor(private readonly view: EditorView) {
    editors.add(this)
    this.schedule(0)
  }

  update(u: ViewUpdate): void {
    if (u.docChanged) {
      this.typing = u.transactions.some((tr) => tr.isUserEvent('input') || tr.isUserEvent('delete'))
      this.schedule(400)
    } else if (u.startState.readOnly !== u.state.readOnly) {
      this.schedule(0)
    } else if (u.selectionSet && this.typing) {
      this.typing = false
      this.schedule(400)
    }
  }

  destroy(): void {
    window.clearTimeout(this.timer)
    this.timer = -1
    editors.delete(this)
  }

  schedule(ms: number): void {
    window.clearTimeout(this.timer)
    this.timer = window.setTimeout(() => {
      this.run().catch((e) => console.warn('[corrector] no se pudo revisar la nota:', e))
    }, ms)
  }

  private async run(): Promise<void> {
    const { doc, readOnly } = this.view.state
    const words = readOnly ? [] : spellWords(doc.toString())
    const unknown = [...new Set(words.map((w) => w.word).filter((w) => !verdicts.has(w)))]
    if (unknown.length > 0) {
      const bad = new Set(await window.geode.spell.check(unknown))
      for (const w of unknown) verdicts.set(w, bad.has(w))
    }
    // Cambió mientras tanto: ya hay otra revisión en camino.
    if (this.timer === -1 || this.view.state.doc !== doc) return
    const head = this.typing ? this.view.state.selection.main.head : -1
    const marks = Decoration.set(
      words
        .map((w) => ({ from: w.from, to: w.from + w.word.length, bad: verdicts.get(w.word) }))
        .filter((w) => w.bad && !(head >= w.from && head <= w.to))
        .map((w) => mark.range(w.from, w.to))
    )
    this.view.dispatch({ effects: setMarks.of(marks) })
  }
}

/** Subraya las palabras mal escritas de la nota. */
export function spellcheckExtension(): Extension {
  return [marksField, ViewPlugin.define((view) => new Checker(view))]
}

/** La palabra subrayada en `pos`, o null. */
export function misspelledAt(state: EditorState, pos: number): Misspelled | null {
  let found: Misspelled | null = null
  state.field(marksField, false)?.between(pos, pos, (from, to) => {
    found = { from, to, word: state.sliceDoc(from, to) }
    return false
  })
  return found
}

/** Suma la palabra al diccionario personal y la deja de subrayar en todos los paneles. */
export async function learnWord(word: string): Promise<void> {
  await window.geode.spell.add(word.replaceAll('’', "'"))
  verdicts.clear()
  for (const e of editors) e.schedule(0)
}

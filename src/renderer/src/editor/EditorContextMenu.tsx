import { t } from '@shared/i18n'
import { useLayoutEffect, useRef, useState } from 'react'
import type { JSX } from 'react'
import { createPortal } from 'react-dom'
import type { EditorView } from '@codemirror/view'
import { BookPlus, ClipboardPaste, Copy, FilePlus2, History, Scissors, TextSelect } from 'lucide-react'
import { linkTargetFromSelection } from '@shared/links'
import type { SpellSuggestion } from '@shared/ipc'
import type { ScopeKind } from '@shared/rewind'
import { IS_MAC } from '../shortcuts'

/** Posición (en pantalla) donde se abrió el menú contextual del editor. */
export interface EditorMenuAt {
  x: number
  y: number
}

/**
 * Convierte la selección del editor en `[[destino]]` (con alias si el nombre
 * tuvo que limpiarse) y devuelve el destino, o null si no se pudo.
 */
export function linkSelection(view: EditorView): string | null {
  const { from, to } = view.state.selection.main
  const sel = view.state.sliceDoc(from, to)
  const target = linkTargetFromSelection(sel)
  if (!target) return null
  // Conservar los espacios de los bordes fuera del enlace.
  const lead = sel.length - sel.trimStart().length
  const trail = sel.length - sel.trimEnd().length
  const text = sel.trim()
  const alias = text !== target && !/[[\]]/.test(text) ? `|${text}` : ''
  const link = `[[${target}${alias}]]`
  const a = from + lead
  const b = to - trail
  view.dispatch({
    changes: { from: a, to: b, insert: link },
    selection: { anchor: a + link.length },
    userEvent: 'input'
  })
  return target
}

interface EditorContextMenuProps {
  view: EditorView
  at: EditorMenuAt
  /** Palabra mal escrita bajo el clic, si la hay. */
  spell: SpellSuggestion | null
  onClose: () => void
  /** Crea la nota destino del enlace recién insertado (si la app lo permite). */
  onCreateLinkedNote?: (target: string) => void
  /** Volver atrás la parte donde se hizo clic (línea 0-based). */
  onRewind?: (kind: ScopeKind, line: number) => void
}

const MOD = IS_MAC ? '⌘' : 'Ctrl+'

/**
 * Menú contextual del editor: crear una nota enlazada a partir de la selección
 * y las acciones clásicas (cortar, copiar, pegar, seleccionar todo). Usa el
 * portapapeles del sistema vía `navigator.clipboard`.
 */
export function EditorContextMenu({ view, at, spell, onClose, onCreateLinkedNote, onRewind }: EditorContextMenuProps): JSX.Element {
  const menuRef = useRef<HTMLUListElement>(null)
  const [pos, setPos] = useState(at)
  const readOnly = view.state.readOnly
  const { from, to } = view.state.selection.main
  const selection = view.state.sliceDoc(from, to)
  const line = view.state.doc.lineAt(from).number - 1
  const hasSel = from !== to
  const canLink = !readOnly && !!onCreateLinkedNote && linkTargetFromSelection(selection) !== ''

  // Que el menú no se salga de la ventana (cerca de los bordes, se abre hacia adentro).
  useLayoutEffect(() => {
    const el = menuRef.current
    if (!el) return
    const r = el.getBoundingClientRect()
    const x = Math.max(4, Math.min(at.x, window.innerWidth - r.width - 4))
    const y = Math.max(4, Math.min(at.y, window.innerHeight - r.height - 4))
    if (x !== at.x || y !== at.y) setPos({ x, y })
  }, [at, spell])

  // Escape cierra el menú.
  useLayoutEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape') {
        e.preventDefault()
        onClose()
        view.focus()
      }
    }
    window.addEventListener('keydown', onKey, true)
    return () => window.removeEventListener('keydown', onKey, true)
  }, [onClose, view])

  /** Cierra el menú, ejecuta la acción y devuelve el foco al editor. */
  const act = (fn: () => void | Promise<void>) => (): void => {
    onClose()
    void (async () => {
      try {
        await fn()
      } catch (e) {
        console.warn('[editor] acción del menú contextual falló:', e)
      }
      view.focus()
    })()
  }

  const copy = async (): Promise<void> => {
    if (hasSel) await navigator.clipboard.writeText(selection)
  }

  const cut = async (): Promise<void> => {
    if (!hasSel || readOnly) return
    await navigator.clipboard.writeText(selection)
    view.dispatch({ changes: { from, to, insert: '' }, selection: { anchor: from }, userEvent: 'delete.cut' })
  }

  const paste = async (): Promise<void> => {
    if (readOnly) return
    const text = await navigator.clipboard.readText()
    if (!text) return
    const r = view.state.selection.main
    view.dispatch({
      changes: { from: r.from, to: r.to, insert: text },
      selection: { anchor: r.from + text.length },
      scrollIntoView: true,
      userEvent: 'input.paste'
    })
  }

  const selectAll = (): void => {
    view.dispatch({ selection: { anchor: 0, head: view.state.doc.length } })
  }

  /** Cambia la palabra mal escrita que está bajo el cursor. */
  const correct = (word: string, fix: string): void => {
    const line = view.state.doc.lineAt(from)
    let i = line.text.indexOf(word)
    while (i !== -1 && line.from + i + word.length < from) i = line.text.indexOf(word, i + 1)
    if (i === -1 || line.from + i > from) return
    const start = line.from + i
    view.dispatch({
      changes: { from: start, to: start + word.length, insert: fix },
      selection: { anchor: start + fix.length },
      userEvent: 'input'
    })
  }

  const createLinked = (): void => {
    const target = linkSelection(view)
    if (target) onCreateLinkedNote?.(target)
  }

  const item = (
    label: string,
    icon: JSX.Element,
    run: () => void | Promise<void>,
    enabled: boolean,
    kbd?: string,
    title?: string
  ): JSX.Element => (
    <li
      className={enabled ? undefined : 'ctx-disabled'}
      aria-disabled={!enabled}
      title={title}
      onClick={enabled ? act(run) : undefined}
    >
      {icon} {label}
      {kbd && <span className="ctx-kbd">{kbd}</span>}
    </li>
  )

  return createPortal(
    <div
      className="ctx-overlay"
      onMouseDown={(e) => {
        // Click fuera del menú: cerrar sin mover el cursor del editor.
        if (e.target === e.currentTarget) {
          e.preventDefault()
          onClose()
          view.focus()
        }
      }}
      onContextMenu={(e) => {
        e.preventDefault()
        onClose()
      }}
    >
      <ul
        ref={menuRef}
        className="ctx-menu"
        style={{ left: pos.x, top: pos.y }}
        // Evita que el editor pierda la selección al clickear en el menú.
        onMouseDown={(e) => e.preventDefault()}
      >
        {!readOnly && spell && (
          <>
            {spell.suggestions.slice(0, 5).map((s) => (
              <li key={s} className="ctx-spell" onClick={act(() => correct(spell.word, s))}>{s}</li>
            ))}
            {spell.suggestions.length === 0 && <li className="ctx-disabled" aria-disabled>{t('Sin sugerencias')}</li>}
            {item(t('Agregar al diccionario'), <BookPlus size={14} />, () => window.geode.spell.addWord(spell.word), true)}
            <li className="ctx-sep" />
          </>
        )}
        {!readOnly && (
          <>
            {item(
              t('Crear nota enlazada'),
              <FilePlus2 size={14} />,
              createLinked,
              canLink,
              undefined,
              canLink
                ? t('Convierte la selección en un enlace [[…]] y crea esa nota')
                : t('Seleccioná una palabra o frase (de una sola línea) para crear una nota enlazada')
            )}
            <li className="ctx-sep" />
            {item(t('Cortar'), <Scissors size={14} />, cut, hasSel, `${MOD}X`)}
          </>
        )}
        {item(t('Copiar'), <Copy size={14} />, copy, hasSel, `${MOD}C`)}
        {!readOnly && item(t('Pegar'), <ClipboardPaste size={14} />, paste, true, `${MOD}V`)}
        <li className="ctx-sep" />
        {item(t('Seleccionar todo'), <TextSelect size={14} />, selectAll, view.state.doc.length > 0, `${MOD}A`)}
        {!readOnly && onRewind && (
          <>
            <li className="ctx-sep" />
            {item(t('Volver atrás este fragmento'), <History size={14} />, () => onRewind('block', line), true)}
            {item(t('Volver atrás esta sección'), <History size={14} />, () => onRewind('section', line), true)}
          </>
        )}
      </ul>
    </div>,
    document.body
  )
}

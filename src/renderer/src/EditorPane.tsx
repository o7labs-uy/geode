import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { JSX, DragEvent, ReactNode } from 'react'
import type { Extension } from '@codemirror/state'
import type { EditorView } from '@codemirror/view'
import { isolateHistory } from '@codemirror/commands'
import { X, Eye, PenLine, SplitSquareHorizontal, Columns2, FileQuestion, ImageOff, ExternalLink, File as FileIcon, FilePen, GitCompareArrows, History } from 'lucide-react'
import { extOf, isAttachmentPath, isImagePath, relativeFrom, vaultFileUrl } from '@shared/attachments'
import { PropertiesPanel } from './PropertiesPanel'
import { displayName, isNotePath } from '@shared/links'
import { isSpecialPath, MAP_PATH } from '@shared/views'
import type { LeafPane, DropZone } from './paneTree'
import { CodeMirrorEditor, type EditorHandle } from './editor/CodeMirrorEditor'
import { MarkdownPreview } from './MarkdownPreview'
import { InboxView, type InboxHost } from './InboxView'
import { FormatToolbar } from './FormatToolbar'
import { TableEditor } from './TableEditor'
import { writeTable, type TableAtCursor } from './editor/formatting'
import { PREF_FORMAT_TOOLBAR, useBoolPref } from './prefs'
import { t } from '@shared/i18n'
import { labelOf, useShortcuts } from './shortcuts'
import { toggleTask } from '@shared/tasks'
import { blockAt, headingAt, insertAfter, normalizeEol, NoteTimeline, parseBlocks, replaceScope, scopeOf, type RewindStop, type Scope, type ScopeKind } from '@shared/rewind'
import { cloudOriginal, merge3, resolve, type Piece } from '@shared/merge3'
import type { NoteDraft } from '@shared/ipc'
import { RewindHandle, RewindUndo, RewindView, scopeName, stopDate, type Gone, type RewindTarget } from './Rewind'
import { MergeView, type Side } from './MergeView'
import { draftChanges } from './editor/draftMarks'

/** Payload del arrastre de una tab. Se guarda en módulo porque `dataTransfer`
 *  no es legible durante `dragover` (solo en `drop`). */
export interface TabDrag {
  srcPaneId: string
  path: string
}
let dragPayload: TabDrag | null = null

/** Handle imperativo que cada panel expone al App (flush, editor, preview). */
export interface PaneHandle {
  flush(): Promise<void>
  /** Otro panel editó `path`: si este panel la muestra, se actualiza en vivo. */
  syncFromOtherPane(path: string, doc: string): void
  getEditor(): EditorHandle | null
  togglePreview(): void
  isPreview(): boolean
  /** Volver atrás la nota, o la sección/el fragmento donde está el cursor. */
  rewind(kind: ScopeKind): void
  /** Pasa del texto de la nota a su borrador (lo empieza si no hay) y al revés. */
  toggleDraft(): void
}

/** Lo que se está eligiendo entre dos versiones. */
interface MergeTarget {
  /** La nota al empezar: si cambia por debajo, la elección ya no vale. */
  text: string
  pieces: Piece[]
  mine: Side
  theirs: Side
  hint: string
  onDone: (text: string) => Promise<void>
}

/** Aviso entre paneles: el borrador de una nota cambió en otro. */
const DRAFT_EVENT = 'geode-draft'

export interface EditorPaneProps {
  pane: LeafPane
  /** Panel enfocado: recibe el resaltado y es el objetivo de IA/timeline/stats. */
  isActive: boolean
  /** Cambia para forzar recarga del contenido desde disco (checkout/restore). */
  reloadNonce: number
  /** Extensiones inyectadas por plugins. */
  extraExtensions: Extension[]
  onFocusPane: (paneId: string) => void
  onSelectTab: (paneId: string, path: string) => void
  /** Fija la tab de preview como permanente (doble click sobre la tab). */
  onPinTab: (paneId: string, path: string) => void
  onCloseTab: (paneId: string, path: string) => void
  onReorderTab: (paneId: string, path: string, toIndex: number) => void
  onDropTab: (drag: TabDrag, dstPaneId: string, zone: DropZone) => void
  onSplit: (paneId: string, dir: 'row' | 'col') => void
  /** Divide el panel con la vista previa en vivo de la misma nota a la derecha. */
  onPreviewBeside: (paneId: string) => void
  onNoteOpen: (paneId: string, path: string, content: string) => void
  onNoteChange: (paneId: string, path: string, content: string) => void
  onSaved: (paneId: string) => void
  /** Guarda una versión de lo pendiente antes de volver algo atrás (lanza si falla). */
  onBeforeRewind: () => Promise<void>
  /** Quita la copia de la nube de un conflicto ya resuelto (queda en el historial). */
  onRemoveCopy: (path: string) => Promise<void>
  /** Cambia cuando hay versiones nuevas: el historial leído quedó viejo. */
  historyKey: string | null
  onRequestAi: (paneId: string) => void
  registerHandle: (paneId: string, handle: PaneHandle | null) => void
  /** oid en preview; null/undefined = presente en vivo. Al fijarse, el panel
   *  carga su contenido del árbol del commit (solo lectura) en vez del disco. */
  previewOid?: string | null
  /** Archivos de la bóveda (notas + imágenes) para resolver/autocompletar enlaces. */
  files: string[]
  /** Abre (o crea) el destino de un enlace `[[...]]` escrito en `fromPath`. */
  onOpenLink: (target: string, fromPath: string) => void
  /** Crea (sin abrir) la nota de un enlace recién hecho desde el menú del editor. */
  onCreateLinkedNote: (target: string, fromPath: string) => void
  /** Aviso breve al usuario (errores al pegar imágenes). */
  onNotify: (message: string) => void
  /** Click/Ctrl+click en una etiqueta `#tag`: buscar notas con esa etiqueta. */
  onOpenTag: (tag: string) => void
  /** Bóveda de Obsidian con wikilinks: las imágenes pegadas se insertan como `![[x]]`. */
  useWikilinks: boolean
  /** Dibuja una pestaña que no es una nota (el mapa, una tabla). */
  renderSpecial: (path: string, paneId: string) => JSX.Element | null
  /** Bandeja de entrada: sus archivos se muestran como propuesta de notas, no en el editor. */
  inbox: InboxHost | null
  /** Botón global que va al final de la barra (solo en el panel de arriba a la derecha). */
  cornerAction?: ReactNode
}

const AUTOSAVE_MS = 600

/** Nombre visible de una tab (nota sin extensión, o el archivo con su extensión). */
export function tabName(path: string): string {
  return path === MAP_PATH ? t('Mapa') : displayName(path)
}

/** Un panel del área de edición: barra de tabs + editor (o vista previa). */
export function EditorPane(props: EditorPaneProps): JSX.Element {
  const { pane, isActive, reloadNonce, extraExtensions } = props
  const { bindings: shortcutBindings } = useShortcuts()
  const [content, setContent] = useState('')
  const [epoch, setEpoch] = useState(0)
  const [preview, setPreview] = useState(false)
  // La nota activa no existía en el commit en preview → tab fantasma (SOFT-03).
  const [ghost, setGhost] = useState(false)
  const [dropZone, setDropZone] = useState<DropZone | null>(null)
  const [dragOverTab, setDragOverTab] = useState<number | null>(null)
  /** Tabla abierta en el editor visual (null = cerrado). */
  const [editingTable, setEditingTable] = useState<TableAtCursor | null>(null)
  const [showToolbar] = useBoolPref(PREF_FORMAT_TOOLBAR, true)
  /** Ver el YAML de propiedades como texto en el editor (por defecto oculto). */
  const [showRawYaml, setShowRawYaml] = useState(false)
  /** Pedido de "agregar propiedad" desde la barra de formato. */
  const [addPropNonce, setAddPropNonce] = useState(0)
  /** Parte que se está comparando con sus versiones (null = editando normal). */
  const [rewind, setRewind] = useState<RewindTarget | null>(null)
  /** Lo último que se volvió atrás, para ofrecer deshacerlo. */
  const [undo, setUndo] = useState<{ after: string; message: string; run: () => void } | null>(null)
  /** Dos versiones de la nota entre las que hay que elegir. */
  const [merge, setMerge] = useState<MergeTarget | null>(null)
  /** Borrador de la nota activa, si tiene, y si es lo que se está editando. */
  const [draft, setDraft] = useState<NoteDraft | null>(null)
  const [drafting, setDrafting] = useState(false)
  /** Ruta cuyo borrador está en el editor (null = se edita la nota). */
  const draftingRef = useRef<{ path: string; base: string } | null>(null)

  const editorRef = useRef<EditorHandle>(null)
  const pendingRef = useRef<{ path: string; content: string; base?: string } | null>(null)
  const timerRef = useRef<number | null>(null)
  const propsRef = useRef(props)
  propsRef.current = props
  const previewRef = useRef(preview)
  previewRef.current = preview

  /** Texto como lo ve el editor (saltos de línea normalizados). */
  const text = useMemo(() => normalizeEol(content), [content])
  const textRef = useRef(text)
  textRef.current = text
  const timelineRef = useRef<{ key: string; timeline: Promise<NoteTimeline | null> } | null>(null)

  const { inbox } = props
  const inboxItem = props.previewOid == null ? inbox?.state.items.find((i) => i.path === pane.active) : undefined
  const special = !!pane.active && isSpecialPath(pane.active)
  const isNote = !!pane.active && isNotePath(pane.active) && !inboxItem && !ghost && props.previewOid == null
  const canRewind = isNote && !drafting
  /** Copia que dejó la nube cuando esta nota se editó en dos computadoras. */
  const cloudCopy = useMemo(() => (pane.active ? (props.files.find((f) => cloudOriginal(f) === pane.active) ?? null) : null), [props.files, pane.active])
  const original = pane.active ? cloudOriginal(pane.active) : null
  const comparing = !!rewind || !!merge

  const flush = async (): Promise<void> => {
    // Nunca escribir a disco durante la preview del pasado (Pitfall 1, SOFT-05).
    if (propsRef.current.previewOid != null) return
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current)
      timerRef.current = null
    }
    const pending = pendingRef.current
    if (!pending) return
    pendingRef.current = null
    if (pending.base !== undefined) {
      await window.geode.vault.setDraft(pending.path, { base: pending.base, text: pending.content })
      return
    }
    await window.geode.vault.writeNote(pending.path, pending.content)
    propsRef.current.onSaved(pane.id)
  }

  // Registrar el handle imperativo una vez por panel; al desmontar, flush para no
  // perder cambios. Usa refs para leer el estado fresco sin re-registrar.
  useEffect(() => {
    const handle: PaneHandle = {
      flush,
      getEditor: () => editorRef.current,
      togglePreview: () => setPreview((p) => !p),
      isPreview: () => previewRef.current,
      rewind: (kind) => {
        const line = editorView()?.state
        void openRewindRef.current(kind, line ? line.doc.lineAt(line.selection.main.head).number - 1 : 0)
      },
      toggleDraft: () => void showDraftRef.current(!draftingRef.current),
      syncFromOtherPane: (path, doc) => {
        if (propsRef.current.pane.active !== path || draftingRef.current?.path === path) return
        // Lo que tipeó el otro panel es lo más nuevo: este panel no debe volver a
        // escribir su copia vieja al disco (se pisarían entre sí).
        if (pendingRef.current?.path === path) {
          pendingRef.current = null
          if (timerRef.current !== null) {
            window.clearTimeout(timerRef.current)
            timerRef.current = null
          }
        }
        setContent(doc)
        editorRef.current?.syncDoc(doc)
      }
    }
    propsRef.current.registerHandle(pane.id, handle)
    return () => {
      void flush()
      propsRef.current.registerHandle(pane.id, null)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pane.id])

  // Cargar el contenido de la nota activa desde disco (al cambiar de nota o al
  // pedir recarga por checkout/restore).
  useEffect(() => {
    let cancelled = false
    void (async () => {
      // Persistir lo pendiente antes de cambiar de nota, para no perderlo.
      await flush()
      if (cancelled) return
      // Lo que se recarga es la nota: el borrador en curso no se toca.
      if (draftingRef.current && draftingRef.current.path === pane.active && propsRef.current.previewOid == null) return
      draftingRef.current = null
      setDrafting(false)
      setDraft(null)
      if (!pane.active) {
        if (!cancelled) {
          setGhost(false)
          setContent('')
        }
        return
      }
      const previewOid = propsRef.current.previewOid
      // Los adjuntos no se leen como texto: se muestran por el protocolo de la bóveda.
      if (isAttachmentPath(pane.active) || isSpecialPath(pane.active)) {
        if (!cancelled) {
          setGhost(false)
          setContent('')
        }
        return
      }
      try {
        // En preview leemos del árbol del commit; si no, del disco.
        const text = previewOid
          ? await window.geode.git.readNoteAt(previewOid, pane.active)
          : await window.geode.vault.readNote(pane.active)
        if (cancelled) return
        if (text === null) {
          // La nota no existía en ese momento del pasado → fantasma.
          setGhost(true)
          return
        }
        setGhost(false)
        setContent(text)
        setEpoch((e) => e + 1)
        propsRef.current.onNoteOpen(pane.id, pane.active, text)
        if (!previewOid && isNotePath(pane.active)) {
          const saved = await window.geode.vault.getDraft(pane.active).catch((e) => {
            console.warn('[borrador]', e)
            return null
          })
          if (!cancelled) setDraft(saved)
        }
      } catch {
        // Error real de lectura (no "no existía"): también se muestra como fantasma.
        if (cancelled) return
        setGhost(true)
      }
    })()
    return () => {
      cancelled = true
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pane.active, reloadNonce, props.previewOid])

  const handleChange = (doc: string): void => {
    if (!pane.active) return
    // Durante la preview del pasado el editor es de solo lectura: los únicos
    // `docChanged` que llegan acá son las recargas programáticas del texto
    // pasado (EditorState.readOnly no las suprime). NO deben marcar la nota como
    // sucia ni encolar escritura: de lo contrario, al salir de la preview el
    // flush escribiría ese texto pasado sobre el archivo presente en disco,
    // perdiendo cambios sin guardar (viola la edición no-destructiva, SOFT-01/02).
    if (propsRef.current.previewOid != null) return
    setContent(doc)
    const editing = draftingRef.current
    pendingRef.current = { path: pane.active, content: doc, base: editing?.base }
    if (timerRef.current !== null) window.clearTimeout(timerRef.current)
    timerRef.current = window.setTimeout(() => void flush(), AUTOSAVE_MS)
    if (editing) {
      window.dispatchEvent(new CustomEvent(DRAFT_EVENT, { detail: { from: pane.id, path: pane.active, text: doc } }))
      return
    }
    propsRef.current.onNoteChange(pane.id, pane.active, doc)
  }

  // ── Volver atrás ───────────────────────────────────────────────────────────

  function editorView(): EditorView | null {
    let view: EditorView | null = null
    editorRef.current?.run((v) => {
      view = v
      return true
    })
    return view
  }

  /** Historial de la nota activa; se relee sólo si hay versiones nuevas o con `fresh`. */
  const loadTimeline = (fresh = false): Promise<NoteTimeline | null> => {
    const path = pane.active
    if (!path) return Promise.resolve(null)
    const key = `${path}\n${props.historyKey}`
    if (fresh || timelineRef.current?.key !== key) {
      timelineRef.current = {
        key,
        timeline: window.geode.git.noteVersions(path).then(
          (v) => new NoteTimeline(v),
          (e) => {
            console.warn('[rewind] no se pudo leer el historial:', e)
            timelineRef.current = null
            return null
          }
        )
      }
    }
    return timelineRef.current!.timeline
  }

  /** Abre la comparación de una parte con sus versiones anteriores. */
  const openRewind = async (kind: ScopeKind, line: number): Promise<void> => {
    const path = pane.active
    if (!path || !canRewind) return
    const timeline = await loadTimeline(true)
    if (propsRef.current.pane.active !== path) return
    if (!timeline) {
      propsRef.current.onNotify(t('No se pudo leer el historial de la nota'))
      return
    }
    const now = textRef.current
    const whole: Scope = { kind: 'note', start: 0, end: now.split('\n').length, title: '' }
    const blocks = timeline.blocks(now)
    const index = kind === 'section' ? headingAt(blocks, line) : kind === 'block' ? blockAt(blocks, line) : -1
    let scope = index < 0 ? whole : scopeOf(blocks, index)
    let history = timeline.history(now, scope)
    // Sin versiones reconocibles de esa parte: la nota entera, en vez de adivinar.
    if (!history.stops.length && history.lost) {
      scope = whole
      history = timeline.history(now, scope)
    }
    if (!history.stops.length) {
      propsRef.current.onNotify(
        scope.kind === 'note' ? t('Esta nota no tiene versiones anteriores.') : t('Esta parte no cambió desde que se escribió.')
      )
      return
    }
    setRewind({ text: now, scope, history })
  }
  const openRewindRef = useRef(openRewind)
  openRewindRef.current = openRewind

  /** Vuelve la parte elegida a `stop`; antes guarda una versión de lo actual. */
  const applyRewind = async (stop: RewindStop): Promise<void> => {
    if (!rewind) return
    const { text: before, scope } = rewind
    const path = pane.active
    try {
      await propsRef.current.onBeforeRewind()
    } catch (e) {
      propsRef.current.onNotify(e instanceof Error ? e.message : t('No se pudo guardar la versión actual; no se cambió nada.'))
      return
    }
    if (propsRef.current.pane.active !== path || textRef.current !== before) {
      setRewind(null)
      propsRef.current.onNotify(t('La nota cambió mientras la mirabas. Probá de nuevo.'))
      return
    }
    const after = replaceScope(before, scope, stop.text)
    applyText(after)
    setRewind(null)
    setUndo({
      after,
      message: t('{name}: se volvió a la versión del {date}.', { name: scopeName(scope), date: stopDate(stop.timestamp) }),
      run: () => applyText(before)
    })
  }

  /** Vuelve a poner algo borrado en el lugar donde estaba. No pisa nada. */
  const bringBack = (gone: Gone): void => {
    const before = textRef.current
    const after = insertAfter(before, parseBlocks(before), gone.after, gone.text)
    applyText(after)
    setUndo({ after, message: t('Volvió lo que estaba acá el {date}.', { date: stopDate(gone.timestamp) }), run: () => applyText(before) })
  }

  // ── Dos versiones de la misma nota ─────────────────────────────────────────

  const failed = (e: unknown, fallback: string): void => propsRef.current.onNotify(e instanceof Error ? e.message : fallback)

  /** Abre la nota y la copia de la nube en dos, sólo donde no coinciden. */
  const openConflict = async (): Promise<void> => {
    const path = pane.active
    const copy = cloudCopy
    if (!path || !copy) return
    try {
      await flush()
      const [raw, origin] = await Promise.all([window.geode.vault.readNote(copy), window.geode.git.cloudOrigin(path, copy)])
      if (propsRef.current.pane.active !== path || draftingRef.current) return
      const before = textRef.current
      const pieces = merge3(origin.base === null ? null : normalizeEol(origin.base), before, normalizeEol(raw), 'ask')
      const finish = async (after: string): Promise<void> => {
        try {
          await propsRef.current.onBeforeRewind()
          if (propsRef.current.pane.active !== path || textRef.current !== before) {
            setMerge(null)
            propsRef.current.onNotify(t('La nota cambió mientras la mirabas. Probá de nuevo.'))
            return
          }
          applyText(after)
          await flush()
          await propsRef.current.onRemoveCopy(copy)
          setMerge(null)
          setUndo({
            after,
            message: t('Quedó una sola nota. Lo que no elegiste sigue en el historial.'),
            run: () => {
              applyText(before)
              window.geode.vault.createNoteAt(copy, raw).catch((e) => failed(e, t('No se pudo deshacer')))
            }
          })
        } catch (e) {
          failed(e, t('No se pudo guardar la versión actual; no se cambió nada.'))
        }
      }
      if (!pieces.some((p) => p.kind === 'choice')) return await finish(before)
      const when = (ts: number | null): string | null => (ts === null ? null : stopDate(ts))
      setMerge({
        text: before,
        pieces,
        mine: { name: t('En esta nota'), when: when(origin.mine) },
        theirs: { name: t('En la nube'), when: when(origin.theirs) },
        hint: t('Lo que no elijas sigue en el historial.'),
        onDone: finish
      })
    } catch (e) {
      failed(e, t('No se pudo leer la versión de la nube'))
    }
  }

  // ── Borrador ───────────────────────────────────────────────────────────────

  /** Pone un texto en el editor como si se abriera la nota. */
  const load = (next: string): void => {
    setContent(next)
    setEpoch((e) => e + 1)
  }

  /** Pasa el panel al borrador de la nota (lo empieza si no hay) o de vuelta a la nota. */
  const showDraft = async (on: boolean): Promise<void> => {
    const path = pane.active
    if (!path || !isNote || on === !!draftingRef.current) return
    const here = (): boolean => propsRef.current.pane.active === path && propsRef.current.previewOid == null
    try {
      await flush()
      if (on) {
        const saved = (await window.geode.vault.getDraft(path)) ?? { base: textRef.current, text: textRef.current }
        if (!here()) return
        draftingRef.current = { path, base: saved.base }
        setDraft(saved)
        setDrafting(true)
        setUndo(null)
        load(saved.text)
        return
      }
      const base = draftingRef.current?.base ?? ''
      const left = textRef.current
      if (left === base) await window.geode.vault.setDraft(path, null) // no llegó a cambiar nada
      const note = await window.geode.vault.readNote(path)
      if (!here()) return
      leaveDraft(path, note, left === base ? null : { base, text: left })
    } catch (e) {
      failed(e, t('No se pudo abrir el borrador'))
    }
  }
  const showDraftRef = useRef(showDraft)
  showDraftRef.current = showDraft

  const leaveDraft = (path: string, note: string, left: NoteDraft | null): void => {
    draftingRef.current = null
    setDrafting(false)
    setDraft(left)
    load(note)
    propsRef.current.onNoteOpen(pane.id, path, note)
  }

  const discardDraft = async (): Promise<void> => {
    const path = pane.active
    const editing = draftingRef.current
    if (!path || !editing) return
    const left = { base: editing.base, text: textRef.current }
    try {
      await flush()
      const saved = await window.geode.vault.discardDraft(path)
      const note = await window.geode.vault.readNote(path)
      if (propsRef.current.pane.active !== path) return
      leaveDraft(path, note, null)
      if (!saved) return
      setUndo({
        after: normalizeEol(note),
        message: t('Borrador descartado. Quedó en el historial de la nota.'),
        run: () => {
          setUndo(null)
          window.geode.vault.setDraft(path, left).then(() => showDraftRef.current(true), (e) => failed(e, t('No se pudo deshacer')))
        }
      })
    } catch (e) {
      failed(e, t('No se pudo descartar el borrador'))
    }
  }

  /** Lleva el borrador a la nota. Si la nota cambió mientras tanto, se juntan. */
  const passDraft = async (): Promise<void> => {
    const path = pane.active
    const editing = draftingRef.current
    if (!path || !editing) return
    const left = { base: editing.base, text: textRef.current }
    const finish = async (after: string, before: string): Promise<void> => {
      try {
        await propsRef.current.onBeforeRewind()
        if (propsRef.current.pane.active !== path || textRef.current !== left.text || (await window.geode.vault.readNote(path)) !== before) {
          setMerge(null)
          propsRef.current.onNotify(t('La nota cambió mientras la mirabas. Probá de nuevo.'))
          return
        }
        const next = before.includes('\r\n') ? after.replace(/\n/g, '\r\n') : after
        await window.geode.vault.writeNote(path, next)
        await window.geode.vault.setDraft(path, null)
        setMerge(null)
        leaveDraft(path, next, null)
        propsRef.current.onNoteChange(pane.id, path, next)
        propsRef.current.onSaved(pane.id)
        setUndo({
          after,
          message: t('El borrador pasó a la nota.'),
          run: () => {
            applyText(normalizeEol(before))
            window.geode.vault.setDraft(path, left).then(() => setDraft(left), (e) => failed(e, t('No se pudo deshacer')))
          }
        })
      } catch (e) {
        failed(e, t('No se pudo pasar el borrador a la nota'))
      }
    }
    try {
      await flush()
      const before = await window.geode.vault.readNote(path)
      const pieces = merge3(left.base, normalizeEol(before), left.text, 'take')
      if (!pieces.some((p) => p.kind === 'choice')) return await finish(resolve(pieces, []), before)
      setMerge({
        text: left.text,
        pieces,
        mine: { name: t('En la nota'), when: null },
        theirs: { name: t('En el borrador'), when: null },
        hint: t('La nota también cambió mientras probabas.'),
        onDone: (text) => finish(text, before)
      })
    } catch (e) {
      failed(e, t('No se pudo pasar el borrador a la nota'))
    }
  }

  // El mismo borrador abierto en dos paneles: lo último que se escribió vale en los dos.
  useEffect(() => {
    const onDraft = (e: Event): void => {
      const { from, path, text: next } = (e as CustomEvent<{ from: string; path: string; text: string }>).detail
      if (from === pane.id || draftingRef.current?.path !== path) return
      pendingRef.current = null
      setContent(next)
      editorRef.current?.syncDoc(next)
    }
    window.addEventListener(DRAFT_EVENT, onDraft)
    return () => window.removeEventListener(DRAFT_EVENT, onDraft)
  }, [pane.id])

  /** Reemplaza la nota por `next` como una edición propia (se guarda y admite Ctrl+Z). */
  const applyText = (next: string): void => {
    if (!editorRef.current) {
      handleChange(content.includes('\r\n') ? next.replace(/\n/g, '\r\n') : next)
      return
    }
    applyWholeText(next, 'input.rewind')
  }

  // Si la nota, el modo o el texto cambian por debajo, la comparación ya no vale.
  useEffect(() => {
    setRewind(null)
    setMerge(null)
    setUndo(null)
  }, [pane.active, props.previewOid])
  useEffect(() => {
    setRewind(null)
    setMerge(null)
  }, [preview])
  useEffect(() => {
    setRewind((r) => (r && r.text !== text ? null : r))
    setMerge((m) => (m && m.text !== text ? null : m))
    setUndo((u) => (u && u.after !== text ? null : u))
  }, [text])
  const wasRewinding = useRef(false)
  useEffect(() => {
    if (wasRewinding.current && !comparing) editorRef.current?.focus()
    wasRewinding.current = comparing
  }, [comparing])

  /** Lee otra nota para `![[nota]]` (del pasado si se está viajando en el tiempo). */
  const loadNote = useCallback((path: string): Promise<string> => {
    const oid = propsRef.current.previewOid
    if (!oid) return window.geode.vault.readNote(path)
    return window.geode.git.readNoteAt(oid, path).then((text) => {
      if (text === null) throw new Error(t('La nota no existía en ese momento'))
      return text
    })
  }, [])

  /**
   * Reemplaza el texto de la nota por `next` tocando sólo el tramo que cambió:
   * cursor, scroll y Ctrl+Z se conservan.
   */
  const applyWholeText = (next: string, userEvent = 'input.properties'): void => {
    editorRef.current?.run((view) => {
      const cur = view.state.doc.toString()
      if (cur === next) return true
      const max = Math.min(cur.length, next.length)
      let start = 0
      while (start < max && cur[start] === next[start]) start++
      let end = 0
      while (end < max - start && cur[cur.length - 1 - end] === next[next.length - 1 - end]) end++
      view.dispatch({
        changes: { from: start, to: cur.length - end, insert: next.slice(start, next.length - end) },
        // Volver atrás se deshace solo, sin arrastrar lo tipeado antes.
        annotations: userEvent === 'input.rewind' ? isolateHistory.of('full') : undefined,
        userEvent
      })
      return true
    })
  }

  /** Guarda imágenes pegadas/soltadas como adjuntos y arma su Markdown. */
  const pasteFiles = async (files: File[]): Promise<string | null> => {
    const notePath = propsRef.current.pane.active
    if (!notePath || propsRef.current.previewOid != null) return null
    const parts: string[] = []
    for (const file of files) {
      try {
        const bytes = new Uint8Array(await file.arrayBuffer())
        const rel = await window.geode.vault.saveAttachment(file.name || 'image.png', bytes, notePath)
        const alt = displayName(rel).replace(/\.[^.]+$/, '')
        // En bóvedas de Obsidian se respeta su estilo de enlace (por defecto `![[x]]`).
        parts.push(
          propsRef.current.useWikilinks
            ? `![[${displayName(rel)}]]`
            : `![${alt}](${relativeFrom(notePath, rel)})`
        )
      } catch (e) {
        propsRef.current.onNotify(e instanceof Error ? e.message : t('No se pudo guardar la imagen'))
      }
    }
    return parts.length ? parts.join('\n') : null
  }

  // ── Drag & drop de tabs ────────────────────────────────────────────────────

  const onTabDragStart = (e: DragEvent, path: string): void => {
    dragPayload = { srcPaneId: pane.id, path }
    e.dataTransfer.effectAllowed = 'move'
    e.dataTransfer.setData('text/plain', path)
  }

  const onTabBarDragOver = (e: DragEvent): void => {
    if (!dragPayload) return
    e.preventDefault()
    // Índice de inserción según la posición del mouse sobre las tabs.
    const strip = e.currentTarget as HTMLElement
    const tabsEls = Array.from(strip.querySelectorAll<HTMLElement>('.tab'))
    let idx = tabsEls.length
    for (let i = 0; i < tabsEls.length; i++) {
      const r = tabsEls[i].getBoundingClientRect()
      if (e.clientX < r.left + r.width / 2) {
        idx = i
        break
      }
    }
    setDragOverTab(idx)
  }

  const onTabBarDrop = (e: DragEvent): void => {
    e.preventDefault()
    const drag = dragPayload
    dragPayload = null
    const idx = dragOverTab
    setDragOverTab(null)
    if (!drag) return
    if (drag.srcPaneId === pane.id) {
      propsRef.current.onReorderTab(pane.id, drag.path, idx ?? pane.tabs.length)
    } else {
      // Mover la tab a este panel (equivale a soltar en el centro).
      propsRef.current.onDropTab(drag, pane.id, 'center')
    }
  }

  // ── Zonas de drop sobre el cuerpo del editor (split por borde) ──────────────

  const computeZone = (e: DragEvent): DropZone => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const x = (e.clientX - r.left) / r.width
    const y = (e.clientY - r.top) / r.height
    const edge = 0.22
    const dl = x, dr = 1 - x, dt = y, db = 1 - y
    const min = Math.min(dl, dr, dt, db)
    if (min > edge) return 'center'
    if (min === dl) return 'left'
    if (min === dr) return 'right'
    if (min === dt) return 'top'
    return 'bottom'
  }

  const onBodyDragOver = (e: DragEvent): void => {
    if (!dragPayload) return
    e.preventDefault()
    setDropZone(computeZone(e))
  }

  const onBodyDrop = (e: DragEvent): void => {
    e.preventDefault()
    const drag = dragPayload
    dragPayload = null
    const zone = dropZone
    setDropZone(null)
    if (!drag || !zone) return
    propsRef.current.onDropTab(drag, pane.id, zone)
  }

  return (
    <div
      className={`epane${isActive ? ' active' : ''}`}
      onMouseDown={() => props.onFocusPane(pane.id)}
    >
      <div
        className="epane-tabbar"
        onDragOver={onTabBarDragOver}
        onDragLeave={() => setDragOverTab(null)}
        onDrop={onTabBarDrop}
      >
        {pane.tabs.map((path, i) => (
          <div
            key={path}
            className={`tab${path === pane.active ? ' active' : ''}${path === pane.preview ? ' preview' : ''}${path === pane.active && ghost ? ' ghost' : ''}${dragOverTab === i ? ' drop-before' : ''}`}
            title={isSpecialPath(path) ? tabName(path) : path}
            draggable
            onDragStart={(e) => onTabDragStart(e, path)}
            onDragEnd={() => {
              dragPayload = null
              setDragOverTab(null)
            }}
            onClick={() => props.onSelectTab(pane.id, path)}
            onDoubleClick={() => props.onPinTab(pane.id, path)}
            onAuxClick={(e) => {
              if (e.button === 1) {
                e.preventDefault()
                props.onCloseTab(pane.id, path)
              }
            }}
          >
            <span className="tab-label">{tabName(path)}</span>
            <button
              className="tab-close icon-btn"
              title={t('Cerrar')}
              onClick={(e) => {
                e.stopPropagation()
                props.onCloseTab(pane.id, path)
              }}
            >
              <X size={13} />
            </button>
          </div>
        ))}
        {dragOverTab === pane.tabs.length && <span className="tab-drop-end" />}
        <div className="epane-tabbar-actions">
          {isNote && (draft ? (
            <div className="draft-switch" role="group" aria-label={t('Qué se está editando')}>
              <button aria-pressed={!drafting} onClick={() => void showDraft(false)}>{t('Nota')}</button>
              <button aria-pressed={drafting} onClick={() => void showDraft(true)}>{t('Borrador')}</button>
            </div>
          ) : (
            <button
              className="icon-btn"
              title={t('Probar cambios en un borrador, sin tocar la nota')}
              aria-label={t('Empezar un borrador')}
              onClick={() => void showDraft(true)}
            >
              <FilePen size={14} />
            </button>
          ))}
          {canRewind && (
            <button
              className={`icon-btn${rewind ? ' active' : ''}`}
              title={t('Volver atrás esta nota')}
              aria-label={t('Volver atrás esta nota')}
              aria-pressed={!!rewind}
              onClick={() => (rewind ? setRewind(null) : void openRewind('note', 0))}
            >
              <History size={14} />
            </button>
          )}
          {pane.active && !special && !inboxItem && !isImagePath(pane.active) && (
            <button
              className={`icon-btn${preview ? ' active' : ''}`}
              title={preview ? t('Editar') : t('Vista previa')}
              onClick={() => setPreview((p) => !p)}
            >
              {preview ? <PenLine size={14} /> : <Eye size={14} />}
            </button>
          )}
          {pane.active && !inboxItem && isNotePath(pane.active) && !preview && (
            <button
              className="icon-btn"
              title={t('Vista previa al lado (se actualiza mientras escribís)')}
              aria-label={t('Vista previa al lado')}
              onClick={() => props.onPreviewBeside(pane.id)}
            >
              <Columns2 size={14} />
            </button>
          )}
          <button
            className="icon-btn"
            title={
              pane.active
                ? t('Dividir a la derecha ({key})', { key: labelOf('splitRight', shortcutBindings) })
                : t('Abrí una nota para dividir el panel')
            }
            disabled={!pane.active}
            onClick={() => props.onSplit(pane.id, 'row')}
          >
            <SplitSquareHorizontal size={14} />
          </button>
          {props.cornerAction}
        </div>
      </div>

      {showToolbar && pane.active && !inboxItem && !ghost && !preview && !comparing && !special && !isAttachmentPath(pane.active) && props.previewOid == null && (
        <FormatToolbar
          getEditor={() => editorRef.current}
          onAddProperty={() => setAddPropNonce((n) => n + 1)}
          onEditTable={setEditingTable}
          onPickImages={(files) => {
            void pasteFiles(files).then((md) => {
              if (md) editorRef.current?.insertAtCursor(md)
            })
          }}
        />
      )}

      {editingTable && (
        <TableEditor
          table={editingTable.table}
          onClose={() => {
            setEditingTable(null)
            editorRef.current?.focus()
          }}
          onSave={(table) => {
            const { from, to } = editingTable
            setEditingTable(null)
            editorRef.current?.run((view) => {
              writeTable(view, from, to, table, -1, 0)
              view.focus()
              return true
            })
          }}
        />
      )}

      {isNote && !drafting && !merge && cloudCopy && (
        <div className="pane-notice" role="status">
          <GitCompareArrows size={14} />
          <span>{t('Esta nota también cambió en la nube, en el mismo lugar.')}</span>
          <button className="primary" onClick={() => void openConflict()}>{t('Elegir qué queda')}</button>
        </div>
      )}
      {isNote && original && props.files.includes(original) && (
        <div className="pane-notice" role="status">
          <GitCompareArrows size={14} />
          <span>{t('Es la versión de la nube de «{name}».', { name: displayName(original) })}</span>
          <button onClick={() => pane.active && props.onOpenLink(original, pane.active)}>{t('Abrir la nota y elegir')}</button>
        </div>
      )}

      <div
        className="epane-body"
        onDragOver={onBodyDragOver}
        onDragLeave={() => setDropZone(null)}
        onDrop={onBodyDrop}
      >
        {/* El editor sigue montado (conserva Ctrl+Z) pero inerte mientras se compara. */}
        <div className="epane-content" inert={comparing}>
        {pane.active ? (
          ghost ? (
            <div className="placeholder ghost-note">
              <FileQuestion size={32} />
              <p className="ghost-note-title">{t('Esta nota no existía todavía')}</p>
              <p className="ghost-note-body">
                {t('En el momento que estás viendo, «{name}» aún no había sido creada.', { name: tabName(pane.active) })}
              </p>
            </div>
          ) : special ? (
            props.renderSpecial(pane.active, pane.id)
          ) : inbox && inboxItem ? (
            <InboxView key={`${inbox.state.root}|${inboxItem.path}`} item={inboxItem} host={inbox}>
              <MarkdownPreview
                source={content}
                notePath={pane.active}
                files={props.files}
                previewOid={null}
                onOpenLink={(target) => pane.active && props.onOpenLink(target, pane.active)}
                onOpenTag={props.onOpenTag}
                loadNote={loadNote}
              />
            </InboxView>
          ) : isImagePath(pane.active) ? (
            <ImageView path={pane.active} previewOid={props.previewOid ?? null} />
          ) : isAttachmentPath(pane.active) ? (
            <AttachmentView path={pane.active} previewOid={props.previewOid ?? null} onNotify={props.onNotify} />
          ) : preview ? (
            <MarkdownPreview
              source={content}
              notePath={pane.active}
              files={props.files}
              previewOid={props.previewOid ?? null}
              onOpenLink={(target) => pane.active && props.onOpenLink(target, pane.active)}
              onOpenTag={props.onOpenTag}
              loadNote={loadNote}
              markLines={canRewind}
              onToggleTask={
                props.previewOid != null
                  ? undefined
                  : (line) => {
                      const next = toggleTask(content, line)
                      if (next !== null) handleChange(next)
                    }
              }
            />
          ) : (
            <div className="editor-stack">
            {props.previewOid == null && (
              <PropertiesPanel
                content={content}
                showRaw={showRawYaml}
                onToggleRaw={() => setShowRawYaml((v) => !v)}
                addNonce={addPropNonce}
                onOpenTag={props.onOpenTag}
                onChange={(next) => applyWholeText(next)}
              />
            )}
            <CodeMirrorEditor
              ref={editorRef}
              reloadKey={`${pane.id}#${epoch}`}
              initialDoc={content}
              onChange={handleChange}
              onRequestAi={() => props.onRequestAi(pane.id)}
              extraExtensions={extraExtensions}
              readOnly={props.previewOid != null}
              linkEnv={{
                files: () => propsRef.current.files,
                open: (target) => {
                  const from = propsRef.current.pane.active
                  if (from) propsRef.current.onOpenLink(target, from)
                },
                openTag: (tag) => propsRef.current.onOpenTag(tag),
                create: (target) => {
                  const from = propsRef.current.pane.active
                  if (from) propsRef.current.onCreateLinkedNote(target, from)
                }
              }}
              onPasteFiles={pasteFiles}
              draftBase={drafting ? (draft?.base ?? null) : null}
              hideFrontmatter={!showRawYaml}
              onRewind={canRewind ? (kind, line) => void openRewind(kind, line) : undefined}
            />
            </div>
          )
        ) : (
          <div className="placeholder">{t('Panel vacío. Arrastrá una nota o cerralo.')}</div>
        )}
        </div>
        {canRewind && !comparing && (
          <RewindHandle
            key={pane.active}
            text={text}
            getView={editorView}
            loadTimeline={loadTimeline}
            onOpen={(scope) => void openRewind(scope.kind, scope.start)}
            onBringBack={bringBack}
          />
        )}
        {rewind && (
          <RewindView
            key={rewind.scope.kind}
            target={rewind}
            onApply={applyRewind}
            onWhole={() => void openRewind('note', 0)}
            onClose={() => setRewind(null)}
          />
        )}
        {merge && (
          <MergeView
            pieces={merge.pieces}
            mine={merge.mine}
            theirs={merge.theirs}
            hint={merge.hint}
            onDone={merge.onDone}
            onClose={() => setMerge(null)}
          />
        )}
        {dropZone && dropZone !== 'center' && <div className={`drop-hint ${dropZone}`} />}
        {dropZone === 'center' && <div className="drop-hint center" />}
      </div>
      {drafting && draft && !comparing && (
        <DraftBar base={draft.base} text={text} onDiscard={() => void discardDraft()} onPass={() => void passDraft()} />
      )}
      {undo && !comparing && <RewindUndo message={undo.message} onUndo={undo.run} onClose={() => setUndo(null)} />}
    </div>
  )
}

/** Pie del borrador: cuánto cambió y qué hacer con eso. */
function DraftBar({ base, text, onDiscard, onPass }: { base: string; text: string; onDiscard: () => void; onPass: () => void }): JSX.Element {
  const n = useMemo(() => draftChanges(base, text).length, [base, text])
  return (
    <div className="rw-undo draft-bar">
      <FilePen size={14} />
      <span aria-live="polite">
        {n === 0
          ? t('Escribí lo que quieras probar: la nota no se toca.')
          : n === 1
            ? t('1 cambio. La nota sigue como estaba.')
            : t('{n} cambios. La nota sigue como estaba.', { n })}
      </span>
      <button onClick={onDiscard}>{t('Descartar borrador')}</button>
      <button className="primary" disabled={text === base} onClick={onPass}>{t('Pasar a la nota')}</button>
    </div>
  )
}

/** Visor de una imagen de la bóveda (con fallback si no existe en esa versión). */
function ImageView({ path, previewOid }: { path: string; previewOid: string | null }): JSX.Element {
  const [broken, setBroken] = useState(false)
  useEffect(() => setBroken(false), [path, previewOid])
  if (broken) {
    return (
      <div className="placeholder ghost-note">
        <ImageOff size={32} />
        <p className="ghost-note-title">{t('No se pudo mostrar la imagen')}</p>
        <p className="ghost-note-body">{t('«{name}» no existe en este momento o no es una imagen válida.', { name: displayName(path) })}</p>
      </div>
    )
  }
  return (
    <div className="image-view">
      <img src={vaultFileUrl(path, previewOid)} alt={displayName(path)} onError={() => setBroken(true)} />
    </div>
  )
}

/** Visor de otros adjuntos: PDF embebido, audio/video con reproductor, o abrir afuera. */
function AttachmentView({
  path,
  previewOid,
  onNotify
}: {
  path: string
  previewOid: string | null
  onNotify: (m: string) => void
}): JSX.Element {
  const ext = extOf(path)
  const url = vaultFileUrl(path, previewOid)
  const openOutside = (): void => {
    window.geode.vault.openExternal(path).catch((e) => onNotify(e instanceof Error ? e.message : t('No se pudo abrir')))
  }
  return (
    <div className="attachment-view">
      {ext === 'pdf' ? (
        <iframe className="attachment-pdf" src={url} title={displayName(path)} />
      ) : ['mp3', 'wav', 'm4a', 'ogg', 'flac'].includes(ext) ? (
        <audio controls src={url} />
      ) : ['mp4', 'webm', 'mov'].includes(ext) ? (
        <video controls src={url} className="attachment-video" />
      ) : (
        <div className="placeholder ghost-note">
          <FileIcon size={32} />
          <p className="ghost-note-title">{displayName(path)}</p>
        </div>
      )}
      <button className="attachment-open" onClick={openOutside}>
        <ExternalLink size={14} /> {t('Abrir con la aplicación del sistema')}
      </button>
    </div>
  )
}

import { useEffect, useRef, useState } from 'react'
import type { JSX } from 'react'
import { Bot, Check, History, Loader2, Pencil, Plus, Search, Send, Square, Trash2, TriangleAlert, X } from 'lucide-react'
import type { AgentExchange, AgentSessionInfo, AgentStep, AgentTurn } from '@shared/ipc'
import { t } from '@shared/i18n'
import { friendlyAiError } from './ai/friendlyError'
import { MarkdownPreview } from './MarkdownPreview'
import { relativeDate } from './time/labels'

export interface AgentPanelProps {
  open: boolean
  /** Cambia para re-enfocar el campo (al reabrir con el atajo). */
  focusNonce: number
  /** Pregunta para dejar escrita en el campo (viene de Ajustes → Ayuda). */
  seed: string
  /** La IA está activada y configurada. */
  ready: boolean
  /** Hay motor elegido, pero la IA está apagada. */
  off: boolean
  onTurnOn: () => void
  /** Durante el viaje en el tiempo no se usa: el agente trabaja en el presente. */
  disabled: boolean
  /** Nota abierta ("esta nota"). */
  activeNote: string | null
  files: string[]
  /** Guarda lo tipeado antes de que el agente lea el disco. */
  onBeforeAsk: () => Promise<void>
  /** Terminó un pedido (con o sin éxito). */
  onDone: () => void
  onOpenLink: (target: string) => void
  onOpenTag: (tag: string) => void
  onOpenSettings: () => void
  onClose: () => void
}

const DEFAULT_WIDTH = 340

/** `note`: el motivo de la falla, que solo se conoce en el momento. */
type Exchange = AgentExchange & { note?: string }

/** La fecha adelante ordena los archivos; el azar evita choques entre computadoras. */
function newSessionId(): string {
  return `${new Date().toISOString().slice(0, 19).replace(/[T:]/g, '-')}-${crypto.randomUUID().slice(0, 8)}`
}

/** Paso del agente en lenguaje humano. */
function stepLabel({ tool, target }: AgentStep): string {
  switch (tool) {
    case 'search_notes':
      return t('Buscó «{target}»', { target })
    case 'read_note':
      return t('Leyó «{target}»', { target })
    case 'write_note':
      return t('Escribió «{target}»', { target })
    case 'edit_note':
      return t('Editó «{target}»', { target })
    case 'append_note':
      return t('Agregó texto a «{target}»', { target })
    case 'move_note':
      return t('Movió a «{target}»', { target })
    case 'archive_note':
      return t('Archivó «{target}»', { target })
    case 'note_history':
    case 'read_note_version':
      return t('Miró versiones de «{target}»', { target })
    case 'search_sessions':
      return t('Buscó «{target}» en conversaciones anteriores', { target })
    case 'read_session':
      return t('Releyó la conversación «{target}»', { target })
    case 'backlinks':
      return t('Miró los enlaces a «{target}»', { target })
    default:
      return t('Recorrió el cuaderno')
  }
}

/**
 * Agente sobre las notas (Ctrl+Shift+A): un chat que busca, responde citando las
 * notas y las modifica si se lo piden. Cada cambio queda como una versión en la
 * línea de tiempo. Las conversaciones se guardan en el cuaderno (.geode/sesiones):
 * al abrirlo sigue la última, y el historial permite volver a cualquiera.
 */
export function AgentPanel(props: AgentPanelProps): JSX.Element {
  const { open, focusNonce, ready, disabled, activeNote, files } = props
  const [log, setLog] = useState<Exchange[]>([])
  const [sessionId, setSessionId] = useState(newSessionId)
  /** Historial a la vista (null = se ve la conversación). */
  const [sessions, setSessions] = useState<AgentSessionInfo[] | null>(null)
  const [deleted, setDeleted] = useState<AgentSessionInfo | null>(null)
  const [sessionError, setSessionError] = useState<string | null>(null)
  /** Ya se eligió o empezó una conversación: la última no tiene que pisarla. */
  const chosenRef = useRef(false)
  const [input, setInput] = useState('')
  const [busy, setBusy] = useState(false)
  /** Ancho del panel (px), redimensionable y persistido. */
  const [width, setWidth] = useState(() => {
    const saved = Number(localStorage.getItem('geode.agentWidth'))
    return saved >= 260 && saved <= 800 ? saved : DEFAULT_WIDTH
  })
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const endRef = useRef<HTMLDivElement>(null)

  useEffect(() => {
    if (open) inputRef.current?.focus()
  }, [open, focusNonce])

  useEffect(() => {
    if (!props.seed) return
    setSessions(null) // con el historial a la vista, el campo no se ve
    setInput(props.seed)
  }, [props.seed, focusNonce])

  useEffect(() => localStorage.setItem('geode.agentWidth', String(width)), [width])

  useEffect(() => {
    endRef.current?.scrollIntoView({ block: 'end' })
  }, [log])

  const patchLast = (fn: (x: Exchange) => Exchange): void =>
    setLog((prev) => prev.map((x, i) => (i === prev.length - 1 ? fn(x) : x)))

  useEffect(() => {
    const off = window.geode.ai.onAgentStep((step) => patchLast((x) => ({ ...x, steps: [...x.steps, step] })))
    return () => {
      off()
      void window.geode.ai.cancelAgent() // cambio de cuaderno: no seguir trabajando en el anterior
    }
  }, [])

  const openSession = async (id: string, stillWanted = (): boolean => true): Promise<void> => {
    const { exchanges } = await window.geode.ai.readSession(id)
    if (!stillWanted()) return
    setSessionId(id)
    setLog(exchanges)
    setSessions(null)
  }

  // Al abrir el cuaderno, sigue la última conversación.
  useEffect(() => {
    let mounted = true
    const free = (): boolean => mounted && !chosenRef.current
    window.geode.ai
      .listSessions()
      .then(([last]) => (last && free() ? openSession(last.id, free) : undefined))
      .catch((e) => console.warn('[agente] no se pudo abrir la última conversación', e))
    return () => {
      mounted = false
    }
  }, [])

  const startNew = (): void => {
    chosenRef.current = true
    setSessionId(newSessionId())
    setLog([])
    setSessions(null)
    setInput('')
    inputRef.current?.focus()
  }

  /** Corre una acción del historial y vuelve a leer la lista. */
  const inHistory = async (action?: () => Promise<void>): Promise<void> => {
    setSessionError(null)
    try {
      await action?.()
      setSessions(await window.geode.ai.listSessions())
    } catch (e) {
      setSessionError(friendlyAiError(e, t('No se pudo abrir el historial')))
      setSessions((cur) => cur ?? [])
    }
  }

  const pick = async (id: string): Promise<void> => {
    chosenRef.current = true
    setSessionError(null)
    try {
      await openSession(id)
    } catch (e) {
      setSessionError(friendlyAiError(e, t('No se pudo leer esa conversación')))
    }
  }

  const remove = (s: AgentSessionInfo): Promise<void> =>
    inHistory(async () => {
      await window.geode.ai.deleteSession(s.id)
      setDeleted(s)
      if (s.id === sessionId) {
        chosenRef.current = true
        setSessionId(newSessionId())
        setLog([])
      }
    })

  const ask = async (text: string): Promise<void> => {
    const question = text.trim()
    if (!question || busy || disabled) return
    const history = log.flatMap((x): AgentTurn[] =>
      x.answer === null ? [] : [{ role: 'user', text: x.question }, { role: 'assistant', text: x.answer }]
    )
    chosenRef.current = true
    setBusy(true)
    setInput('')
    setLog((prev) => [...prev, { question, steps: [], answer: null, failed: false }])
    try {
      await props.onBeforeAsk()
      const answer = await window.geode.ai.askAgent([...history, { role: 'user', text: question }], activeNote, sessionId)
      patchLast((x) => ({ ...x, answer }))
    } catch (e) {
      const note = friendlyAiError(e, t('El agente no pudo responder.'))
      patchLast((x) => ({ ...x, note, failed: true }))
      setInput((cur) => cur || question) // para reintentar sin volver a escribir
    } finally {
      setBusy(false)
      props.onDone()
    }
  }

  const examples = [
    t('¿Qué tengo pendiente esta semana?'),
    t('Resumime esta nota en tres puntos'),
    t('Juntá mis notas sobre un tema en una nueva'),
    t('¿Cómo recupero algo que borré?')
  ]

  return (
    <aside className="agent-panel" style={{ width }} hidden={!open} aria-label={t('Agente')}>
      {/* La captura del puntero mantiene el arrastre aunque pase sobre un iframe de plugin. */}
      <div
        className="agent-resizer"
        role="separator"
        aria-orientation="vertical"
        title={t('Arrastrar para redimensionar')}
        onPointerDown={(e) => {
          if (e.button !== 0) return
          e.preventDefault()
          e.currentTarget.setPointerCapture(e.pointerId)
        }}
        onPointerMove={(e) => {
          if (!e.currentTarget.hasPointerCapture(e.pointerId)) return
          const right = e.currentTarget.parentElement!.getBoundingClientRect().right
          setWidth(Math.min(800, window.innerWidth / 2, Math.max(260, right - e.clientX)))
        }}
        onDoubleClick={() => setWidth(DEFAULT_WIDTH)}
      />
      <header className="plugin-panel-head">
        <span className="plugin-panel-title">
          <Bot size={14} /> {t('Agente')}
        </span>
        <span className="agent-head-actions">
          <button
            className="icon-btn"
            title={t('Nueva conversación')}
            aria-label={t('Nueva conversación')}
            disabled={busy || (log.length === 0 && !sessions)}
            onClick={startNew}
          >
            <Plus size={14} />
          </button>
          <button
            className="icon-btn"
            title={t('Conversaciones anteriores')}
            aria-label={t('Conversaciones anteriores')}
            aria-pressed={!!sessions}
            disabled={busy}
            onClick={() => {
              setDeleted(null)
              if (sessions) setSessions(null)
              else void inHistory()
            }}
          >
            <History size={14} />
          </button>
          <button className="icon-btn" title={t('Cerrar panel')} aria-label={t('Cerrar panel')} onClick={props.onClose}>
            <X size={14} />
          </button>
        </span>
      </header>

      {sessions ? (
        <div className="agent-log">
          {sessionError && <p className="modal-error" role="alert">{sessionError}</p>}
          {deleted && (
            <p className="agent-note" role="status">
              {t('Conversación eliminada.')}
              <button onClick={() => void inHistory(async () => { await window.geode.ai.restoreSession(deleted.id); setDeleted(null) })}>
                {t('Deshacer')}
              </button>
            </p>
          )}
          {sessions.length === 0 && <p className="agent-note">{t('Todavía no hay conversaciones guardadas.')}</p>}
          <ul className="agent-sessions">
            {sessions.map((s) => (
              <li key={s.id} className={s.id === sessionId ? 'active' : ''}>
                <button className="agent-session" title={s.title} onClick={() => void pick(s.id)}>
                  <span>{s.title}</span>
                  <small>{relativeDate(s.updated)}</small>
                </button>
                <button
                  className="icon-btn"
                  title={t('Eliminar conversación')}
                  aria-label={t('Eliminar la conversación «{title}»', { title: s.title })}
                  onClick={() => void remove(s)}
                >
                  <Trash2 size={13} />
                </button>
              </li>
            ))}
          </ul>
        </div>
      ) : !ready ? (
        <div className="agent-empty">
          <p>{props.off ? t('La IA está apagada.') : t('Para usar el agente, elegí un motor de IA.')}</p>
          <button className="primary" onClick={props.off ? props.onTurnOn : props.onOpenSettings}>
            {props.off ? t('Activar la IA') : t('Configurar la IA')}
          </button>
        </div>
      ) : (
        <>
          <div className="agent-log" aria-live="polite">
            {log.length === 0 && (
              <div className="agent-empty">
                <p>{t('Preguntá por algo que escribiste, pedí un cambio en tus notas o preguntá cómo usar Geode.')}</p>
                <p>{t('Cada cambio queda en la línea de tiempo: siempre podés volver atrás.')}</p>
                {examples.map((ex) => (
                  <button key={ex} disabled={disabled} onClick={() => { setInput(ex); inputRef.current?.focus() }}>
                    {ex}
                  </button>
                ))}
              </div>
            )}
            {log.map((x, i) => (
              <section key={i} className="agent-exchange">
                <p className="agent-question">{x.question}</p>
                {x.steps.length > 0 && (
                  <ul className="agent-steps">
                    {x.steps.map((s, j) => (
                      <li key={j} className={s.write && s.ok ? 'write' : ''}>
                        {!s.ok ? <TriangleAlert size={12} /> : s.write ? <Pencil size={12} /> : s.tool === 'search_notes' ? <Search size={12} /> : <Check size={12} />}
                        <span>{s.ok ? stepLabel(s) : t('No se pudo: {step}', { step: stepLabel(s) })}</span>
                      </li>
                    ))}
                  </ul>
                )}
                {x.answer !== null && (
                  <MarkdownPreview source={x.answer} files={files} onOpenLink={props.onOpenLink} onOpenTag={props.onOpenTag} />
                )}
                {busy && i === log.length - 1 ? (
                  <p className="agent-note"><Loader2 size={13} className="spin" /> {t('Trabajando…')}</p>
                ) : x.answer === null && (
                  <p className={x.failed ? 'modal-error' : 'agent-note'}>
                    {x.failed ? (x.note ?? t('El agente no pudo responder.')) : t('Detenido.')}
                  </p>
                )}
              </section>
            ))}
            <div ref={endRef} />
          </div>

          <div className="agent-input">
            <textarea
              ref={inputRef}
              className="text-input"
              rows={3}
              value={input}
              disabled={disabled}
              aria-label={t('Preguntarle al agente')}
              placeholder={disabled ? t('Volvé al presente para usar el agente') : t('Preguntá o pedí un cambio…')}
              onChange={(e) => setInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault()
                  void ask(input)
                }
              }}
            />
            {busy ? (
              <button title={t('Detener')} aria-label={t('Detener')} onClick={() => void window.geode.ai.cancelAgent()}>
                <Square size={14} />
              </button>
            ) : (
              <button
                className="primary"
                title={t('Enviar (Enter)')}
                aria-label={t('Enviar (Enter)')}
                disabled={disabled || !input.trim()}
                onClick={() => void ask(input)}
              >
                <Send size={14} />
              </button>
            )}
          </div>
        </>
      )}
    </aside>
  )
}

import { useEffect, useRef, useState } from 'react'
import type { JSX } from 'react'
import { Bot, Check, Loader2, Pencil, RotateCcw, Search, Send, Square, TriangleAlert, X } from 'lucide-react'
import type { AgentStep, AgentTurn } from '@shared/ipc'
import { t } from '@shared/i18n'
import { friendlyAiError } from './ai/friendlyError'
import { MarkdownPreview } from './MarkdownPreview'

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

/** Un pedido y lo que pasó con él. */
interface Exchange {
  question: string
  steps: AgentStep[]
  /** null mientras trabaja, si falló o si se detuvo. */
  answer: string | null
  note?: string
  failed?: boolean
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
    case 'backlinks':
      return t('Miró los enlaces a «{target}»', { target })
    default:
      return t('Recorrió el cuaderno')
  }
}

/**
 * Agente sobre las notas (Ctrl+Shift+A): un chat que busca, responde citando las
 * notas y las modifica si se lo piden. Cada cambio queda como una versión en la
 * línea de tiempo. Queda montado al cerrarse para no perder la conversación.
 */
export function AgentPanel(props: AgentPanelProps): JSX.Element {
  const { open, focusNonce, ready, disabled, activeNote, files } = props
  const [log, setLog] = useState<Exchange[]>([])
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
    if (props.seed) setInput(props.seed)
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

  const ask = async (text: string): Promise<void> => {
    const question = text.trim()
    if (!question || busy || disabled) return
    const history = log.flatMap((x): AgentTurn[] =>
      x.answer === null ? [] : [{ role: 'user', text: x.question }, { role: 'assistant', text: x.answer }]
    )
    setBusy(true)
    setInput('')
    setLog((prev) => [...prev, { question, steps: [], answer: null }])
    try {
      await props.onBeforeAsk()
      const answer = await window.geode.ai.askAgent([...history, { role: 'user', text: question }], activeNote)
      patchLast((x) => (answer === null ? { ...x, note: t('Detenido.') } : { ...x, answer }))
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
            disabled={busy || log.length === 0}
            onClick={() => setLog([])}
          >
            <RotateCcw size={14} />
          </button>
          <button className="icon-btn" title={t('Cerrar panel')} aria-label={t('Cerrar panel')} onClick={props.onClose}>
            <X size={14} />
          </button>
        </span>
      </header>

      {!ready ? (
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
                {x.note && <p className={x.failed ? 'modal-error' : 'agent-note'}>{x.note}</p>}
                {busy && i === log.length - 1 && (
                  <p className="agent-note"><Loader2 size={13} className="spin" /> {t('Trabajando…')}</p>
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

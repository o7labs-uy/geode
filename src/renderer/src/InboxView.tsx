import { useCallback, useEffect, useRef, useState } from 'react'
import type { Dispatch, JSX, ReactNode, RefObject, SetStateAction } from 'react'
import { AlertTriangle, FileText, Loader2, NotebookPen } from 'lucide-react'
import type { InboxDraft, InboxItem, InboxMode, InboxMove, InboxProposal, InboxState, InboxTopicKind } from '@shared/ipc'
import { inboxNoteTitle } from '@shared/inbox'
import { intlLocale, t } from '@shared/i18n'
import { friendlyAiError } from './ai/friendlyError'

/** Lo que la vista de la bandeja necesita de la app. */
export interface InboxHost {
  state: InboxState
  /** Todas las carpetas del cuaderno, para elegir adónde va un archivo. */
  folders: string[]
  aiReady: boolean
  /** Con los ajustes abiertos no se llama a la IA: cada proyecto que se marca sería otra llamada. */
  paused: boolean
  /** Crea las notas (sin temas, solo guarda el original) o mueve el archivo, y abre el resultado. */
  apply: (file: string, version: string, action: InboxProposal | InboxMove) => Promise<void>
  openSettings: (section: 'inbox' | 'ai') => void
  /** Se usó la IA: refrescar el gasto. */
  onAiUsed: () => void
}

export interface InboxViewProps {
  item: InboxItem
  host: InboxHost
  /** El original, solo lectura. */
  children: ReactNode
}

/** Lo que el usuario ya acomodó, por contenido: cambiar de pestaña y volver no lo pierde. */
const edited = new Map<string, InboxDraft>()
/** Lo que eligió en cada archivo: cómo tratarlo y a qué carpeta va. */
const chosen = new Map<string, { mode?: InboxMode; folder?: string }>()

function kindLabel(kind: InboxTopicKind): string {
  if (kind === 'todo') return t('Para hacer')
  return kind === 'done' ? t('Se hizo') : t('Se dijo')
}

function arrivedLabel(ms: number): string {
  const d = new Date(ms)
  const time = d.toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })
  if (d.toDateString() === new Date().toDateString()) return t('Bandeja, llegó hoy a las {time}', { time })
  return t('Bandeja, llegó el {date} a las {time}', { date: d.toLocaleDateString(intlLocale(), { day: 'numeric', month: 'long' }), time })
}

/** Lo que se le pregunta a la IA cuando el usuario ya eligió cómo tratar el archivo, una vez por lista de proyectos. */
interface Asked<T> {
  value: T | null
  setValue: Dispatch<SetStateAction<T | null>>
  reading: boolean
  error: string | null
  setError: (error: string | null) => void
  read: () => Promise<void>
  /** Hay IA y proyectos: se puede preguntar. */
  canAsk: boolean
  alive: RefObject<boolean>
}

function useAsk<T>(host: InboxHost, load: () => Promise<T>, initial: T | null): Asked<T> {
  const [value, setValue] = useState<T | null>(initial)
  const [error, setError] = useState<string | null>(null)
  const [reading, setReading] = useState(false)
  const alive = useRef(true)
  const latest = useRef({ host, load })
  latest.current = { host, load }

  const read = useCallback(async (): Promise<void> => {
    setReading(true)
    setError(null)
    setValue(null)
    try {
      const next = await latest.current.load()
      if (alive.current) setValue(next)
    } catch (e) {
      if (alive.current) setError(friendlyAiError(e, t('No se pudo leer el archivo.')))
    } finally {
      if (alive.current) setReading(false)
      latest.current.host.onAiUsed()
    }
  }, [])

  // Los proyectos entran en la pregunta: si se eligieron otros en Ajustes, se hace de nuevo.
  const { projects } = host.state.config
  const canAsk = host.aiReady && projects.length > 0
  const projectsKey = JSON.stringify(projects)
  const askedFor = useRef(initial ? projectsKey : null)
  useEffect(() => {
    alive.current = true
    if (canAsk && !host.paused && askedFor.current !== projectsKey) {
      askedFor.current = projectsKey
      void read()
    }
    return () => {
      alive.current = false
    }
  }, [canAsk, host.paused, projectsKey, read])

  return { value, setValue, reading, error, setError, read, canAsk, alive }
}

/**
 * Un archivo de la bandeja. El usuario decide cómo tratarlo: entero, a una
 * carpeta, o como una transcripción que se separa en notas. No se escribe nada
 * hasta confirmar, y no se llama a la IA hasta que elige. Se monta de nuevo por archivo (`key`).
 */
export function InboxView({ item, host, children }: InboxViewProps): JSX.Element {
  const key = `${host.state.root}|${item.path}`
  const [mode, setMode] = useState(() => chosen.get(key)?.mode)
  const [showSource, setShowSource] = useState(false)
  const pick = (next: InboxMode): void => {
    chosen.set(key, { ...chosen.get(key), mode: next })
    setMode(next)
    setShowSource(false)
  }
  return (
    <div className="inbox-view">
      <div className="inbox-bar">
        <span className="inbox-arrived">{arrivedLabel(item.arrived)}</span>
        {mode === 'transcript' && (
          <button className="link-btn" aria-pressed={showSource} onClick={() => setShowSource((v) => !v)}>
            {showSource ? <NotebookPen size={14} /> : <FileText size={14} />}
            {showSource ? t('Volver a las notas') : t('Ver el archivo')}
          </button>
        )}
        <div className="inbox-modes" role="group" aria-label={t('Tratar como')}>
          {!mode && <span>{t('Tratar como')}</span>}
          <button aria-pressed={mode === 'file'} title={t('Va entero a una carpeta')} onClick={() => pick('file')}>
            {t('Archivo')}
          </button>
          <button aria-pressed={mode === 'transcript'} title={t('Se separa en una nota por proyecto')} onClick={() => pick('transcript')}>
            {t('Transcripción')}
          </button>
        </div>
      </div>
      {mode !== 'transcript' ? (
        <>
          {mode === 'file' && <FileActions item={item} host={host} />}
          {children}
        </>
      ) : (
        <>
          {showSource && children}
          <div className="inbox-scroll" hidden={showSource}>
            <TranscriptNotes item={item} host={host} />
          </div>
        </>
      )}
    </div>
  )
}

/** Valor del selector para la raíz del cuaderno ('' es "sin elegir"). */
const ROOT = '/'

/** El archivo entero: a qué carpeta va. La IA sugiere un proyecto; decide el usuario. */
function FileActions({ item, host }: Omit<InboxViewProps, 'children'>): JSX.Element {
  const { config, root } = host.state
  const key = `${root}|${item.path}`
  const { value: found, reading, error, setError, read, canAsk, alive } = useAsk(host, () => window.geode.inbox.suggest(item.path), null)
  const [picked, setPicked] = useState(() => chosen.get(key)?.folder)
  const [saving, setSaving] = useState(false)

  const projects = config.projects.map((p) => p.path)
  const others = host.folders.filter((f) => !projects.includes(f) && f !== config.inbox && !f.startsWith(`${config.inbox}/`))
  const wanted = picked ?? found?.project ?? ''
  const folder = [ROOT, ...projects, ...others].includes(wanted) ? wanted : ''

  const move = async (): Promise<void> => {
    setSaving(true)
    setError(null)
    try {
      // Se mueve tal como esté: que haya cambiado desde la sugerencia no pierde nada.
      await host.apply(item.path, item.version, { folder: folder === ROOT ? '' : folder })
      chosen.delete(key)
    } catch (e) {
      if (alive.current) setError(friendlyAiError(e, t('No se pudo guardar. El archivo sigue en la bandeja.')))
    } finally {
      if (alive.current) setSaving(false)
    }
  }

  return (
    <form
      className="inbox-move"
      onSubmit={(e) => {
        e.preventDefault()
        void move()
      }}
    >
      <label htmlFor="inbox-move-to">{t('Mover a')}</label>
      <select
        id="inbox-move-to"
        value={folder}
        disabled={saving}
        onChange={(e) => {
          chosen.set(key, { ...chosen.get(key), folder: e.target.value })
          setPicked(e.target.value)
        }}
      >
        <option value="" disabled>{t('Elegí una carpeta')}</option>
        {projects.length > 0 && (
          <optgroup label={t('Proyectos')}>
            {projects.map((f) => <option key={f} value={f}>{f}</option>)}
          </optgroup>
        )}
        <optgroup label={t('Otras carpetas')}>
          {others.map((f) => <option key={f} value={f}>{f}</option>)}
          <option value={ROOT}>{t('Sin carpeta')}</option>
        </optgroup>
      </select>
      <button type="submit" className="primary" disabled={saving || folder === ''}>{t('Mover')}</button>
      <span className="hint" role="status">
        {reading ? (
          <>
            <Loader2 size={14} className="spin" /> {t('Buscando a qué proyecto va…')}
          </>
        ) : found && picked === undefined ? (
          found.project === null ? t('No está claro a qué proyecto va: elegí vos.') : t('Sugerido por la IA')
        ) : null}
      </span>
      {!canAsk && (
        <button type="button" className="link-btn" onClick={() => host.openSettings(host.aiReady ? 'inbox' : 'ai')}>
          {host.aiReady ? t('Elegí tus proyectos para que Geode sugiera uno') : t('Activá la IA para que Geode sugiera uno')}
        </button>
      )}
      {error && (
        <p className="modal-error" role="alert">
          <AlertTriangle size={14} /> {error}
          {!found && !reading && canAsk && (
            <button type="button" className="link-btn" onClick={() => void read()}>{t('Probar de nuevo')}</button>
          )}
        </p>
      )}
    </form>
  )
}

/** Una transcripción: qué nota se va a crear en cada proyecto y adónde va cada tema. */
function TranscriptNotes({ item, host }: Omit<InboxViewProps, 'children'>): JSX.Element {
  const { config, root } = host.state
  const { aiReady } = host
  const projectsKey = JSON.stringify(config.projects)
  const editKey = (version: string): string => `${root}|${item.path}|${version}|${projectsKey}`
  const { value: draft, setValue: setDraft, reading, error, setError, read, canAsk: canPropose, alive } = useAsk<InboxDraft>(
    host,
    () => window.geode.inbox.propose(item.path),
    edited.get(editKey(item.version)) ?? null
  )
  const [saving, setSaving] = useState(false)
  const rows = useRef<HTMLDivElement>(null)
  /** Tema recién cambiado de proyecto: su fila se muda de sección y el foco va con ella. */
  const refocus = useRef<number | null>(null)

  useEffect(() => {
    if (refocus.current === null) return
    rows.current?.querySelector<HTMLSelectElement>(`[data-topic="${refocus.current}"]`)?.focus()
    refocus.current = null
  }, [draft])

  const save = async (proposal: InboxProposal): Promise<void> => {
    setSaving(true)
    setError(null)
    try {
      // Sin propuesta no hay nada que comparar: vale el archivo tal como está ahora.
      await host.apply(item.path, draft?.version ?? item.version, proposal)
      if (draft) edited.delete(editKey(draft.version))
    } catch (e) {
      if (alive.current) setError(friendlyAiError(e, t('No se pudo guardar. El archivo sigue en la bandeja.')))
    } finally {
      if (alive.current) setSaving(false)
    }
  }

  const move = (index: number, project: string | null): void => {
    if (!draft) return
    const topics = draft.proposal.topics.map((x, i) => (i === index ? { ...x, project } : x))
    const next = { ...draft, proposal: { ...draft.proposal, topics } }
    refocus.current = index
    edited.set(editKey(draft.version), next)
    setDraft(next)
  }

  const proposal = draft?.proposal
  const topics = (proposal?.topics ?? []).map((topic, index) => ({ topic, index }))
  const used = [...new Set(topics.flatMap(({ topic }) => topic.project ?? []))]
  const undecided = topics.filter(({ topic }) => topic.project === null)
  const stale = !!draft && draft.version !== item.version

  const row = ({ topic, index }: (typeof topics)[number]): JSX.Element => (
    <div className="inbox-topic" key={index}>
      <span className="inbox-kind">{kindLabel(topic.kind)}</span>
      <span className="inbox-text">
        {topic.text}
        {topic.who && <span className="inbox-who"> ({topic.who})</span>}
      </span>
      <select
        data-topic={index}
        className={topic.project === null ? 'undecided' : undefined}
        aria-label={t('Proyecto de «{text}»', { text: topic.text })}
        value={topic.project ?? ''}
        disabled={saving}
        onChange={(e) => move(index, e.target.value || null)}
      >
        {config.projects.map((p) => (
          <option key={p.path} value={p.path}>{p.path}</option>
        ))}
        <option value="">{t('Sin decidir')}</option>
      </select>
    </div>
  )

  return (
    <div className="inbox-body" ref={rows}>
      {!aiReady && (
        <div className="inbox-notice">
          <h1>{t('Falta activar la IA')}</h1>
          <p>{t('Geode la usa para proponer qué va en cada proyecto. Podés guardar la transcripción igual.')}</p>
          <button onClick={() => host.openSettings('ai')}>{t('Abrir ajustes de IA')}</button>
        </div>
      )}
      {aiReady && config.projects.length === 0 && (
        <div className="inbox-notice">
          <h1>{t('Elegí tus proyectos')}</h1>
          <p>{t('Marcá qué carpetas son proyectos y Geode propone una nota para cada uno.')}</p>
          <button onClick={() => host.openSettings('inbox')}>{t('Elegir proyectos')}</button>
        </div>
      )}
      {reading && (
        <p className="inbox-reading" role="status">
          <Loader2 size={16} className="spin" /> {t('Leyendo el archivo y separando los temas…')}
        </p>
      )}

      {proposal && (
        <>
          <h1>
            {used.length === 1 ? t('1 nota para crear') : t('{n} notas para crear', { n: used.length })}
          </h1>
          <p className="inbox-lead">
            {topics.length === 0
              ? t('No se encontró ningún tema para anotar.')
              : t('Cada nota enlaza a la transcripción, que se guarda una sola vez en {folder}.', { folder: config.transcripts })}
          </p>
          {used.map((project) => (
            <section className="inbox-group" key={project}>
              <h2>
                <FileText size={14} />
                <span>
                  <span className="inbox-path">
                    {[...project.split('/'), ...config.notesDir.split('/')].filter(Boolean).join(' / ')} /{' '}
                  </span>
                  {draft.date} {inboxNoteTitle(proposal, project)}
                </span>
              </h2>
              {topics.filter(({ topic }) => topic.project === project).map(row)}
            </section>
          ))}
          {undecided.length > 0 && (
            <section className="inbox-group">
              <h2>{t('Sin decidir')}</h2>
              {undecided.map(row)}
            </section>
          )}
        </>
      )}

      {stale && !reading && (
        <p className="modal-warn" role="status">
          <AlertTriangle size={14} /> {t('El archivo cambió desde que se leyó.')}
        </p>
      )}
      {error && (
        <p className="modal-error" role="alert">
          <AlertTriangle size={14} /> {error}
        </p>
      )}

      <div className="inbox-actions">
        {proposal && !stale && (
          <button className="primary" disabled={saving || used.length === 0} onClick={() => void save(proposal)}>
            {used.length === 1 ? t('Crear 1 nota') : t('Crear {n} notas', { n: used.length })}
          </button>
        )}
        {canPropose && !reading && (stale || !proposal) && (
          <button className="primary" disabled={saving} onClick={() => void read()}>
            {stale ? t('Volver a leerlo') : t('Probar de nuevo')}
          </button>
        )}
        {!stale && (
          <button disabled={saving} onClick={() => void save({ topics: [], titles: {} })}>
            {t('Solo guardar la transcripción')}
          </button>
        )}
        {undecided.length > 0 && <span className="hint">{t('Lo que quede sin decidir sigue en la transcripción.')}</span>}
      </div>
    </div>
  )
}

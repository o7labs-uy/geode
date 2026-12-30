import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { AlertTriangle, FileText, Inbox, NotebookPen } from 'lucide-react'
import type { InboxConfig, InboxProject } from '@shared/ipc'
import { t } from '@shared/i18n'
import { friendlyAiError } from './ai/friendlyError'

/** Campo de carpeta: se escribe (o se elige de las que hay) y se confirma con el botón o Enter. */
export function FolderField({ id, label, value, folders, onSave }: {
  id: string
  label: string
  value: string
  folders?: string[]
  onSave: (next: string) => void
}): JSX.Element {
  const [text, setText] = useState(value)
  useEffect(() => setText(value), [value])
  return (
    <form
      className="inbox-field"
      onSubmit={(e) => {
        e.preventDefault()
        if (text.trim() !== value) onSave(text.trim())
      }}
    >
      <label htmlFor={id}>{label}</label>
      <input id={id} className="text-input" list={folders && `${id}-list`} value={text} onChange={(e) => setText(e.target.value)} />
      {folders && (
        <datalist id={`${id}-list`}>
          {folders.map((f) => <option key={f} value={f} />)}
        </datalist>
      )}
      <button type="submit" disabled={text.trim() === value}>{t('Cambiar')}</button>
    </form>
  )
}

/** Ajustes → Bandeja: carpetas, proyectos y modo automático de este cuaderno. */
export function InboxSettings(): JSX.Element {
  const [config, setConfig] = useState<InboxConfig | null | undefined>(undefined)
  const [folders, setFolders] = useState<string[]>([])
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    void (async () => {
      const state = await window.geode.inbox.state()
      if (state) setFolders((await window.geode.vault.tree()).filter((n) => n.isDir).map((n) => n.path))
      setConfig(state?.config ?? null)
    })().catch(() => setConfig(null))
  }, [])

  const save = async (patch: Partial<InboxConfig>): Promise<void> => {
    if (!config) return
    setError(null)
    const before = config
    setConfig({ ...config, ...patch })
    try {
      setConfig((await window.geode.inbox.setConfig({ ...config, ...patch })).config)
    } catch (e) {
      setConfig(before)
      setError(friendlyAiError(e, t('No se pudieron guardar los ajustes de la bandeja')))
    }
  }

  const head = (
    <>
      <h2><Inbox size={18} /> {t('Bandeja')}</h2>
      <p className="modal-sub">{t('Lo que otros programas dejen acá, Geode te ayuda a ordenarlo por proyecto.')}</p>
    </>
  )
  if (!config) {
    return (
      <section className="settings-section">
        {head}
        <p className="hint">{config === null ? t('Abrí un cuaderno para configurar su bandeja.') : t('Cargando…')}</p>
      </section>
    )
  }

  const saveProjects = (projects: InboxProject[]): void => void save({ projects })
  // Las marcadas que ya no están se siguen mostrando, para poder desmarcarlas.
  const rows = [...new Set([...folders, ...config.projects.map((p) => p.path)])]
    .filter((f) => f !== config.inbox && f !== config.transcripts)
    .sort((a, b) => a.localeCompare(b))

  return (
    <section className="settings-section">
      {head}
      <FolderField id="inbox-folder" label={t('Bandeja')} value={config.inbox} folders={folders} onSave={(inbox) => void save({ inbox })} />
      <h3 className="inbox-subhead">{t('Proyectos')}</h3>
      <p className="hint">{t('Marcá qué carpetas son proyectos y de qué se tratan.')}</p>
      {rows.length === 0 && <p className="hint">{t('Este cuaderno no tiene carpetas todavía. Creá una por proyecto.')}</p>}
      {rows.map((path) => {
        const project = config.projects.find((p) => p.path === path)
        return (
          <div className="inbox-field" key={path}>
            <label className={project ? undefined : 'off'}>
              <input
                type="checkbox"
                checked={!!project}
                onChange={(e) =>
                  saveProjects(
                    e.target.checked
                      ? [...config.projects, { path, description: '' }]
                      : config.projects.filter((p) => p.path !== path)
                  )
                }
              />
              <span title={path}>{path}</span>
            </label>
            {project ? (
              <input
                className="text-input"
                aria-label={t('De qué se trata {name}', { name: path })}
                placeholder={t('De qué se trata (opcional)')}
                maxLength={300}
                defaultValue={project.description}
                onBlur={(e) => {
                  const description = e.target.value.trim()
                  if (description !== project.description) {
                    saveProjects(config.projects.map((p) => (p.path === path ? { path, description } : p)))
                  }
                }}
              />
            ) : (
              <span className="hint">{t('No es un proyecto')}</span>
            )}
          </div>
        )
      })}
      <h3 className="inbox-subhead">{t('Transcripciones')}</h3>
      <FolderField
        id="inbox-transcripts"
        label={t('Originales en')}
        value={config.transcripts}
        folders={folders}
        onSave={(transcripts) => void save({ transcripts })}
      />
      <FolderField id="inbox-notes" label={t('Notas en')} value={config.notesDir} onSave={(notesDir) => void save({ notesDir })} />

      <label className="toggle-row">
        <input type="checkbox" checked={config.auto} onChange={(e) => void save({ auto: e.target.checked })} />
        {t('Ordenar sin preguntarme')}
      </label>
      <p className="hint">{t('Lo dudoso espera en la bandeja.')}</p>
      {config.auto && (
        <>
          <div className="theme-choices inbox-choices" role="radiogroup" aria-label={t('Tratar como')}>
            {([
              ['file', t('Archivo'), FileText],
              ['transcript', t('Transcripción'), NotebookPen]
            ] as const).map(([mode, label, Icon]) => (
              <button key={mode} role="radio" aria-checked={config.mode === mode} className={config.mode === mode ? 'active' : ''} onClick={() => void save({ mode })}>
                <Icon size={14} /> {label}
              </button>
            ))}
          </div>
          <p className="hint">
            {config.mode === 'file' ? t('Va entero a una carpeta') : t('Se separa en una nota por proyecto')}
          </p>
        </>
      )}
      {error && <p className="modal-error" role="alert"><AlertTriangle size={14} /> {error}</p>}
    </section>
  )
}

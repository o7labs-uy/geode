import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { AlertTriangle, BookOpen, Download, Pause, Play } from 'lucide-react'
import type { MeaningState } from '@shared/ipc'
import { intlLocale, t } from '@shared/i18n'

/** Estado de la búsqueda por tema, en vivo. */
export function useMeaning(): MeaningState | null {
  const [state, setState] = useState<MeaningState | null>(null)
  useEffect(() => {
    window.geode.meaning.get().then(setState).catch(() => {})
    return window.geode.meaning.onChange(setState)
  }, [])
  return state
}

const percent = (s: MeaningState): number => (s.total ? Math.floor((s.done / s.total) * 100) : 0)
const number = (n: number): string => n.toLocaleString(intlLocale())
const megas = (n: number): string => number(Math.round(n / 1e6))

function label(s: MeaningState): string {
  if (s.phase === 'error') return s.error ?? t('No se pudo preparar la búsqueda por tema.')
  if (s.phase === 'downloading') return t('Descargando, {n} %', { n: percent(s) })
  if (s.paused) return t('Lectura en pausa')
  if (s.phase === 'reading') return t('Leyendo notas, {n} %', { n: percent(s) })
  return t('Lista: ya podés buscar por tema.')
}

function PauseButton({ state }: { state: MeaningState }): JSX.Element {
  return (
    <button onClick={() => void window.geode.meaning.set({ paused: !state.paused })}>
      {state.paused ? <Play size={13} /> : <Pause size={13} />} {state.paused ? t('Seguir') : t('Pausar')}
    </button>
  )
}

/** Aviso chico en la barra de abajo mientras se leen las notas. */
export function MeaningNotice({ onSettings }: { onSettings: () => void }): JSX.Element | null {
  const s = useMeaning()
  if (!s?.enabled || (s.phase !== 'downloading' && s.phase !== 'reading' && s.phase !== 'error')) return null
  const Icon = s.phase === 'error' ? AlertTriangle : s.phase === 'downloading' ? Download : s.paused ? Pause : BookOpen
  return (
    <div className="status-item meaning-notice" tabIndex={0}>
      <Icon size={14} />
      <span>{label(s)}</span>
      <div className="status-pop">
        <div className="pop-title">{t('Buscar por tema')}</div>
        {s.phase !== 'error' && (
          <>
            <progress className="meaning-bar" value={s.done} max={s.total || 1} aria-label={label(s)} />
            <p className="meaning-text">
              {s.phase === 'downloading'
                ? t('{done} de {total} MB, una sola vez.', { done: megas(s.done), total: megas(s.total) })
                : t('{done} de {total} notas.', { done: number(s.done), total: number(s.total) })}{' '}
              {t('Después vas a poder buscar por tema, aunque no recuerdes las palabras. Todo queda en esta computadora.')}
            </p>
          </>
        )}
        <div className="meaning-actions">
          {s.phase === 'reading' && <PauseButton state={s} />}
          <button onClick={onSettings}>{t('Elegir carpetas')}</button>
        </div>
      </div>
    </div>
  )
}

/** Ajustes → General → Buscar por tema. */
export function MeaningSettings(): JSX.Element | null {
  const s = useMeaning()
  const [folders, setFolders] = useState<string[]>([])
  useEffect(() => {
    window.geode.vault.tree().then((tree) => setFolders(tree.filter((n) => n.isDir).map((n) => n.path))).catch(() => {})
  }, [])
  if (!s) return null
  return (
    <>
      <div className="field-label">{t('Buscar por tema')}</div>
      <label className="switch-row">
        <input type="checkbox" className="switch-input" checked={s.enabled} onChange={(e) => void window.geode.meaning.set({ enabled: e.target.checked })} />
        <span className="switch-track" aria-hidden="true" />
        <span className="switch-text">{t('Encontrar notas aunque no recuerdes las palabras')}</span>
      </label>
      <p className="hint">{t('Lee tus notas en esta computadora: nada sale de acá. La primera vez descarga 135 MB.')}</p>
      {s.enabled && (
        <>
          <div className="key-row">
            <span role="status">{label(s)}</span>
            {s.phase === 'reading' && <PauseButton state={s} />}
          </div>
          {folders.length > 0 && (
            <fieldset className="meaning-folders">
              <legend className="hint">{t('Carpetas que lee')}</legend>
              {folders.map((f) => (
                <label key={f} className="tv-check">
                  <input
                    type="checkbox"
                    checked={!s.skip.includes(f)}
                    onChange={(e) => void window.geode.meaning.set({ skip: e.target.checked ? s.skip.filter((x) => x !== f) : [...s.skip, f] })}
                  />
                  {f}
                </label>
              ))}
            </fieldset>
          )}
        </>
      )}
    </>
  )
}

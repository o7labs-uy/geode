import { useEffect, useState } from 'react'
import type { JSX, ReactNode } from 'react'
import { AlertTriangle, Check, Download, KeyRound, Monitor } from 'lucide-react'
import type { AsrEngine, AsrStatus } from '@shared/ipc'
import { t } from '@shared/i18n'

/**
 * Con qué se transcriben los dictados y las llamadas: en esta computadora (con un
 * modelo que se descarga una vez) o con OpenRouter. `openRouter` son sus opciones.
 */
export function TranscriptionSettings({ openRouter }: { openRouter: ReactNode }): JSX.Element | null {
  const [asr, setAsr] = useState<AsrStatus | null>(null)
  const [error, setError] = useState<string | null>(null)
  useEffect(() => {
    void window.geode.asr.status().then(setAsr)
    return window.geode.asr.onChange(setAsr)
  }, [])
  if (!asr) return null

  const run = (action: Promise<AsrStatus>): void => {
    setError(null)
    action.then(setAsr).catch((e) => setError(e instanceof Error ? e.message : String(e)))
  }
  const option = (id: AsrEngine, Icon: typeof Monitor, name: string, desc: string): JSX.Element => (
    <li>
      <button
        type="button"
        role="radio"
        aria-checked={asr.engine === id}
        className={`engine-row${asr.engine === id ? ' sel' : ''}`}
        onClick={() => run(window.geode.asr.setEngine(id))}
      >
        <Icon size={16} className="engine-icon" />
        <span className="engine-text">
          <span className="engine-name">{name}</span>
          <span className="engine-desc">{desc}</span>
        </span>
      </button>
    </li>
  )
  const problem = error ?? asr.error

  return (
    <>
      <ul className="engine-list" role="radiogroup" aria-label={t('Con qué transcribir')}>
        {option('local', Monitor, t('En esta computadora'), t('Gratis, sin cuenta ni clave. El audio no sale de tu equipo.'))}
        {option('openrouter', KeyRound, 'OpenRouter', t('Con tu API key. Pagás por uso. Para computadoras lentas o con poca memoria.'))}
      </ul>
      <div className="engine-panel">
        {asr.engine === 'openrouter' ? (
          openRouter
        ) : (
          <>
            <div className="key-row">
              {asr.state === 'ready' && (
                <>
                  <span className="key-set"><Check size={14} /> {t('Lista para transcribir, también sin internet')}</span>
                  <button onClick={() => run(window.geode.asr.remove())}>{t('Quitar')}</button>
                </>
              )}
              {asr.state === 'missing' && (
                <button className="primary" onClick={() => run(window.geode.asr.download())}>
                  <Download size={14} /> {t('Descargar ({mb} MB)', { mb: asr.megabytes })}
                </button>
              )}
              {(asr.state === 'downloading' || asr.state === 'installing') && (
                <>
                  <progress
                    className="asr-progress"
                    aria-label={t('Descarga de la transcripción')}
                    max={100}
                    value={asr.state === 'downloading' ? asr.percent : undefined}
                  />
                  <span className="hint">{asr.state === 'downloading' ? `${asr.percent} %` : t('Instalando…')}</span>
                  <button onClick={() => run(window.geode.asr.cancel())}>{t('Cancelar')}</button>
                </>
              )}
            </div>
            {problem && <p className="hint" role="alert"><AlertTriangle size={13} /> {problem}</p>}
            <p className="hint">
              {t('Se descarga una sola vez y sirve para dictar y para transcribir llamadas. Mientras se usa ocupa cerca de 1,2 GB de memoria. Modelo Parakeet v3 de NVIDIA, con licencia CC BY 4.0.')}
            </p>
          </>
        )}
      </div>
    </>
  )
}

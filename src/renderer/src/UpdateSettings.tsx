import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { RefreshCw } from 'lucide-react'
import type { UpdateState } from '@shared/ipc'
import { t } from '@shared/i18n'

/** Estado de las actualizaciones, en vivo. */
export function useUpdate(): UpdateState {
  const [state, setState] = useState<UpdateState>({ status: 'idle', version: null })
  useEffect(() => {
    window.geode.updates.get().then(setState).catch(() => {})
    return window.geode.updates.onChange(setState)
  }, [])
  return state
}

function label({ status, version }: UpdateState): string {
  switch (status) {
    case 'unsupported': return t('Esta copia de Geode no se actualiza sola.')
    case 'checking': return t('Buscando actualizaciones…')
    case 'latest': return t('Tenés la última versión.')
    case 'available': return t('Está disponible la versión {version}.', { version: version ?? '' })
    case 'downloading': return t('Descargando la versión {version}…', { version: version ?? '' })
    case 'ready': return t('La versión {version} está lista para instalarse.', { version: version ?? '' })
    case 'error': return t('No se pudo buscar actualizaciones. Revisá tu conexión.')
    default: return t('Geode busca actualizaciones cada pocas horas.')
  }
}

/** Ajustes → General → Actualizaciones. */
export function UpdateSettings(): JSX.Element {
  const update = useUpdate()
  return (
    <>
      <div className="field-label">{t('Actualizaciones')}</div>
      <div className="key-row">
        <span role="status">{label(update)}</span>
        {(update.status === 'latest' || update.status === 'error' || update.status === 'idle') && (
          <button onClick={() => void window.geode.updates.check()}>
            <RefreshCw size={14} /> {t('Buscar ahora')}
          </button>
        )}
      </div>
    </>
  )
}

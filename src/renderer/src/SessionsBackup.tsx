import { useEffect, useState } from 'react'
import type { JSX } from 'react'
import { AlertTriangle } from 'lucide-react'
import { t } from '@shared/i18n'
import { friendlyAiError } from './ai/friendlyError'

/** Ajustes → Respaldo: si las conversaciones de este cuaderno van a GitHub o no. */
export function SessionsBackup(): JSX.Element | null {
  const [on, setOn] = useState<boolean | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    window.geode.ai.getSessionsCloud().then(setOn).catch(() => setOn(null))
  }, [])

  if (on === null) return null

  const change = async (next: boolean): Promise<void> => {
    setError(null)
    setSaving(true)
    setOn(next)
    try {
      await window.geode.ai.setSessionsCloud(next)
    } catch (e) {
      setError(friendlyAiError(e, t('No se pudieron subir las conversaciones')))
      setOn(await window.geode.ai.getSessionsCloud().catch(() => !next))
    } finally {
      setSaving(false)
    }
  }

  return (
    <>
      <label className="toggle-row">
        <input type="checkbox" checked={on} disabled={saving} onChange={(e) => void change(e.target.checked)} />
        {t('Subir a GitHub las conversaciones con el agente')}
      </label>
      <p className="hint">
        {on
          ? t('Van con el respaldo de este cuaderno: quien tenga acceso al repositorio puede leerlas. Si lo apagás, lo que ya se subió sigue en GitHub.')
          : t('Ahora quedan solo en esta computadora, en la carpeta .geode/sesiones de este cuaderno.')}
      </p>
      {error && <p className="modal-error" role="alert"><AlertTriangle size={14} /> {error}</p>}
    </>
  )
}

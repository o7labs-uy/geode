import { useCallback, useEffect, useState } from 'react'
import type { JSX } from 'react'
import { AlertTriangle, Check, FolderOpen, Globe, Loader2, Puzzle, RefreshCw, ShieldAlert } from 'lucide-react'
import type { CatalogPlugin, InstalledPlugin } from '@shared/ipc'
import { grantedTo, type Permission, type PermissionManifest } from '@shared/pluginPermissions'
import { t } from '@shared/i18n'
import { BUILTIN_PLUGINS } from './plugins'
import { tx } from './i18n'

/** Lo que puede hacer, y la aclaración que da tranquilidad. */
function explain(p: Permission): [string, string?] {
  switch (p) {
    case 'notes:read':
      return [t('Lee tus notas')]
    case 'notes:create':
      return [t('Crea notas nuevas'), t('No cambia las que ya existen.')]
    case 'note:active':
      return [t('Lee la nota abierta'), t('No ve el resto del cuaderno.')]
    case 'editor:write':
      return [t('Escribe donde está el cursor'), t('Cada cambio queda en la línea de tiempo.')]
    case 'commands:run':
      return [t('Usa las acciones de Geode, como guardar o crear notas')]
  }
}

function Permissions({ manifest }: { manifest: PermissionManifest }): JSX.Element {
  const granted = grantedTo(manifest)
  return (
    <ul className="ps-perms">
      {granted === null ? (
        <li>
          <ShieldAlert size={13} />
          <span>
            {t('Lee y escribe en todo tu cuaderno')} <small>{t('Es un plugin anterior: no dice qué usa.')}</small>
          </span>
        </li>
      ) : (
        granted
          // «Lee tus notas» ya incluye la abierta.
          .filter((p) => p !== 'note:active' || !granted.includes('notes:read'))
          .map((p) => {
            const [what, note] = explain(p)
            return (
              <li key={p}>
                <Check size={13} />
                <span>{what} {note && <small>{note}</small>}</span>
              </li>
            )
          })
      )}
      <li>
        <Globe size={13} />
        <span>{t('Sin acceso a internet')}</span>
      </li>
    </ul>
  )
}

/** Muestra chica de lo que hace cada plugin del catálogo. */
function Preview({ id }: { id: string }): JSX.Element {
  switch (id) {
    case 'calendario':
      return (
        <div className="pc-cal">
          {Array.from({ length: 28 }, (_, i) => <i key={i} className={i === 16 ? 'on' : [2, 3, 8, 9, 11, 15].includes(i) ? 'dot' : undefined} />)}
        </div>
      )
    case 'meta-diaria':
      return (
        <div className="pc-goal">
          <strong>412</strong>
          <span>{t('de 500 palabras')}</span>
        </div>
      )
    case 'citas':
      return <div className="pc-cite">…<mark>(Eco, 1977)</mark></div>
    default:
      return (
        <div className="pc-bars">
          {[70, 45, 100].map((n) => <progress key={n} max={100} value={n} />)}
        </div>
      )
  }
}

/** Plugins: los que se pueden sumar, los instalados y los que vienen con Geode. */
export function PluginSettings({ onChanged }: { onChanged: () => void }): JSX.Element {
  const [catalog, setCatalog] = useState<CatalogPlugin[]>([])
  const [installed, setInstalled] = useState<InstalledPlugin[]>([])
  // Mapa de habilitados de los integrados (id → on). Ausente = activado.
  const [builtin, setBuiltin] = useState<Record<string, boolean>>({})
  const [picked, setPicked] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  const refresh = useCallback(async () => {
    try {
      setCatalog(await window.geode.plugins.catalog())
      setInstalled(await window.geode.plugins.list())
      setBuiltin(await window.geode.plugins.getEnabled())
    } catch (e) {
      setError(e instanceof Error ? e.message : t('No se pudieron leer los plugins'))
    }
  }, [])
  useEffect(() => void refresh(), [refresh])

  const run = async (action: () => Promise<unknown>, reload = true): Promise<void> => {
    setBusy(true)
    setError(null)
    try {
      await action()
      if (reload) onChanged()
    } catch (e) {
      setError(e instanceof Error ? e.message : t('No se pudo cambiar el plugin'))
    }
    await refresh()
    setBusy(false)
  }

  const chosen = catalog.find((p) => p.manifest.id === picked)
  const versionOf = (id: string): string | undefined => installed.find((p) => p.manifest.id === id)?.manifest.version
  const has = chosen && versionOf(chosen.manifest.id)

  return (
    <section className="settings-section">
      <h2><Puzzle size={18} /> {t('Plugins')}</h2>

      <div className="pc-grid">
        {catalog.map(({ manifest: m }) => (
          <button
            key={m.id}
            className="pc-card"
            aria-expanded={picked === m.id}
            onClick={() => setPicked(picked === m.id ? null : m.id)}
          >
            <div className="pc-shot" aria-hidden><Preview id={m.id} /></div>
            <strong>{t(m.name)}</strong>
            <span>{t(m.description ?? '')}</span>
            {versionOf(m.id) && <em><Check size={12} /> {t('Instalado')}</em>}
          </button>
        ))}
      </div>
      {chosen && (
        <div className="pc-detail" role="region" aria-label={t(chosen.manifest.name)}>
          <h3>{t(chosen.manifest.name)}</h3>
          <p>{has ? t('Este plugin:') : t('Si lo instalás, este plugin:')}</p>
          <Permissions manifest={chosen.manifest} />
          {chosen.update && (
            <button className="primary" disabled={busy} onClick={() => void run(() => window.geode.plugins.install(chosen.manifest.id))}>
              {busy && <Loader2 size={14} className="spin" />} {t('Actualizar')}
            </button>
          )}
          {has ? (
            <button disabled={busy} onClick={() => void run(() => window.geode.plugins.uninstall(chosen.manifest.id))}>
              {t('Quitar')}
            </button>
          ) : (
            <button className="primary" disabled={busy} onClick={() => void run(() => window.geode.plugins.install(chosen.manifest.id))}>
              {busy && <Loader2 size={14} className="spin" />} {t('Instalar')}
            </button>
          )}
        </div>
      )}
      {error && <p className="modal-error" role="alert">{error}</p>}

      <div className="ps-group-head">
        <h3>{t('Instalados')}</h3>
        <div className="ps-actions">
          <button className="icon-btn" title={t('Recargar lista')} aria-label={t('Recargar lista')} onClick={() => void refresh()}>
            <RefreshCw size={14} />
          </button>
          <button onClick={() => void window.geode.plugins.openDir()}>
            <FolderOpen size={14} /> {t('Abrir carpeta')}
          </button>
        </div>
      </div>
      <p className="modal-sub">
        {tx('Para sumar uno hecho por otra persona, copiá su carpeta (con un {file}) en la carpeta de plugins.', { file: <code>plugin.json</code> })}
      </p>
      {installed.length === 0 ? (
        <p className="plugin-empty">{t('No hay plugins instalados todavía.')}</p>
      ) : (
        <ul className="plugin-settings-list">
          {installed.map((p) => (
            <li key={p.dir} className="plugin-settings-row">
              <div className="ps-info">
                <div className="ps-name">
                  {t(p.manifest.name)}
                  <span className="ps-ver">v{p.manifest.version}</span>
                </div>
                {p.manifest.description && <div className="ps-desc">{t(p.manifest.description)}</div>}
                {p.error ? <div className="ps-err"><AlertTriangle size={12} /> {p.error}</div> : <Permissions manifest={p.manifest} />}
              </div>
              {!p.error && (
                <label className="ps-toggle" title={p.enabled ? t('Activado') : t('Desactivado')}>
                  <input
                    type="checkbox"
                    checked={p.enabled}
                    disabled={busy}
                    aria-label={t(p.manifest.name)}
                    onChange={(e) => {
                      const on = e.target.checked
                      void run(() => window.geode.plugins.setEnabled(p.manifest.id, on))
                    }}
                  />
                  {p.enabled ? t('activado') : t('desactivado')}
                </label>
              )}
            </li>
          ))}
        </ul>
      )}

      <div className="ps-group-head">
        <h3>{t('Integrados')}</h3>
      </div>
      <p className="modal-sub">
        {t('Vienen incluidos con Geode y están activos por defecto. Al desactivar uno, el cambio se aplica al reiniciar la app.')}
      </p>
      <ul className="plugin-settings-list">
        {BUILTIN_PLUGINS.map((p) => {
          const on = builtin[p.id] ?? true
          return (
            <li key={p.id} className="plugin-settings-row">
              <div className="ps-info">
                <div className="ps-name">{p.name}</div>
                {p.description && <div className="ps-desc">{p.description}</div>}
              </div>
              <label className="ps-toggle" title={on ? t('Activado') : t('Desactivado')}>
                <input
                  type="checkbox"
                  checked={on}
                  disabled={busy}
                  aria-label={p.name}
                  onChange={(e) => {
                    const next = e.target.checked
                    void run(() => window.geode.plugins.setEnabled(p.id, next), false)
                  }}
                />
                {on ? t('activado') : t('desactivado')}
              </label>
            </li>
          )
        })}
      </ul>

      <p className="hint">
        {tx('Abrí la paleta de comandos con {key} para ver lo que aportan.', { key: <b>Ctrl+P</b> })}
      </p>
    </section>
  )
}

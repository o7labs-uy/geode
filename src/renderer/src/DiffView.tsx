import { useEffect, useMemo, useState } from 'react'
import type { JSX } from 'react'
import { ChevronRight, X, FilePlus2, FilePen, FileMinus2 } from 'lucide-react'
import type { FileDiff } from '@shared/ipc'
import { useEscape } from './useEscape'
import { t } from '@shared/i18n'

interface DiffViewProps {
  /** Versión a mostrar; sin ella, lo que cambió desde la última. */
  oid?: string
  /** Fecha humana de la versión (resuelta por el llamador). */
  date?: string
  /** Nombre humano de la versión (tag o título del mensaje). */
  label?: string
  onClose: () => void
}

/** Visor de cambios por archivo: los de una versión, o los que todavía no tienen una. */
export function DiffView({ oid, date, label, onClose }: DiffViewProps): JSX.Element {
  useEscape(onClose)
  const [diffs, setDiffs] = useState<FileDiff[] | null>(null)
  const [failed, setFailed] = useState(false)

  useEffect(() => {
    let live = true
    const load = oid ? window.geode.git.commitDiff(oid) : window.geode.git.pendingFiles()
    load.then((d) => { if (live) setDiffs(d) }, () => { if (live) setFailed(true) })
    return () => { live = false }
  }, [oid])

  return (
    <div className="modal-overlay" onClick={onClose}>
      <div className="modal diff-modal" onClick={(e) => e.stopPropagation()}>
        <div className="diff-head">
          <h2>{oid ? headLabel(date, label) : t('Cambios desde la última versión')}</h2>
          <button className="icon-btn" title={t('Cerrar')} onClick={onClose}><X size={16} /></button>
        </div>

        {failed ? (
          <p className="modal-sub">{t('No se pudieron leer los cambios.')}</p>
        ) : diffs === null ? (
          <p className="modal-sub">{t('Cargando cambios…')}</p>
        ) : diffs.length === 0 ? (
          <p className="modal-sub">{oid ? t('Es la versión actual (o no difiere de ella).') : t('No hay cambios desde la última versión.')}</p>
        ) : (
          <>
            {oid ? (
              <div className="diff-legend">
                <span className="diff-legend-item">
                  <span className="diff-swatch diff-swatch-add" aria-hidden="true" />
                  {t('agregado')}
                </span>
                <span className="diff-legend-item">
                  <span className="diff-swatch diff-swatch-del" aria-hidden="true" />
                  {t('quitado')}
                </span>
              </div>
            ) : <PendingSummary diffs={diffs} />}
            <div className="diff-files">
              {diffs.map((f, i) => (
                <FileDiffBlock key={f.path} file={f} startOpen={!!oid || i === 0} />
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  )
}

/** Cuánto cambió en total: «2 notas · 3 líneas agregadas · 42 quitadas». */
function PendingSummary({ diffs }: { diffs: FileDiff[] }): JSX.Element {
  const lines = useMemo(() => diffs.flatMap((f) => patchLines(f.patch)), [diffs])
  const n = diffs.length
  const added = lines.filter((l) => l.kind === 'add').length
  const removed = lines.filter((l) => l.kind === 'del').length
  const notes = diffs.every((f) => f.path.toLowerCase().endsWith('.md'))
  return (
    <p className="modal-sub diff-summary">
      {notes ? (n === 1 ? t('{n} nota', { n }) : t('{n} notas', { n })) : n === 1 ? t('{n} archivo', { n }) : t('{n} archivos', { n })}
      {' · '}
      <span className="added">{added === 1 ? t('{n} línea agregada', { n: added }) : t('{n} líneas agregadas', { n: added })}</span>
      {' · '}
      <span className="removed">{removed === 1 ? t('{n} quitada', { n: removed }) : t('{n} quitadas', { n: removed })}</span>
    </p>
  )
}

function FileDiffBlock({ file, startOpen }: { file: FileDiff; startOpen: boolean }): JSX.Element {
  const [open, setOpen] = useState(startOpen)
  const lines = useMemo(() => patchLines(file.patch), [file.patch])
  const added = lines.filter((l) => l.kind === 'add').length
  const removed = lines.filter((l) => l.kind === 'del').length
  const Icon = file.status === 'added' ? FilePlus2 : file.status === 'deleted' ? FileMinus2 : FilePen
  return (
    <details className="diff-file" open={open} onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary className={`diff-file-head ${file.status}`}>
        <ChevronRight size={14} className="diff-chev" />
        <Icon size={14} />
        <span className="diff-file-path">{file.path}</span>
        <span className="diff-file-status">{statusLabel(file.status)}</span>
        <span className="line-stat">
          {added > 0 && <span className="added">+{added}</span>}
          {removed > 0 && <span className="removed">−{removed}</span>}
        </span>
      </summary>
      {/* Plegado no se dibuja: un cuaderno recién importado puede traer miles de líneas. */}
      {open && <pre className="diff-body">
        {lines.map((ln, i) => {
          if (ln.kind === 'divider') {
            return <div key={i} className="diff-ln divider" aria-hidden="true" />
          }
          const aria =
            ln.kind === 'add' ? t('agregado: {text}', { text: ln.text }) : ln.kind === 'del' ? t('quitado: {text}', { text: ln.text }) : undefined
          return (
            <div key={i} className={`diff-ln ${ln.kind}`} aria-label={aria}>
              {ln.text || ' '}
            </div>
          )
        })}
      </pre>}
    </details>
  )
}

type LnKind = 'add' | 'del' | 'divider' | 'ctx'

/** Parsea el patch unificado (jsdiff) a líneas clasificadas, salteando el encabezado. */
function patchLines(patch: string): { kind: LnKind; text: string }[] {
  const out: { kind: LnKind; text: string }[] = []
  // El encabezado va hasta el primer `@@`. Después, un `--- ` es una línea quitada que empezaba con `-- `.
  const start = patch.search(/^@@/m)
  const body = start >= 0 ? patch.slice(start) : patch.startsWith('--- ') ? '' : patch
  for (const line of body.split('\n')) {
    if (line.startsWith('\\ No newline')) continue
    // Los encabezados de hunk `@@` no se muestran: se emiten como divisor mudo.
    if (line.startsWith('@@')) out.push({ kind: 'divider', text: '' })
    else if (line.startsWith('+')) out.push({ kind: 'add', text: line.slice(1) })
    else if (line.startsWith('-')) out.push({ kind: 'del', text: line.slice(1) })
    else out.push({ kind: 'ctx', text: line.startsWith(' ') ? line.slice(1) : line })
  }
  // Quita líneas vacías finales del patch.
  while (out.length && out[out.length - 1].text === '' && out[out.length - 1].kind === 'ctx') out.pop()
  return out
}

/**
 * Encabezado humano del visor: `Cambios del {fecha} — {nombre}`. Nunca muestra
 * el hash; si faltan fecha/nombre, cae a una etiqueta humana genérica.
 */
function headLabel(date?: string, label?: string): string {
  if (date && label) return t('Cambios del {date} — {label}', { date, label })
  if (label) return t('Cambios de la versión — {label}', { label })
  if (date) return t('Cambios del {date}', { date })
  return t('Cambios de la versión')
}

function statusLabel(s: FileDiff['status']): string {
  return s === 'added' ? t('agregado') : s === 'deleted' ? t('borrado') : t('modificado')
}

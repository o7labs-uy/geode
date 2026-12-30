import { useMemo, useRef, useState } from 'react'
import type { JSX } from 'react'
import { Check, GitCompareArrows } from 'lucide-react'
import { resolve, type Pick, type Piece } from '@shared/merge3'
import { compareLines } from '@shared/rewind'
import { t } from '@shared/i18n'

/** Nombre y fecha de cada lado. */
export interface Side {
  name: string
  when: string | null
}

/** Dos versiones de la misma nota, abiertas en dos sólo donde no coinciden. */
export function MergeView({
  pieces,
  mine,
  theirs,
  hint,
  onDone,
  onClose
}: {
  pieces: Piece[]
  mine: Side
  theirs: Side
  /** Qué pasa con lo que no se elige. */
  hint: string
  onDone: (text: string) => Promise<void>
  onClose: () => void
}): JSX.Element {
  const total = pieces.filter((p) => p.kind === 'choice').length
  const [picks, setPicks] = useState<(Pick | null)[]>(() => Array<Pick | null>(total).fill(null))
  const [busy, setBusy] = useState(false)
  const docRef = useRef<HTMLDivElement>(null)
  const chosen = picks.filter((p) => p !== null).length

  const choose = (at: number, pick: Pick): void => setPicks(picks.map((p, i) => (i === at ? pick : p)))
  const next = async (): Promise<void> => {
    const pending = picks.indexOf(null)
    if (pending >= 0) {
      const el = docRef.current?.querySelectorAll<HTMLElement>('.mg-choice')[pending]
      el?.scrollIntoView({ block: 'center' })
      el?.querySelector<HTMLElement>('input')?.focus()
      return
    }
    setBusy(true)
    try {
      await onDone(resolve(pieces, picks as Pick[]))
    } finally {
      setBusy(false)
    }
  }

  let n = 0
  return (
    <section
      className="rw-view"
      aria-label={t('Elegir qué queda')}
      onKeyDown={(e) => {
        if (e.key !== 'Escape' || busy) return
        e.preventDefault()
        e.stopPropagation()
        onClose()
      }}
    >
      <div className="rw-doc" ref={docRef} tabIndex={0}>
        {pieces.map((p, i) => {
          if (p.kind === 'text') return <div key={i} className="rw-rest">{p.lines.join('\n')}</div>
          const at = n++
          return <Choice key={i} piece={p} index={at} pick={picks[at]} mine={mine} theirs={theirs} onPick={(pick) => choose(at, pick)} />
        })}
      </div>
      <footer className="rw-bar mg-bar">
        <GitCompareArrows size={14} />
        <span>{hint}</span>
        <span className="mg-count" aria-live="polite">{t('{n} de {total}', { n: chosen, total })}</span>
        <button disabled={busy} onClick={onClose}>{t('Más tarde')}</button>
        <button className="primary" disabled={busy} onClick={() => void next()}>
          {chosen < total ? t('Ir a la que falta') : <><Check size={14} /> {t('Listo')}</>}
        </button>
      </footer>
    </section>
  )
}

function Choice({
  piece,
  index,
  pick,
  mine,
  theirs,
  onPick
}: {
  piece: { mine: string[]; theirs: string[] }
  index: number
  pick: Pick | null
  mine: Side
  theirs: Side
  onPick: (pick: Pick) => void
}): JSX.Element {
  const diff = useMemo(() => compareLines(piece.mine.join('\n'), piece.theirs.join('\n')), [piece])
  const side = (which: 'mine' | 'theirs', who: Side): JSX.Element => {
    const lines = piece[which]
    const own = which === 'mine' ? 'gone' : 'back'
    return (
      <label className={`mg-side${pick === which || pick === 'both' ? ' on' : ''}`}>
        <span className="mg-who">
          <input type="radio" name={`mg-${index}`} checked={pick === which} onChange={() => onPick(which)} />
          <strong>{who.name}</strong>
          {who.when && <span>{who.when}</span>}
        </span>
        <span className="mg-text">
          {lines.join('').trim() ? (
            diff.map((line, i) => {
              const parts = line.filter((p) => p.op === own || (p.op !== 'gone' && p.op !== 'back'))
              return parts.length ? (
                <span key={i} className="mg-line">
                  {parts.map((p, k) => (p.op === own ? <mark key={k}>{p.text}</mark> : <span key={k}>{p.text}</span>))}
                </span>
              ) : null
            })
          ) : (
            <em>{t('Acá no dice nada.')}</em>
          )}
        </span>
      </label>
    )
  }
  return (
    <fieldset className={`mg-choice${pick ? ' done' : ''}`}>
      <legend className="sr-only">{t('Diferencia {n}', { n: index + 1 })}</legend>
      <div className="mg-sides">
        {side('mine', mine)}
        {side('theirs', theirs)}
      </div>
      {piece.mine.length > 0 && piece.theirs.length > 0 && (
        <label className="mg-both">
          <input type="radio" name={`mg-${index}`} checked={pick === 'both'} onChange={() => onPick('both')} />
          {t('Dejar los dos, uno debajo del otro')}
        </label>
      )}
    </fieldset>
  )
}

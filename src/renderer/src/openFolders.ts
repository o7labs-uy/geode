import { useCallback, useEffect, useState } from 'react'

/** Carpetas que contienen a `path`, de afuera hacia adentro. */
export function ancestorsOf(path: string): string[] {
  const parts = path.split('/').slice(0, -1)
  return parts.map((_, i) => parts.slice(0, i + 1).join('/'))
}

/** Las carpetas abiertas después de mover o renombrar `from` a `to`. */
export function renameOpen(open: string[], from: string, to: string): string[] {
  return open.map((p) => (p === from || p.startsWith(`${from}/`) ? to + p.slice(from.length) : p))
}

const keyOf = (root: string): string => `geode.openFolders.${root}`

function read(root: string | null): string[] {
  try {
    const raw = root ? (JSON.parse(localStorage.getItem(keyOf(root)) ?? '[]') as unknown) : []
    return Array.isArray(raw) ? raw.filter((p): p is string => typeof p === 'string') : []
  } catch {
    return [] // ilegible: todas cerradas
  }
}

/**
 * Carpetas abiertas en el explorador, por cuaderno. Se recuerdan entre sesiones;
 * las que nunca se abrieron están cerradas.
 */
export function useOpenFolders(root: string | null): [string[], (fn: (open: string[]) => string[]) => void] {
  const [state, setState] = useState(() => ({ root, open: read(root) }))
  // Otro cuaderno: se cargan las suyas en el mismo render, sin mostrar las del anterior.
  if (state.root !== root) setState({ root, open: read(root) })
  useEffect(() => {
    if (!state.root) return
    try {
      localStorage.setItem(keyOf(state.root), JSON.stringify(state.open))
    } catch {
      // Sin almacenamiento: duran hasta cerrar la app.
    }
  }, [state])
  const update = useCallback(
    (fn: (open: string[]) => string[]) => setState((s) => ({ ...s, open: [...new Set(fn(s.open))] })),
    []
  )
  return [state.open, update]
}

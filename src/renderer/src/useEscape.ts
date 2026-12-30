import { useEffect } from 'react'

/**
 * Cierra un diálogo con Escape. Escucha en la ventana y no en el diálogo: tiene
 * que andar aunque no haya nada enfocado.
 */
export function useEscape(onClose: () => void): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent): void => {
      if (e.key === 'Escape' && !e.defaultPrevented) onClose()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [onClose])
}

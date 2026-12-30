import { expect, it } from 'vitest'
import { ancestorsOf, renameOpen } from '../src/renderer/src/openFolders'

it('para revelar una nota se abren solo las carpetas que la contienen', () => {
  expect(ancestorsOf('a/b/nota.md')).toEqual(['a', 'a/b'])
  expect(ancestorsOf('nota.md')).toEqual([])
})

it('una carpeta abierta sigue abierta al renombrarla o moverla, sin tocar las parecidas', () => {
  expect(renameOpen(['a', 'a/b', 'ab'], 'a', 'x/a')).toEqual(['x/a', 'x/a/b', 'ab'])
})

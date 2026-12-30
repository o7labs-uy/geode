import { describe, expect, it } from 'vitest'
import { allLeaves, keepOnly, makeLeaf, restoreLayout, serializeLayout, splitLeaf, openBeside, renameTab } from '../src/renderer/src/paneTree'

describe('panel vacío', () => {
  it('conserva su identidad al refrescar el árbol', () => {
    const empty = makeLeaf()
    expect(allLeaves(keepOnly(empty, new Set(['a.md'])))[0].id).toBe(empty.id)
    const one = makeLeaf(['a.md'], 'a.md')
    expect(keepOnly(one, new Set())).toEqual({ ...one, tabs: [], active: null })
  })
})

describe('sesión de paneles', () => {
  it('guarda y restaura la disposición con ids nuevos', () => {
    const a = makeLeaf(['a.md', 'b.md'], 'a.md')
    const { tree, newPaneId } = splitLeaf(a, a.id, 'row')
    const saved = JSON.parse(JSON.stringify(serializeLayout(tree, newPaneId, new Set([newPaneId]))))
    const back = restoreLayout(saved, new Set(['a.md', 'b.md']))!
    const leaves = allLeaves(back.panes)
    expect(leaves.map((l) => [l.tabs, l.active])).toEqual([[['a.md', 'b.md'], 'a.md'], [['a.md'], 'a.md']])
    expect(back.activePaneId).toBe(leaves[1].id)
    expect(back.previewIds).toEqual([leaves[1].id])
    expect(leaves.some((l) => l.id === a.id || l.id === newPaneId)).toBe(false)
  })

  it('descarta las notas que ya no existen y poda los paneles vacíos', () => {
    const a = makeLeaf(['a.md'], 'a.md')
    const { tree, newPaneId } = splitLeaf(a, a.id, 'col')
    const saved = serializeLayout(tree, newPaneId, new Set())
    expect(restoreLayout(saved, new Set(['otra.md']))).toBeNull()
  })

  it('ignora datos corruptos', () => {
    for (const bad of [null, 3, {}, { panes: { kind: 'split', dir: 'x', children: [] } }, { panes: { kind: 'leaf', tabs: [1] } }]) {
      expect(restoreLayout(bad, new Set(['a.md']))).toBeNull()
    }
  })

  it('abre al lado sin tocar el panel de origen, y reusa el que ya hay', () => {
    const a = makeLeaf(['mapa'], 'mapa')
    const first = openBeside(a, a.id, 'x.md')
    expect(allLeaves(first.tree).map((l) => l.active)).toEqual(['mapa', 'x.md'])
    const second = openBeside(first.tree, a.id, 'y.md')
    expect(second.paneId).toBe(first.paneId)
    expect(allLeaves(second.tree).map((l) => l.tabs)).toEqual([['mapa'], ['y.md']])
  })

  it('renombra una tab en todos los paneles', () => {
    const a = makeLeaf(['a.md', 'b.md'], 'a.md')
    const { tree } = splitLeaf(a, a.id, 'row')
    expect(allLeaves(renameTab(tree, 'a.md', 'z.md')).map((l) => [l.tabs[0], l.active])).toEqual([['z.md', 'z.md'], ['z.md', 'z.md']])
  })
})

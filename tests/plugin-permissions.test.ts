import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { grantedTo, missingPermission } from '../src/shared/pluginPermissions'

describe('permisos de plugins', () => {
  it('desde la API 3 sólo se puede lo declarado', () => {
    const m = { apiVersion: 3, permissions: ['note:active', 'inventado'] }
    expect(grantedTo(m)).toEqual(['note:active'])
    expect(missingPermission(m, 'activeNote', [])).toBeNull()
    expect(missingPermission(m, 'events.on', ['note:change'])).toBeNull()
    expect(missingPermission(m, 'events.on', ['vault:switch'])).toBe('notes:read')
    expect(missingPermission(m, 'vault.readNote', ['a.md'])).toBe('notes:read')
    expect(missingPermission(m, 'editor.insertAtCursor', ['x'])).toBe('editor:write')
    expect(missingPermission(m, 'notify', ['x'])).toBeNull()
    expect(missingPermission({ apiVersion: 3 }, 'runCommand', ['x'])).toBe('commands:run')
    expect(missingPermission({ apiVersion: 3, permissions: ['notes:read'] }, 'activeNote', [])).toBeNull()
  })

  it('los anteriores siguen andando, con acceso a todo', () => {
    expect(grantedTo({ apiVersion: 2, permissions: [] })).toBeNull()
    expect(missingPermission({}, 'vault.readNote', [])).toBeNull()
  })

  it('Citas lee las referencias de la nota', () => {
    const module = { exports: {} as { referencias: (s: string) => { cita: string }[] } }
    new Function('module', 'document', readFileSync('examples/plugins/citas/main.js', 'utf8'))(module, { documentElement: { lang: 'es' } })
    const note = 'Hola\n\n## Referencias\n- Eco, U. (1977). Cómo se hace una tesis.\n* *Borges* (s. f.)\n\n## Otra\n- no'
    expect(module.exports.referencias(note).map((r) => r.cita)).toEqual(['(Eco, 1977)', '(Borges, s. f.)'])
  })
})

/**
 * Qué puede hacer cada plugin externo. Desde la API 3 se hace cumplir lo que declara el
 * manifiesto; los plugins anteriores no declaraban nada confiable: siguen andando y
 * Ajustes avisa que tienen acceso a todo. Módulo PURO, con tests.
 */
export const PERMISSIONS = ['notes:read', 'notes:create', 'note:active', 'editor:write', 'commands:run'] as const
export type Permission = (typeof PERMISSIONS)[number]

/** Primera versión de la API en la que los permisos se cumplen. */
export const ENFORCED_SINCE = 3

export interface PermissionManifest {
  apiVersion?: number
  permissions?: string[]
}

/** Llamadas que necesitan permiso: alcanza con tener uno de la lista. */
const NEEDS: Record<string, Permission[]> = {
  'vault.readNote': ['notes:read'],
  'vault.tree': ['notes:read'],
  'vault.exists': ['notes:read', 'notes:create'],
  'git.graph': ['notes:read'],
  'vault.createNote': ['notes:create'],
  activeNote: ['note:active', 'notes:read'],
  'editor.getSelection': ['note:active', 'notes:read'],
  'editor.insertAtCursor': ['editor:write'],
  runCommand: ['commands:run']
}
const EVENT_NEEDS: Record<string, Permission[]> = {
  'note:open': ['note:active', 'notes:read'],
  'note:change': ['note:active', 'notes:read'],
  'note:beforeSave': ['note:active', 'notes:read'],
  'note:afterSave': ['note:active', 'notes:read'],
  'vault:switch': ['notes:read']
}

/** Los permisos del plugin, o null si es anterior y puede todo. */
export function grantedTo(m: PermissionManifest): Permission[] | null {
  if ((m.apiVersion ?? 1) < ENFORCED_SINCE) return null
  const declared = Array.isArray(m.permissions) ? m.permissions : []
  return PERMISSIONS.filter((p) => declared.includes(p))
}

/** El permiso que le falta a `m` para hacer esa llamada, o null si puede. */
export function missingPermission(m: PermissionManifest, method: string, args: unknown[]): Permission | null {
  const granted = grantedTo(m)
  const table = method === 'events.on' ? EVENT_NEEDS : NEEDS
  const key = method === 'events.on' ? String(args[0]) : method
  const needs = Object.hasOwn(table, key) ? table[key] : null
  return !granted || !needs || needs.some((p) => granted.includes(p)) ? null : needs[0]
}

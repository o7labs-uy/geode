import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, describe, expect, it } from 'vitest'
import type { AgentStep, AgentTurn } from '../src/shared/ipc'
import { parseToolCalls, runAgent } from '../src/main/services/agent'
import { cliArgs } from '../src/main/services/aiCli'
import { GitService } from '../src/main/services/git'

const block = (calls: unknown): string => `<herramientas>${JSON.stringify(calls)}</herramientas>`

describe('parseToolCalls', () => {
  it('distingue respuesta final, llamadas y bloques rotos', () => {
    expect(parseToolCalls('Está en [[Nota]].')).toBeNull()
    expect(parseToolCalls(`Busco.\n${block([{ tool: 'list_tags' }])}`)).toEqual([{ tool: 'list_tags', args: {} }])
    expect(parseToolCalls('<herramientas>\n```json\n{"tool":"list_notes","args":{}}\n```\n</herramientas>')).toHaveLength(1)
    // Cortado a la mitad: nunca se ejecuta una escritura incompleta.
    expect(parseToolCalls('<herramientas>[{"tool":"write_note","args":{"path":"a","content":"mit')).toBe('invalid')
    expect(parseToolCalls('<herramientas>[]</herramientas>')).toBe('invalid')
  })

  it('tolera la marca de cierre dentro del contenido', () => {
    const calls = [{ tool: 'append_note', args: { path: 'a', text: 'x </herramientas> y' } }]
    expect(parseToolCalls(block(calls))).toEqual(calls)
  })
})

describe('runAgent', () => {
  let dir: string
  const git = new GitService()
  beforeEach(async () => {
    dir = await mkdtemp(join(tmpdir(), 'geode-agent-'))
    await git.ensureRepo(dir)
    await writeFile(join(dir, 'Reunión.md'), 'Decidimos cobrar 20 por mes\n')
    await git.commit(dir, 'inicio')
  })
  afterEach(() => rm(dir, { recursive: true, force: true, maxRetries: 10, retryDelay: 100 }))

  /** Modelo de mentira: devuelve las respuestas en orden y guarda lo que recibió. */
  function run(replies: string[], signal?: AbortSignal) {
    const seen: AgentTurn[][] = []
    const steps: AgentStep[] = []
    const answer = runAgent({
      root: dir,
      turns: [{ role: 'user', text: 'pedido' }],
      activeNote: null,
      signal,
      onStep: (s) => steps.push(s),
      converse: async (_system, turns) => {
        seen.push([...turns])
        return replies[Math.min(seen.length, replies.length) - 1]
      }
    })
    return { answer, seen, steps }
  }

  it('busca, recibe el resultado y responde', async () => {
    const r = run([block([{ tool: 'search_notes', args: { query: 'decid' } }]), 'Son 20 ([[Reunión]]).'])
    expect(await r.answer).toBe('Son 20 ([[Reunión]]).')
    expect(r.seen[1].at(-1)?.text).toContain('Decidimos cobrar 20')
    expect(r.steps).toEqual([{ tool: 'search_notes', target: 'decid', write: false, ok: true }])
  })

  it('lo que escribe queda como versión propia y conserva lo del usuario', async () => {
    await writeFile(join(dir, 'Reunión.md'), 'Decidimos cobrar 20 por mes\nsin guardar\n')
    const r = run([block([{ tool: 'append_note', args: { path: 'Reunión', text: 'Revisar', summary: 'Agrega' } }]), 'Listo.'])
    await r.answer
    expect(await readFile(join(dir, 'Reunión.md'), 'utf8')).toBe('Decidimos cobrar 20 por mes\nsin guardar\n\nRevisar\n')
    const [last, before] = (await git.noteHistory(dir, 'Reunión.md')).reverse()
    expect(last.author).toBe('Geode (IA)')
    expect(await git.readAt(dir, before.oid, 'Reunión.md')).toContain('sin guardar')
  })

  it('los errores vuelven al modelo y no puede salir del cuaderno', async () => {
    const r = run([
      block([{ tool: 'read_note', args: { path: '../fuera' } }, { tool: 'inventada' }]),
      'No pude.'
    ])
    expect(await r.answer).toBe('No pude.')
    expect(r.steps.map((s) => s.ok)).toEqual([false, false])
    expect(r.seen[1].at(-1)?.text).toContain('fuera de la bóveda')
  })

  it('una nota demasiado larga llega cortada y sin versión: no se puede reescribir', async () => {
    await writeFile(join(dir, 'Larga.md'), 'x'.repeat(60_000))
    const r = run([block([{ tool: 'read_note', args: { path: 'Larga' } }]), 'ok'])
    await r.answer
    const text = r.seen[1].at(-1)?.text ?? ''
    expect(text).toContain('cortado')
    expect(text).not.toContain('"version"')
  })

  it('corta los bucles y respeta la cancelación', async () => {
    const loop = run([block([{ tool: 'list_notes' }])])
    expect(await loop.answer).toBe('')
    expect(loop.seen).toHaveLength(15)

    const ctrl = new AbortController()
    ctrl.abort()
    await expect(run(['x'], ctrl.signal).answer).rejects.toThrow()
  })
})

it('Claude Code corre sin herramientas propias cuando lo usa el agente', () => {
  const args = cliArgs('claude', '/tmp/x', null, true)
  expect(args[args.indexOf('--tools') + 1]).toBe('')
  expect(args).toContain('--strict-mcp-config')
})

it('Codex y Gemini también corren sin herramientas propias', () => {
  const codex = cliArgs('codex', '/tmp/x', null, true)
  expect(codex).toEqual(expect.arrayContaining(['--ignore-user-config', 'features.shell_tool=false', 'web_search=disabled']))
  expect(codex.at(-1)).toBe('-')
  const gemini = cliArgs('gemini', '/tmp/x', null, true, '/tmp/p.toml')
  expect(gemini[gemini.indexOf('--policy') + 1]).toBe('/tmp/p.toml')
})

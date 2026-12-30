import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

/**
 * El mismo contrato que `ipcRenderer` de Electron, sobre Tauri: así el puente
 * (`bridge.ts`) y toda la interfaz son los de Geode. Del otro lado, un solo comando
 * (`ipc`, ver src-tauri/src/ipc.rs) reparte por canal.
 */
type Handler = (event: null, payload: never) => void

/** Los binarios viajan en base64: JSON los mandaría número por número. */
function encode(arg: unknown): unknown {
  const bytes = arg instanceof ArrayBuffer ? new Uint8Array(arg) : arg instanceof Uint8Array ? arg : null
  if (!bytes) return arg === undefined ? null : arg
  let bin = ''
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  return btoa(bin)
}

const stops = new Map<Handler, Promise<() => void>>()

export const ipcRenderer = {
  async invoke(channel: string, ...args: unknown[]): Promise<never> {
    try {
      return await invoke<never>('ipc', { channel, args: args.map(encode) })
    } catch (e) {
      throw e instanceof Error ? e : new Error(String(e))
    }
  },
  send(channel: string, ...args: unknown[]): void {
    void this.invoke(channel, ...args).catch((e) => console.warn(`[ipc] ${channel}:`, e))
  },
  on(channel: string, handler: Handler): void {
    stops.set(handler, listen(channel, (e) => handler(null, e.payload as never)))
  },
  removeListener(_channel: string, handler: Handler): void {
    void stops.get(handler)?.then((stop) => stop())
    stops.delete(handler)
  }
}

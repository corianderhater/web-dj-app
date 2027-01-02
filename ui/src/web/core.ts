/** Stands in for `@tauri-apps/api/core` in the web version. Most commands go to the app as
 *  they are; those that open a window of the system are answered by the browser. */
import type { Event } from '../lib/types'
import { host } from './host'
import { reactive } from './reactive.svelte'
import * as sticks from './sticks'
import * as storage from './storage'

export class Channel<T> {
  onmessage: (m: T) => void = () => {}
}

function chooseText(accept: string) {
  return new Promise<{ name: string; text: string } | null>((done, fail) => {
    const input = Object.assign(document.createElement('input'), { type: 'file', accept })
    input.oncancel = () => done(null)
    input.onchange = () => {
      const f = input.files?.[0]
      if (f) f.text().then((text) => done({ name: f.name, text }), fail)
      else done(null)
    }
    input.click()
  })
}

// Each knows its own arguments.
const BY_BROWSER: Record<string, (a: any) => Promise<unknown>> = {
  connect: ({ channel }: { channel: Channel<Event> }) => {
    host.onEvent = (e) => {
      if (e.type === 'recorded') [reactive.recordings, reactive.listing] = [reactive.recordings + 1, true]
      channel.onmessage(e)
    }
    return host.invoke('connect')
  },
  /** The app adds what was opened by itself, so there is no path left to add. */
  pick_folder: async () => (await sticks.choose(), null),
  export_folder: () => sticks.choose('readwrite'),
  export: async (a: Record<string, unknown>) => {
    await sticks.allowWriting(a.root as string)
    return host.invoke('export', a)
  },
  midi_import: async ({ port }: { port: string }) => {
    const file = await chooseText('.xml,.toml')
    return file && host.invoke('midi_import', { port, ...file })
  },
  save_table: async ({ name, format, table }: { name: string; format: string; table: object }) => {
    const path = await host.invoke<string>('save_table', { format, table })
    const file = `${name}.${path.split('.').pop()}`
    await storage.take(path, file)
    return file
  },
}

export function invoke<T>(cmd: string, args: object = {}): Promise<T> {
  const own = BY_BROWSER[cmd]
  return (own ? own(args) : host.invoke(cmd, args)) as Promise<T>
}

/** Controllers through Web MIDI. Mapping and learning are done by the app. */
import { reactive } from './reactive.svelte'

let access: MIDIAccess | null = null
let tell: (m: object) => void = () => {}

export const supported = 'requestMIDIAccess' in navigator

const plugged = <T extends MIDIPort>(ports: ReadonlyMap<string, T>) => [...ports.values()].filter((p) => p.state === 'connected' && p.name)

/** Controllers come back by themselves once the user has allowed them. */
export function start(to: typeof tell) {
  tell = to
  if (!supported) return
  navigator.permissions?.query({ name: 'midi' as PermissionName }).then((p) => { if (p.state === 'granted') void connect() }).catch(() => {})
}

export async function connect() {
  access = await navigator.requestMIDIAccess()
  reactive.midi = true
  const look = () => {
    for (const p of access!.inputs.values()) {
      p.onmidimessage = (e) => { if (e.data && e.data[0]! < 0xf0) tell({ type: 'midi', port: p.name, bytes: [...e.data] }) }
    }
    tell({ type: 'midi_ports', ports: [...new Set(plugged(access!.inputs).map((p) => p.name))] })
  }
  access.onstatechange = look
  look()
}

export function send(port: string, bytes: number[]) {
  if (!access) return
  for (const p of plugged(access.outputs)) if (p.name === port) p.send(bytes)
}

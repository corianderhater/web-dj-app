/** Sound devices. The app decides when to open which; see crates/engine/src/output/web.rs. */
import type { AudioDevice, OutputConfig } from '../lib/types'
import workletUrl from './audio.worklet.ts?worker&url'
import type { AudioSetup } from './shared'

interface App { module: WebAssembly.Module; memory: WebAssembly.Memory; audioThread(tls: number): Promise<[number, number]> }
type Sink = AudioContext & { setSinkId?(id: string): Promise<void> }

let main: AudioContext | null = null
let cue: AudioContext | null = null
let node: AudioWorkletNode | null = null
let phonesOnMain = false
let used: string[] = []
let lost = () => {}
/** More than the app's thread-local storage takes; the audio thread checks. */
const TLS = 1 << 16
const threads = new Map<string, Promise<[number, number]>>()

export const onLost = (f: () => void) => (lost = f)

async function outputs() {
  const all = (await navigator.mediaDevices?.enumerateDevices().catch(() => [])) ?? []
  return all.filter((d) => d.kind === 'audiooutput')
}

/** Browsers name other devices only to pages that may use the microphone. */
export async function askForDevices() {
  const s = await navigator.mediaDevices.getUserMedia({ audio: true })
  for (const t of s.getTracks()) t.stop()
}
export const canChooseDevices = 'setSinkId' in AudioContext.prototype
export const devicesNamed = async () => (await outputs()).some((d) => d.deviceId && d.label)

async function devices(): Promise<AudioDevice[]> {
  const list = canChooseDevices ? await outputs() : []
  const usual = list.find((d) => d.deviceId === 'default')
  const real = list.filter((d) => d.deviceId && d.label && !['default', 'communications'].includes(d.deviceId))
  const rate = main?.sampleRate ?? 48000
  const channels = main?.destination.maxChannelCount ?? 2
  if (!real.length) return [{ id: 'default', name: 'System default', channels, sample_rate: rate, is_default: true }]
  return real.map((d) => {
    const is_default = usual ? d.groupId === usual.groupId : false
    // Only the device in use says how many channels it has.
    const known = used[0] === d.deviceId || (!used[0] && is_default)
    return { id: d.deviceId, name: d.label, channels: known ? channels : 2, sample_rate: rate, is_default }
  })
}

async function context(id: string | null, buffer: number): Promise<AudioContext> {
  const c: Sink = new AudioContext({ latencyHint: buffer <= 128 ? 'interactive' : buffer / 48000 })
  try {
    if (id && id !== 'default') {
      if (!c.setSinkId) throw new Error('This browser cannot choose a sound device. Use Chrome or Edge.')
      await c.setSinkId(id).catch(() => { throw new Error('the chosen sound device is not connected') })
    }
    await c.audioWorklet.addModule(workletUrl)
    return c
  } catch (e) {
    void c.close()
    throw e
  }
}

async function stop() {
  const old = [main, cue]
  ;[main, cue, node, used] = [null, null, null, []]
  // Only when they are closed can their memory be used again.
  await Promise.all(old.map((c) => c?.close()))
}

async function open(cfg: OutputConfig) {
  main = await context(cfg.main, cfg.buffer)
  const second = cfg.cue.kind === 'device' ? cfg.cue.id : null
  if (second) cue = await context(second, cfg.buffer)
  used = [cfg.main ?? '', ...(second ? [second] : [])]
  phonesOnMain = cfg.cue.kind === 'channels34'
  const names = await devices()
  const name = (id: string | null) => names.find((d) => (id ? d.id === id : d.is_default))?.name ?? 'System default'
  const channels = main.destination.maxChannelCount
  return {
    main: name(cfg.main), channels, sample_rate: main.sampleRate,
    cue: second ? name(second) : phonesOnMain ? `${name(cfg.main)} (channels 3/4)` : null,
    cue_rate: cue?.sampleRate ?? null,
    buffer: Math.round(main.baseLatency * main.sampleRate) || null,
  }
}

const latency = (c: AudioContext) => ((c.baseLatency || 0) + (c.outputLatency || 0)) * 1000

async function start(c: AudioContext, role: 'main' | 'cue', channels: number, app: App) {
  // One block of memory for each role, for as long as the page lives.
  if (!threads.has(role)) threads.set(role, app.audioThread(TLS))
  const [tls, stackEnd] = await threads.get(role)!
  const processorOptions: AudioSetup = { module: app.module, memory: app.memory, role, tls, stackEnd, latency: latency(c) }
  c.destination.channelCount = channels
  if (channels > 2) c.destination.channelInterpretation = 'discrete'
  const n = new AudioWorkletNode(c, 'output', { numberOfInputs: 0, outputChannelCount: [channels], processorOptions })
  n.onprocessorerror = () => { if (c === main || c === cue) lost() }
  n.connect(c.destination)
  // Another program, or the browser itself, can pause the sound.
  c.onstatechange = () => { if (c.state !== 'running' && c.state !== 'closed') void c.resume().catch(() => {}) }
  void c.resume().catch(() => {})
  return n
}

async function run(app: App) {
  if (!main) throw new Error('no sound device is open')
  node = await start(main, 'main', phonesOnMain ? 4 : Math.min(2, main.destination.maxChannelCount), app)
  if (cue) await start(cue, 'cue', Math.min(2, cue.destination.maxChannelCount), app)
}

setInterval(() => { if (main && node) node.port.postMessage(latency(main)) }, 1000)

navigator.mediaDevices?.addEventListener('devicechange', async () => {
  const there = await outputs()
  if (used.some((id) => id && id !== 'default' && !there.some((d) => d.deviceId === id))) lost()
})

export async function handle(what: string, args: never, app: App): Promise<unknown> {
  switch (what) {
    case 'audio.devices': return devices()
    case 'audio.stop': return stop()
    case 'audio.open': return open(args).catch(async (e) => { await stop(); throw e })
    case 'audio.run': return run(app)
  }
  throw new Error(`unknown request ${what}`)
}

/** Starts the app and passes messages between it and the page. The app runs in workers, all
 *  on one memory; see `apps/web`. */
import wasmUrl from '../wasm/offline_dj_web.wasm?url'
import type { Event } from '../lib/types'
import * as midi from './midi'
import { ANSWER, DISK_REPLY, MAILBOX, type DiskSetup, type FromThread, type ThreadMessage } from './shared'
import * as sound from './sound'

/** What the app needs from the browser, or nothing if it is all there. */
export function missing(): string | null {
  if (!window.isSecureContext) return 'This page has to be opened over https.'
  if (typeof WebAssembly !== 'object' || typeof AudioWorkletNode === 'undefined' || !navigator.storage?.getDirectory) return 'This browser is too old for Offline DJ. Use a current Chrome or Edge on a computer.'
  if (!window.crossOriginIsolated) return 'This page was opened in a way that blocks its sound engine. Reload it, or use a current Chrome or Edge.'
  return null
}

type Sent = { type: 'ready' } | { type: 'event'; event: Event } | { type: 'reply'; id: number; ok?: unknown; error?: string } | { type: 'midi'; port: string; bytes: number[] }

class Host {
  onEvent: (e: Event) => void = () => {}
  /** The app stopped and only a reload helps. */
  onCrash: (why: string) => void = () => {}
  module!: WebAssembly.Module
  memory!: WebAssembly.Memory
  #disk!: Worker
  #mailbox = new SharedArrayBuffer(MAILBOX + 8)
  #counts = new Int32Array(this.#mailbox, 0, 2)
  #letters = new Uint8Array(this.#mailbox, 8)
  #outbox: Uint8Array[] = []
  #tids = new SharedArrayBuffer(4)
  #idle: Worker[] = []
  #waiting = new Map<number, { ok: (v: never) => void; no: (e: string) => void }>()
  #mounts = new Map<string, () => void>()
  #id = 0
  #ready!: () => void

  async start(progress: (part: number) => void) {
    this.module = await load(progress)
    this.memory = allocate()
    new Int32Array(this.#tids)[0] = 1
    this.#disk = new Worker(new URL('./disk.ts', import.meta.url), { type: 'module', name: 'disk' })
    this.#disk.onmessage = ({ data }: MessageEvent<{ mounted: string }>) => this.#mounts.get(data.mounted)?.()
    this.#toDisk({ memory: this.memory })
    const ready = new Promise<void>((ok, no) => {
      this.#ready = ok
      this.onCrash = no
    })
    this.#thread(true)
    await ready
    midi.start((m) => this.#send(m))
    sound.onLost(() => this.#send({ type: 'audio_lost' }))
  }

  invoke<T>(cmd: string, args: object = {}): Promise<T> {
    return this.#ask({ type: 'invoke', cmd, args })
  }
  /** Memory for a thread that the browser started. */
  audioThread(tls: number) { return this.#ask<[tls: number, stackEnd: number]>({ type: 'audio_thread', tls }) }

  #ask<T>(m: object): Promise<T> {
    const id = ++this.#id
    return new Promise<T>((ok, no) => {
      this.#waiting.set(id, { ok, no })
      this.#send({ ...m, id })
    })
  }

  mount(name: string, handle: FileSystemDirectoryHandle | File[]) {
    return new Promise<void>((ok) => {
      this.#mounts.set(name, ok)
      this.#toDisk({ mount: name, handle })
    })
  }
  #toDisk(m: DiskSetup, transfer: Transferable[] = []) { this.#disk.postMessage(m, transfer) }

  /** Puts a message where the app finds it. The app may be busy, so the page never waits. */
  #send(m: object) {
    this.#outbox.push(new TextEncoder().encode(JSON.stringify(m)))
    this.#deliver()
  }
  #deliver = () => {
    while (this.#outbox.length) {
      const m = this.#outbox[0]!
      let at = this.#counts[1]!
      const used = (at - Atomics.load(this.#counts, 0)) >>> 0
      if (m.length + 4 > this.#letters.length) {
        this.#outbox.shift()
        console.error('message too long for the app')
        continue
      }
      if (used + m.length + 4 > this.#letters.length) {
        setTimeout(this.#deliver, 5)
        return
      }
      const head = new Uint8Array(new Uint32Array([m.length]).buffer)
      for (const part of [head, m]) for (let i = 0; i < part.length; ) {
        const from = (at >>> 0) % this.#letters.length
        const n = Math.min(part.length - i, this.#letters.length - from)
        this.#letters.set(part.subarray(i, i + n), from)
        i += n
        at = (at + n) | 0
      }
      Atomics.store(this.#counts, 1, at)
      Atomics.notify(this.#counts, 1)
      this.#outbox.shift()
    }
  }

  #thread(first: boolean, run?: { tid: number; arg: number }) {
    const w = new Worker(new URL('./thread.ts', import.meta.url), { type: 'module', name: first ? 'app' : 'app thread' })
    const [disk, reply, answer] = [new MessageChannel(), new SharedArrayBuffer(DISK_REPLY * 8), new SharedArrayBuffer(ANSWER + 8)]
    this.#toDisk({ thread: disk.port1, reply }, [disk.port1])
    const setup: ThreadMessage = {
      module: this.module, memory: this.memory, disk: disk.port2, diskReply: reply, tids: this.#tids, mailbox: this.#mailbox,
      answer, first, utcOffset: -new Date().getTimezoneOffset(),
    }
    w.onmessage = ({ data }: MessageEvent<FromThread>) => {
      if ('json' in data) this.#said(JSON.parse(data.json) as Sent)
      else if ('bytes' in data) this.#settle(data.id, (p) => p.ok(data.bytes as never))
      else if ('spawn' in data) {
        const idle = this.#idle.pop()
        if (idle) idle.postMessage(data.spawn)
        else this.#thread(false, data.spawn)
      } else if ('idle' in data) {
        if (run) {
          w.postMessage(run)
          run = undefined
        } else this.#idle.push(w)
      } else if ('call' in data) void this.#answer(data.call, answer)
      else if ('log' in data) console.log(data.log)
      else this.onCrash(data.crashed)
    }
    w.onerror = (e) => this.onCrash(e.message || 'a part of the app could not be loaded')
    w.postMessage(setup, [disk.port2])
  }

  #said(m: Sent) {
    if (m.type === 'event') this.onEvent(m.event)
    else if (m.type === 'reply') this.#settle(m.id, (p) => (m.error !== undefined ? p.no(m.error) : p.ok((m.ok ?? null) as never)))
    else if (m.type === 'midi') midi.send(m.port, m.bytes)
    else this.#ready()
  }
  #settle(id: number, f: (p: { ok: (v: never) => void; no: (e: string) => void }) => void) {
    const p = this.#waiting.get(id)
    this.#waiting.delete(id)
    if (p) f(p)
  }

  async #answer(request: Uint8Array, to: SharedArrayBuffer) {
    let out: object
    try {
      const { what, args } = JSON.parse(new TextDecoder().decode(request)) as { what: string; args: never }
      out = { ok: (await sound.handle(what, args, this)) ?? null }
    } catch (e) {
      out = { error: e instanceof Error ? e.message : String(e) }
    }
    let b = new TextEncoder().encode(JSON.stringify(out))
    if (b.length > ANSWER) b = new TextEncoder().encode('{"error":"the answer was too long"}')
    new Uint8Array(to, 8).set(b)
    const state = new Int32Array(to, 0, 2)
    state[1] = b.length
    Atomics.store(state, 0, 1)
    Atomics.notify(state, 0)
  }
}

async function load(progress: (part: number) => void) {
  const r = await fetch(wasmUrl)
  if (!r.ok || !r.body) throw new Error('The app could not be loaded. Check the connection and try again.')
  // The server may compress the file, and then does not say how long it really is.
  const total = Number(r.headers.get('content-length')) || 0
  let got = 0
  const counted = r.body.pipeThrough(new TransformStream<Uint8Array, Uint8Array>({
    transform(part, c) {
      got += part.length
      if (total) progress(Math.min(1, got / total))
      c.enqueue(part)
    },
  }))
  return WebAssembly.compileStreaming(new Response(counted, { headers: { 'content-type': 'application/wasm' } }))
}

/** Only the room is set aside; the memory itself is used as tracks are loaded. */
function allocate() {
  for (const maximum of [65536, 32768, 16384]) {
    try {
      return new WebAssembly.Memory({ initial: 1024, maximum, shared: true })
    } catch { /* A smaller one may fit. */ }
  }
  throw new Error('There is not enough free memory. Close other tabs and try again.')
}

export const host = new Host()

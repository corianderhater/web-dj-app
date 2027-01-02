/** Runs on the browser's audio thread and lets the engine fill its buffers. The engine is in
 *  the app's memory; this only brings a stack to stand on. */
import type { AudioSetup } from './shared'

declare const sampleRate: number
declare function registerProcessor(name: string, c: unknown): void
declare class AudioWorkletProcessor { readonly port: MessagePort }

interface Engine {
  render_main(frames: number, load: number, latency: number): number
  render_cue(frames: number): number
  phones(): number
  __wasm_init_tls(at: number): void
  __stack_pointer: WebAssembly.Global
  __tls_size: WebAssembly.Global
}

class Output extends AudioWorkletProcessor {
  #engine: Engine
  #memory: WebAssembly.Memory
  #cue: boolean
  #latency: number
  /** Time spent and time available since the last look, in milliseconds. The clock here is
   *  coarse, but right on average. */
  #spent = 0
  #had = 0
  #load = 0

  constructor({ processorOptions: o }: { processorOptions: AudioSetup }) {
    super()
    this.#memory = o.memory
    this.#cue = o.role === 'cue'
    this.#latency = o.latency
    const imports: WebAssembly.Imports = {}
    for (const i of WebAssembly.Module.imports(o.module)) {
      // The engine makes no system calls while it renders.
      ;(imports[i.module] ??= {})[i.name] = i.kind === 'memory' ? o.memory : () => { throw new Error(`${i.name} on the audio thread`) }
    }
    this.#engine = new WebAssembly.Instance(o.module, imports).exports as unknown as Engine
    if (this.#engine.__tls_size.value > o.stackEnd - o.tls - (1 << 20)) throw new Error('not enough thread-local storage')
    this.#engine.__stack_pointer.value = o.stackEnd
    this.#engine.__wasm_init_tls(o.tls)
    this.port.onmessage = (e: MessageEvent<number>) => (this.#latency = e.data)
  }

  process(_: unknown, [out]: Float32Array[][]) {
    if (!out?.length) return true
    const n = out[0]!.length
    const start = Date.now()
    const at = this.#cue ? this.#engine.render_cue(n) : this.#engine.render_main(n, this.#load, this.#latency)
    this.#put(at, out[0]!, out[1])
    if (!this.#cue && out.length >= 4) this.#put(this.#engine.phones(), out[2]!, out[3])
    this.#spent += Date.now() - start
    this.#had += (n / sampleRate) * 1000
    if (this.#had > 500) [this.#load, this.#spent, this.#had] = [this.#spent / this.#had, 0, 0]
    return true
  }

  #put(at: number, left: Float32Array, right?: Float32Array) {
    const s = new Float32Array(this.#memory.buffer, at, left.length * 2)
    for (let i = 0; i < left.length; i++) {
      if (right) { left[i] = s[i * 2]!; right[i] = s[i * 2 + 1]! }
      else left[i] = (s[i * 2]! + s[i * 2 + 1]!) / 2
    }
  }
}

registerProcessor('output', Output)

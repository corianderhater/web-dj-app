import { Channel, invoke } from '@tauri-apps/api/core'
import type { DeckState, Event, Frame, GridEdit, Hit, Report, Snapshot } from './types'

const idle: DeckState = {
  position: 0, rate: 0, pulse: 0, cue: 0, playing: false, loop_start: 0, loop_end: 0, loop_active: false,
  level: 0, gain: 0, ratio: { num: 1, den: 1 },
}

export interface Toast { id: number; text: string; error: boolean }

/** Everything on screen that comes from the engine. Changed only by its events. */
class App {
  ready = $state(false)
  snap = $state.raw({} as Snapshot)
  frame = $state.raw<Frame>({ decks: [idle, idle], leader: null, master: [0, 0], load: 0, latency_ms: 0, recorded: null })
  waves = $state.raw<[Uint8Array, Uint8Array]>([new Uint8Array(), new Uint8Array()])
  /** Rises when track lists have to be read again. */
  library = $state(0)
  selected = $state<number | null>(null)
  toasts = $state<Toast[]>([])
  exporting = $state.raw<{ done: number; total: number; current: string } | null>(null)
  report = $state.raw<{ report: Report | null; error: string | null } | null>(null)
  /** The last Soulseek search. Kept here so that it survives a look at the library. */
  found = $state.raw<{ query: string; hits: Hit[]; searching: boolean } | null>(null)
  /** `true` while waiting for a click on a control, then the control's action. */
  learning = $state<boolean | string>(false)
  /** Whether the playlist of the last recording is on screen. */
  mixOpen = $state(false)
  onBrowse: (steps: number) => void = () => {}
  onFrame: (f: Frame) => void = () => {}
  #toast = 0
  #waveKey = ['', '']

  async start() {
    const channel = new Channel<Event>()
    // Events may overtake the snapshot; it already contains what they say.
    channel.onmessage = (e) => { if (this.ready) this.#event(e) }
    this.snap = await invoke<Snapshot>('connect', { channel })
    this.ready = true
    void this.#wave(0)
    void this.#wave(1)
  }

  #event(e: Event) {
    switch (e.type) {
      case 'frame':
        this.frame = e
        this.onFrame(e)
        break
      case 'deck': {
        const decks: Snapshot['decks'] = [...this.snap.decks]
        decks[e.deck as 0 | 1] = e.view
        this.#set({ decks })
        void this.#wave(e.deck as 0 | 1)
        break
      }
      case 'mixer': this.#set({ mixer: e.mixer }); break
      case 'library': this.library++; break
      case 'analysis': this.#set({ waiting: e.waiting }); this.library++; break
      case 'devices': this.#set({ devices: e.devices }); break
      case 'output': this.#set({ output: e.output }); break
      case 'settings': this.#set({ settings: e.settings }); break
      case 'recording': this.#set({ recording: e.recording }); break
      case 'mix': this.#set({ mix: e.mix }); this.mixOpen = true; break
      case 'midi': this.#set({ midi: e.ports }); break
      case 'learned':
        this.toast(`${e.control} now does “${e.action}”`)
        if (this.learning) this.learning = true
        break
      case 'browse': this.onBrowse(e.steps); break
      case 'export': this.exporting = e; break
      case 'export_done': this.exporting = null; this.report = e; break
      case 'notice': this.toast(e.text, e.error); break
      case 'soulseek': this.#set({ soulseek: e.view }); break
      case 'soulseek_hits': this.found = e; break
    }
  }

  #set(part: Partial<Snapshot>) {
    this.snap = { ...this.snap, ...part }
  }

  async #wave(d: 0 | 1) {
    const v = this.snap.decks[d]
    const key = `${v.track?.row.id}/${v.serial}/${v.track?.columns ?? 0}`
    if (key === this.#waveKey[d] || v.loading) return
    this.#waveKey[d] = key
    const bytes = v.track ? new Uint8Array(await invoke<ArrayBuffer>('waveform', { deck: d })) : new Uint8Array()
    if (this.#waveKey[d] !== key) return
    const waves: [Uint8Array, Uint8Array] = [...this.waves]
    waves[d] = bytes
    this.waves = waves
  }

  toast(text: string, error = false) {
    if (this.toasts.some((t) => t.text === text)) return
    const id = ++this.#toast
    this.toasts.push({ id, text, error })
    setTimeout(() => this.dismiss(id), error ? 9000 : 5000)
  }

  dismiss(id: number) {
    this.toasts = this.toasts.filter((t) => t.id !== id)
  }

  /** Calls a command and shows its error, if any. */
  async call<T = void>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
    try {
      return await invoke<T>(cmd, args)
    } catch (e) {
      this.toast(String(e), true)
      return undefined
    }
  }

  press(action: string) { void invoke('act', { action }) }
  release(action: string) { void invoke('act', { action, release: true }) }
  set(action: string, value: number) { void invoke('act', { action, value }) }

  grid(deck: number, edit: GridEdit) { return this.call('edit_grid', { deck, edit }) }
  load(deck: number, id: number) { void invoke('load', { deck, id }) }
  saveSettings(part: Partial<Snapshot['settings']>) {
    return this.call('set_settings', { settings: { ...this.snap.settings, ...part } })
  }
  select(id: number | null) {
    this.selected = id
    void invoke('select', { id })
  }
  learn(action: string) {
    this.learning = action
    void invoke('midi_learn', { action })
  }
  toggleLearn() {
    this.learning = !this.learning
    if (!this.learning) void invoke('midi_learn', { action: null })
  }
}

export const app = new App()

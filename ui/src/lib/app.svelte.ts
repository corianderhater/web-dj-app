import { Channel, invoke } from '@tauri-apps/api/core'
import { DECKS, layout } from './layout.svelte'
import type { DeckId, DeckState, Event, Frame, GridEdit, Hit, PerDeck, Report, Snapshot } from './types'

const idle: DeckState = {
  position: 0, rate: 0, pulse: 0, cue: 0, playing: false, loop_start: 0, loop_end: 0, loop_active: false,
  level: 0, gain: 0, ratio: { num: 1, den: 1 },
}

export interface Toast { id: number; text: string; error: boolean }

/** Everything on screen that comes from the engine. Changed only by its events. */
class App {
  ready = $state(false)
  snap = $state.raw({} as Snapshot)
  frame = $state.raw<Frame>({ decks: DECKS.map(() => idle) as PerDeck<DeckState>, leader: null, next_leader: null, clock: { bpm: 0, beat: 0, beats: 4, leads: false }, master: [0, 0], load: 0, latency_ms: 0, recorded: null })
  waves = $state.raw<Uint8Array[]>(DECKS.map(() => new Uint8Array()))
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
  /** Whether the last frame has been on screen. */
  #painted = true
  #waveKey = DECKS.map(() => '')

  async start() {
    const channel = new Channel<Event>()
    // Events may overtake the snapshot; it already contains what they say.
    channel.onmessage = (e) => { if (this.ready) this.#event(e) }
    this.snap = await invoke<Snapshot>('connect', { channel })
    this.ready = true
    for (const d of DECKS) void this.#wave(d)
  }

  #event(e: Event) {
    switch (e.type) {
      case 'frame':
        // Two frames can come between two paints. The peaks of the first must still be seen.
        if (!this.#painted) {
          e.decks.forEach((d, i) => (d.level = Math.max(d.level, this.frame.decks[i as DeckId].level)))
          e.master = [Math.max(e.master[0], this.frame.master[0]), Math.max(e.master[1], this.frame.master[1])]
        } else {
          this.#painted = false
          requestAnimationFrame(() => (this.#painted = true))
        }
        this.frame = e
        this.onFrame(e)
        break
      case 'deck': {
        const decks = [...this.snap.decks] as Snapshot['decks']
        decks[e.deck as DeckId] = e.view
        this.#set({ decks })
        void this.#wave(e.deck as DeckId)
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

  async #wave(d: DeckId) {
    const v = this.snap.decks[d]
    const key = `${v.track?.row.id}/${v.serial}/${v.track?.columns ?? 0}`
    if (key === this.#waveKey[d] || v.loading) return
    this.#waveKey[d] = key
    const bytes = v.track ? new Uint8Array(await invoke<ArrayBuffer>('waveform', { deck: d })) : new Uint8Array()
    if (this.#waveKey[d] !== key) return
    const waves = [...this.waves]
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
  /** The deck comes to the front, so that the track can be seen. */
  load(deck: DeckId, id: number) {
    layout.show(deck)
    void invoke('load', { deck, id })
  }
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

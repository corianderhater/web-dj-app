import { invoke } from '@tauri-apps/api/core'
import { app } from './app.svelte'

const STEPS = 80

/** Listening while browsing. Uses deck 1, which preview mode shows as a simple player. */
class Preview {
  /** Outlines of the tracks in the list. */
  lines = $state.raw(new Map<number, Uint8Array>())
  /** The track started from here last. Only that one may be cut off by the next. */
  #mine: number | null = null
  #wanted: number[] = []
  #busy = false

  /** `at`: from 0, the start, to 1; without it the track starts at its cue point. */
  async play(id: number, at: number | null = null) {
    const d = app.snap.decks[0]
    const replace = this.#mine !== null && (d.loading || d.track?.row.id === this.#mine)
    if (await app.call<boolean>('preview', { id, at, replace })) this.#mine = id
  }
  /** What plays from now on is part of the set. */
  release() { this.#mine = null }

  playing(id: number) { return app.snap.decks[0].track?.row.id === id && app.frame.decks[0].playing }
  toggle(id: number) {
    if (this.playing(id)) app.press('deck1.play')
    else void this.play(id)
  }

  want(ids: number[]) {
    this.#wanted = ids
    if (!this.#busy) void this.#fetch()
  }
  async #fetch() {
    this.#busy = true
    for (;;) {
      const ids = this.#wanted.filter((id) => !this.lines.has(id)).slice(0, 24)
      if (!ids.length) break
      const bytes = await outlines(ids, STEPS)
      const next = new Map(this.lines)
      ids.forEach((id, i) => next.set(id, bytes.subarray(i * STEPS, (i + 1) * STEPS)))
      this.lines = next
    }
    this.#busy = false
  }
}

export async function outlines(ids: number[], steps: number): Promise<Uint8Array> {
  return new Uint8Array(await invoke<ArrayBuffer>('outlines', { ids, steps }).catch(() => new ArrayBuffer(0)))
}

export const preview = new Preview()

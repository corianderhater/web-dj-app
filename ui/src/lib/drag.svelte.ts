import { app } from './app.svelte'
import type { DeckId } from './types'

/** A track on its way from the library to a deck. */
class Drag {
  /** The track under the hand, also when others are selected with it. */
  track = $state<number | null>(null)
  /** The deck that would take it. */
  over = $state<DeckId | null>(null)

  end() {
    this.track = this.over = null
  }
  /** Lets an element take the track for a deck. */
  target(d: DeckId) {
    return {
      ondragover: (e: DragEvent) => {
        if (this.track === null) return
        e.preventDefault()
        e.dataTransfer!.dropEffect = 'copy'
        this.over = d
      },
      ondragleave: (e: DragEvent) => {
        if (this.over === d && !(e.currentTarget as Element).contains(e.relatedTarget as Node | null)) this.over = null
      },
      ondrop: (e: DragEvent) => {
        if (this.track === null) return
        e.preventDefault()
        const id = this.track
        this.end()
        app.load(d, id)
      },
    }
  }
}

export const drag = new Drag()

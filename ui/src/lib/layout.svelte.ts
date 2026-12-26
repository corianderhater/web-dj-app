import { ios } from './device'

export const SECTIONS = [
  { key: 'cues', name: 'Hot cues' },
  { key: 'loops', name: 'Loops' },
  { key: 'jump', name: 'Jump' },
  { key: 'grid', name: 'Beat grid' },
  { key: 'fx', name: 'Effects' },
  { key: 'tempo', name: 'Tempo and sync' },
  { key: 'eq', name: 'Gain, EQ and filter' },
] as const
export type Section = (typeof SECTIONS)[number]['key']

export type Mode = 'preview' | 'performance'

/** Which groups of buttons are on screen. Keys and controllers work for hidden ones too. */
class Layout {
  /** Preview: the library with a simple player. Performance: two decks and the mixer. */
  mode = $state<Mode>((localStorage.getItem('mode') ?? (ios ? 'preview' : '')) === 'preview' ? 'preview' : 'performance')
  hidden = $state.raw<string[]>((localStorage.getItem('hidden') ?? '').split(',').filter(Boolean))
  /** Rows of buttons on the left of a deck. */
  readonly rows = $derived(+this.shows('cues') + 2 * +this.shows('loops') + +(this.shows('jump') || this.shows('grid')) + 2 * +this.shows('fx'))
  /** Too few rows for the tall columns beside them, which then become wider and lower. */
  readonly short = $derived(this.rows <= 3)

  shows(s: Section) { return !this.hidden.includes(s) }
  toggle(s: Section) { this.#save(this.shows(s) ? [...this.hidden, s] : this.hidden.filter((h) => h !== s)) }
  setMode(m: Mode) {
    this.mode = m
    localStorage.setItem('mode', m)
  }
  showAll() { this.#save([]) }
  #save(hidden: string[]) {
    this.hidden = hidden
    localStorage.setItem('hidden', hidden.join())
  }
}

export const layout = new Layout()

import { ios } from './device'
import type { DeckId } from './types'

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

/** The most decks there can be. Odd ones are on the left, even ones on the right. */
export const DECKS = Array.from({ length: 16 }, (_, i) => i as DeckId)
type Sides = [DeckId[], DeckId[]]

/** The decks that were there last time. Each side always has one. */
function saved(): Sides {
  const list = (localStorage.getItem('tabs') ?? (localStorage.getItem('four') === 'no' ? '0,1' : '0,1,2,3')).split(',').filter(Boolean).map(Number)
  const of = (side: 0 | 1) => {
    const on = DECKS.filter((d) => d % 2 === side && list.includes(d))
    return on.length ? on : [side as DeckId]
  }
  return [of(0), of(1)]
}

export type Mode = 'preview' | 'performance'

/** Which groups of buttons are on screen. Keys and controllers work for hidden ones too. */
class Layout {
  /** Preview: the library with a simple player. Performance: the decks and the mixer. */
  mode = $state<Mode>((localStorage.getItem('mode') ?? (ios ? 'preview' : '')) === 'preview' ? 'preview' : 'performance')
  /** The decks of each side, as tabs. */
  tabs = $state.raw<Sides>(saved())
  readonly decks = $derived(DECKS.filter((d) => this.has(d)))
  /** The deck on each side that is on screen and has the keyboard. */
  open = $state.raw<[DeckId, DeckId]>([this.tabs[0][0]!, this.tabs[1][0]!])
  hidden = $state.raw<string[]>((localStorage.getItem('hidden') ?? '').split(',').filter(Boolean))
  /** Rows of buttons on the left of a deck. */
  readonly rows = $derived(+this.shows('cues') + 2 * +this.shows('loops') + +(this.shows('jump') || this.shows('grid')) + 3 * +this.shows('fx'))
  /** Too few rows for the tall columns beside them, which then become wider and lower. */
  readonly short = $derived(this.rows <= 3)

  shows(s: Section) { return !this.hidden.includes(s) }
  toggle(s: Section) { this.#save(this.shows(s) ? [...this.hidden, s] : this.hidden.filter((h) => h !== s)) }
  setMode(m: Mode) {
    this.mode = m
    localStorage.setItem('mode', m)
  }
  has(d: DeckId) { return this.tabs[d % 2]!.includes(d) }
  /** Brings a deck to the front of its side, with a new tab if it has none. */
  show(d: DeckId) {
    this.add(d)
    this.open = d % 2 ? [this.open[0], d] : [d, this.open[1]]
  }
  add(d: DeckId) {
    if (!this.has(d)) this.#tabs([...this.decks, d])
  }
  /** The deck that a new tab on this side would be. */
  next(side: 0 | 1) { return DECKS.find((d) => d % 2 === side && !this.has(d)) }
  /** The last tab of a side stays. */
  close(d: DeckId) {
    const tabs = this.tabs[d % 2]!
    if (tabs.length < 2 || !this.has(d)) return
    const at = tabs.indexOf(d)
    if (this.open.includes(d)) this.show(tabs[at + 1] ?? tabs[at - 1]!)
    this.#tabs(this.decks.filter((o) => o !== d))
  }
  /** On to the next tab of a side. */
  swap(side: 0 | 1) {
    const tabs = this.tabs[side]
    this.show(tabs[(tabs.indexOf(this.open[side]) + 1) % tabs.length]!)
  }
  #tabs(decks: DeckId[]) {
    const of = (side: number) => DECKS.filter((d) => d % 2 === side && decks.includes(d))
    this.tabs = [of(0), of(1)]
    localStorage.setItem('tabs', decks.join())
  }
  showAll() { this.#save([]) }
  #save(hidden: string[]) {
    this.hidden = hidden
    localStorage.setItem('hidden', hidden.join())
  }
}

export const layout = new Layout()

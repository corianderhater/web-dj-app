import { app } from './app.svelte'
import { layout } from './layout.svelte'

/** Physical keys, so the layout is the same on every keyboard. Deck 1 and 2 stand for the open deck of each side. */
const HOLD: Record<string, string> = {
  KeyZ: 'deck1.cue', KeyX: 'deck1.play', KeyC: 'deck1.sync', KeyV: 'deck1.leader',
  Comma: 'deck2.cue', Period: 'deck2.play', Slash: 'deck2.sync', KeyM: 'deck2.leader',
  KeyQ: 'deck1.nudge.down', KeyW: 'deck1.nudge.up', KeyO: 'deck2.nudge.down', KeyP: 'deck2.nudge.up',
  KeyA: 'deck1.loop.halve', KeyS: 'deck1.loop.toggle', KeyD: 'deck1.loop.double',
  KeyJ: 'deck2.loop.halve', KeyK: 'deck2.loop.toggle', KeyL: 'deck2.loop.double',
  KeyG: 'deck1.grid.downbeat', KeyH: 'deck2.grid.downbeat',
  Digit1: 'deck1.hotcue.1', Digit2: 'deck1.hotcue.2', Digit3: 'deck1.hotcue.3', Digit4: 'deck1.hotcue.4',
  Digit7: 'deck2.hotcue.1', Digit8: 'deck2.hotcue.2', Digit9: 'deck2.hotcue.3', Digit0: 'deck2.hotcue.4',
}

export const HELP: [string, string][] = [
  ['E · I', 'Next deck tab on the left · on the right. The keys go with it'],
  ['Z  X  C', 'Deck 1: cue, play, sync'],
  [',  .  /', 'Deck 2: cue, play, sync'],
  ['V · M', 'Make it the master deck (deck 1 · deck 2)'],
  ['1 2 3 4', 'Deck 1 hot cues (with Shift: clear)'],
  ['7 8 9 0', 'Deck 2 hot cues (with Shift: clear)'],
  ['A  S  D', 'Deck 1 loop: halve, on/off, double'],
  ['J  K  L', 'Deck 2 loop: halve, on/off, double'],
  ['Q W · O P', 'Push the tempo down or up while held'],
  ['G · H', 'This beat is beat 1 (deck 1 · deck 2)'],
  ['↑ ↓', 'Choose a track'],
  ['Shift ← →', 'Load it on deck 1 or 2'],
  ['Enter · Space', 'Preview mode: play the chosen track · play or pause'],
  ['Ctrl F', 'Search'],
  ['Ctrl · Shift + click', 'Select several tracks (Ctrl A: all)'],
  ['Delete', 'Remove the selected tracks from the open playlist'],
]

/** The action for the deck that is open on that side. The preview player is always deck 1. */
function onOpen(action: string) {
  if (layout.mode === 'preview') return action
  return action.replace(/^deck([12])/, (_, n) => `deck${layout.open[(+n - 1) as 0 | 1] + 1}`)
}

const held = new Map<string, string>()

function typing(e: KeyboardEvent) {
  const t = e.target as HTMLElement
  return t.closest('input, select, textarea, [role=dialog]') !== null
}

export function keydown(e: KeyboardEvent) {
  if (typing(e)) return
  if ((e.ctrlKey || e.metaKey) && e.code === 'KeyF') {
    e.preventDefault()
    document.querySelector<HTMLInputElement>('#search')?.focus()
    return
  }
  if (e.ctrlKey || e.metaKey || e.altKey) return
  if (e.shiftKey && (e.code === 'ArrowLeft' || e.code === 'ArrowRight')) {
    e.preventDefault()
    app.press(onOpen(e.code === 'ArrowLeft' ? 'deck1.load' : 'deck2.load'))
    return
  }
  if (e.code === 'ArrowUp' || e.code === 'ArrowDown') {
    if ((e.target as HTMLElement).closest('[role=slider]')) return
    e.preventDefault()
    app.onBrowse(e.code === 'ArrowUp' ? -1 : 1)
    return
  }
  if (layout.mode === 'performance' && (e.code === 'KeyE' || e.code === 'KeyI')) {
    e.preventDefault()
    if (!e.repeat) layout.swap(e.code === 'KeyE' ? 0 : 1)
    return
  }
  let action = HOLD[e.code]
  // Deck 2 is not on screen in preview mode and must not start unseen.
  if (!action || (layout.mode === 'preview' && action.startsWith('deck2'))) return
  e.preventDefault()
  if (e.repeat) return
  if (e.shiftKey && action.includes('hotcue')) action += '.clear'
  action = onOpen(action)
  held.set(e.code, action)
  app.press(action)
}

export function keyup(e: KeyboardEvent) {
  const action = held.get(e.code)
  if (!action) return
  held.delete(e.code)
  app.release(action)
}

/** Without this a key held while the window loses focus would stay down. */
export function releaseAll() {
  held.forEach((a) => app.release(a))
  held.clear()
}

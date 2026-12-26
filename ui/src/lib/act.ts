import { app } from './app.svelte'

/**
 * Connects an element to a named action. Fires on pointer down, because a DJ hears the
 * delay of a click. In MIDI learn mode the same press picks the control instead.
 */
export function act(action: string) {
  return (node: HTMLElement) => {
    let down = false
    node.dataset.action = action
    const press = (e: PointerEvent) => {
      if (e.button !== 0) return
      // Keeps the focus where it is, so the space bar does not press this button again.
      e.preventDefault()
      if (app.learning) return
      node.setPointerCapture(e.pointerId)
      down = true
      app.press(action)
    }
    const release = () => {
      if (down) app.release(action)
      down = false
    }
    const key = (e: KeyboardEvent) => {
      if (e.key !== 'Enter' && e.key !== ' ') return
      e.preventDefault()
      if (e.type === 'keydown' && !e.repeat) app.press(action)
      if (e.type === 'keyup') app.release(action)
    }
    const off = new AbortController()
    const on = { signal: off.signal }
    node.addEventListener('pointerdown', press, on)
    node.addEventListener('pointerup', release, on)
    node.addEventListener('pointercancel', release, on)
    node.addEventListener('keydown', key, on)
    node.addEventListener('keyup', key, on)
    return () => {
      release()
      off.abort()
    }
  }
}

/** Picks a control for MIDI learn before its own handler sees the press. */
export function learnPick(e: PointerEvent) {
  if (!app.learning) return
  const el = (e.target as Element).closest<HTMLElement>('[data-action]')
  if (!el) return
  e.preventDefault()
  e.stopPropagation()
  app.learn(el.dataset.action!)
}

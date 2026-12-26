<script lang="ts">
  interface Props {
    label: string
    /** Between two columns instead of two rows. */
    vertical?: boolean
    /** Size in pixels of the panel before the bar, for screen readers. */
    value: number
    /** Called when a drag starts. The result is called with the distance from there. */
    drag: () => (moved: number) => void
    onreset: () => void
  }
  let { label, vertical = false, value, drag, onreset }: Props = $props()

  let from = 0
  let move = $state.raw<((moved: number) => void) | null>(null)
  const at = (e: PointerEvent) => (vertical ? e.clientX : e.clientY)

  function down(e: PointerEvent & { currentTarget: HTMLElement }) {
    if (e.button !== 0) return
    e.currentTarget.setPointerCapture(e.pointerId)
    from = at(e)
    move = drag()
  }
  function key(e: KeyboardEvent) {
    if (e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return
    const step = (vertical ? { ArrowLeft: -16, ArrowRight: 16 } : { ArrowUp: -16, ArrowDown: 16 } as Record<string, number>)[e.key]
    if (step === undefined) return
    e.preventDefault()
    e.stopPropagation()
    drag()(step)
  }
</script>

<!-- A press must not take the focus: the arrow keys choose tracks. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class={['splitter', { vertical, active: move }]} role="separator" tabindex="0" aria-label={label} title="{label} (double-click: default size)"
  aria-orientation={vertical ? 'vertical' : 'horizontal'} aria-valuenow={Math.round(value)}
  onmousedown={(e) => e.preventDefault()} onpointerdown={down} onpointermove={(e) => move?.(at(e) - from)}
  onpointerup={() => (move = null)} onpointercancel={() => (move = null)} ondblclick={onreset} onkeydown={key}
></div>

<style>
  .splitter { display: grid; place-content: center; height: 8px; background: var(--bg); cursor: row-resize; touch-action: none; user-select: none; }
  .splitter::before { content: ''; width: 44px; height: 3px; border-radius: 2px; background: var(--line-strong); }
  .splitter:is(:hover, .active) { background: var(--hover); }
  .splitter:is(:hover, .active)::before { background: var(--muted); }
  .splitter:focus-visible { outline-offset: -2px; }
  .vertical { width: 8px; height: auto; cursor: col-resize; }
  .vertical::before { width: 3px; height: 44px; }
</style>

<script lang="ts">
  import { app } from './app.svelte'

  interface Props { label: string; action: string; value: number; horizontal?: boolean; center?: boolean; color?: string; reset?: number }
  let { label, action, value, horizontal = false, center = false, color = 'var(--text)', reset }: Props = $props()

  const CAP = 26
  let local = $state<number | null>(null)
  let box: HTMLDivElement
  let grab = 0
  const v = $derived(Math.min(1, Math.max(0, local ?? value)))

  function at(e: PointerEvent) {
    const r = box.getBoundingClientRect()
    return horizontal ? (e.clientX - r.left - CAP / 2) / (r.width - CAP) : 1 - (e.clientY - r.top - CAP / 2) / (r.height - CAP)
  }
  function set(n: number) {
    const c = Math.min(1, Math.max(0, n))
    if (local !== null) local = c
    app.set(action, c)
  }
  function down(e: PointerEvent) {
    if (e.button !== 0 || app.learning) return
    e.preventDefault()
    box.setPointerCapture(e.pointerId)
    // Dragging starts from where the cap is; it never jumps to the pointer.
    grab = at(e) - v
    local = v
  }
  function move(e: PointerEvent) {
    if (local !== null) set(at(e) - grab)
  }
  function wheel(e: WheelEvent) {
    e.preventDefault()
    set(v - Math.sign(e.deltaY) * (e.shiftKey ? 0.002 : 0.02))
  }
  function key(e: KeyboardEvent) {
    const d = { ArrowUp: 0.02, ArrowRight: 0.02, ArrowDown: -0.02, ArrowLeft: -0.02 }[e.key]
    if (d === undefined) return
    e.preventDefault()
    e.stopPropagation()
    set(v + d)
  }
</script>

<div
  bind:this={box} class={['fader', { horizontal }]} role="slider" tabindex="0" aria-label={label}
  aria-orientation={horizontal ? 'horizontal' : 'vertical'} aria-valuemin="0" aria-valuemax="100" aria-valuenow={Math.round(v * 100)}
  data-action={action} title={label} style:--v={v} style:--length="{CAP}px" style:--color={color}
  onpointerdown={down} onpointermove={move} onpointerup={() => (local = null)} onpointercancel={() => (local = null)}
  ondblclick={() => reset !== undefined && set(reset)} onwheel={wheel} onkeydown={key}
>
  <div class="slot"></div>
  {#if center}<div class="mark"></div>{/if}
  <div class="cap"></div>
</div>

<style>
  .fader { position: relative; width: 34px; height: 100%; min-height: 60px; cursor: ns-resize; touch-action: none; user-select: none; border-radius: 6px; }
  .slot { position: absolute; inset: 8px calc(50% - 2px); background: var(--well); border-radius: 2px; box-shadow: 0 0 0 1px var(--line); }
  .mark { position: absolute; left: 4px; right: 4px; top: calc(50% - 0.5px); height: 1px; background: var(--line-strong); }
  .cap {
    position: absolute; left: 3px; right: 3px; height: 16px; bottom: calc((100% - var(--length)) * var(--v) + 5px);
    border-radius: 4px; border: 1px solid var(--cap-edge); background: linear-gradient(var(--cap-hi), var(--cap) 48%, var(--cap-line, var(--color)) 48%, var(--cap-line, var(--color)) 56%, var(--cap) 56%, var(--cap-lo));
    box-shadow: 0 2px 5px var(--shade);
  }
  .horizontal { width: 100%; height: 34px; min-height: 0; cursor: ew-resize; }
  .horizontal .slot { inset: calc(50% - 2px) 8px; }
  .horizontal .mark { left: calc(50% - 0.5px); right: auto; top: 4px; bottom: 4px; width: 1px; height: auto; }
  .horizontal .cap {
    top: 3px; bottom: 3px; right: auto; width: 16px; height: auto; left: calc((100% - var(--length)) * var(--v) + 5px);
    background: linear-gradient(90deg, var(--cap-hi), var(--cap) 44%, var(--cap-line, var(--color)) 44%, var(--cap-line, var(--color)) 56%, var(--cap) 56%, var(--cap-lo));
  }
</style>

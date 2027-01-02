<script lang="ts">
  import type { Snippet } from 'svelte'
  import { app } from './app.svelte'

  interface Props { label: string; action: string; value: number; center?: boolean; size?: number; color?: string; white?: boolean; /** A square cap, for a knob that is not one of the row it stands in. */ square?: boolean; /** The label stands beside the knob, for a low bar. */ beside?: boolean; reset?: number; /** Shown instead of the label. */ icon?: Snippet }
  let { label, action, value, center = false, size = 38, color = 'var(--text)', white = false, square = false, beside = false, reset, icon }: Props = $props()

  // While dragging, the knob follows the hand and not the echo from the engine.
  let local = $state<number | null>(null)
  const v = $derived(local ?? value)
  const angle = $derived(-135 + v * 270)
  let start = { y: 0, v: 0 }

  const arc = (from: number, to: number) => {
    const p = (a: number) => [20 + 16 * Math.sin((a * Math.PI) / 180), 20 - 16 * Math.cos((a * Math.PI) / 180)].map((n) => n.toFixed(2)).join(' ')
    const [a, b] = from < to ? [from, to] : [to, from]
    return `M ${p(a)} A 16 16 0 ${b - a > 180 ? 1 : 0} 1 ${p(b)}`
  }
  function set(n: number) {
    const c = Math.min(1, Math.max(0, n))
    if (local !== null) local = c
    app.set(action, c)
  }
  function down(e: PointerEvent) {
    if (e.button !== 0 || app.learning) return
    e.preventDefault()
    ;(e.currentTarget as Element).setPointerCapture(e.pointerId)
    start = { y: e.clientY, v }
    local = v
  }
  function move(e: PointerEvent) {
    if (local === null) return
    const fine = e.shiftKey ? 0.2 : 1
    set(start.v + ((start.y - e.clientY) / 160) * fine)
  }
  function wheel(e: WheelEvent) {
    e.preventDefault()
    set(v - Math.sign(e.deltaY) * (e.shiftKey ? 0.005 : 0.025))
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
  class={['knob', { white, square, beside }]} role="slider" tabindex="0" aria-label={label} aria-valuemin="0" aria-valuemax="100"
  aria-valuenow={Math.round(v * 100)} data-action={action} title="{label} (double-click to reset)"
  onpointerdown={down} onpointermove={move} onpointerup={() => (local = null)} onpointercancel={() => (local = null)}
  ondblclick={() => set(reset ?? 0.5)} onwheel={wheel} onkeydown={key}
>
  <span>{#if icon}{@render icon()}{:else}{label}{/if}</span>
  <div class="dial"><i style:rotate={square ? `${angle}deg` : null}></i><svg viewBox="0 0 40 40" width={size} height={size} aria-hidden="true">
    <path d={arc(-135, 135)} class="track" />
    {#if Math.abs(angle - (center ? 0 : -135)) > 1}<path d={arc(center ? 0 : -135, angle)} style:stroke={color} />{/if}
    <line x1="20" y1="16" x2="20" y2="9.5" transform="rotate({angle} 20 20)" />
  </svg></div>
</div>

<style>
  .knob { display: grid; justify-items: center; gap: 1px; cursor: ns-resize; touch-action: none; user-select: none; border-radius: 6px; }
  .beside { grid-auto-flow: column; align-items: center; gap: 5px; white-space: nowrap; }
  span { font-size: 10.5px; color: var(--muted); }
  path { fill: none; stroke-width: 3; stroke-linecap: round; }
  .track { stroke: var(--line); }
  .dial { position: relative; display: grid; }
  svg { position: relative; }
  /* The cap is HTML, because SVG shapes cannot have CSS gradients. */
  i { position: absolute; inset: 20%; border-radius: 50%; background: var(--knob-face); border: 1px solid var(--line-strong); box-shadow: var(--knob-shadow); }
  line { stroke: var(--needle); stroke-width: 2.4; stroke-linecap: round; }
  .square .dial i { inset: 22%; border: 1.5px solid var(--text); border-radius: 2px; }
  .square span { color: var(--text); font-weight: 600; }
  .white i { background: var(--filter); border-color: var(--filter); }
  .white line { stroke: var(--on-filter); }
</style>

<script lang="ts">
  import { theme } from './theme.svelte'

  /** A whole track as one row of plain bars. A click plays from there. */
  interface Props { line: Uint8Array | undefined; at?: number; bar?: number; label: string; onseek: (x: number) => void }
  let { line, at = 0, bar = 2, label, onseek }: Props = $props()
  let canvas: HTMLCanvasElement
  let width = $state(0)
  let height = $state(0)

  const count = $derived(Math.max(1, Math.floor(width / (bar + 1))))
  /** Whole bars, so that a playing track is not drawn again for every frame. */
  const played = $derived(Math.round(at * count))

  $effect(() => {
    const dpr = window.devicePixelRatio
    canvas.width = Math.max(1, Math.round(width * dpr))
    canvas.height = Math.max(1, Math.round(height * dpr))
    const g = canvas.getContext('2d')!
    g.scale(dpr, dpr)
    void theme.key
    const css = getComputedStyle(canvas)
    const [rest, done] = [css.getPropertyValue('--muted'), css.getPropertyValue('--deck1')]
    const n = line?.length ?? 0
    for (let i = 0; i < count; i++) {
      const a = Math.floor((i * n) / count)
      const b = Math.max(a + 1, Math.floor(((i + 1) * n) / count))
      let v = 0
      for (let k = a; k < b && k < n; k++) v = Math.max(v, line![k]!)
      const h = Math.max(1, (v / 255) * height)
      g.fillStyle = i < played ? done : rest
      g.globalAlpha = i < played ? 1 : 0.55
      g.fillRect(i * (bar + 1), (height - h) / 2, bar, h)
    }
  })

  function click(e: MouseEvent) {
    const r = canvas.getBoundingClientRect()
    onseek(Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)))
  }
</script>

<!-- The keyboard has its own way: Enter plays the chosen track. -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<div class="strip" role="img" aria-label={label} title="Click to play from here" bind:clientWidth={width} bind:clientHeight={height}
  onclick={click} ondblclick={(e) => e.stopPropagation()}><canvas bind:this={canvas}></canvas></div>

<style>
  .strip { position: relative; width: 100%; height: 100%; min-width: 0; cursor: pointer; overflow: hidden; }
  .strip:hover { background: var(--row); }
  canvas { position: absolute; inset: 0; width: 100%; height: 100%; }
</style>

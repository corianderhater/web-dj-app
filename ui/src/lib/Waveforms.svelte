<script lang="ts">
  import { onMount } from 'svelte'
  import initWasm, { View } from '../wasm/waveform_view.js'
  import { app } from './app.svelte'
  import { DECKS, layout } from './layout.svelte'
  import { theme } from './theme.svelte'
  import type { DeckId } from './types'

  let host: HTMLDivElement
  let canvas = $state<HTMLCanvasElement>()
  let view: View | undefined
  let error = $state('')
  /** A canvas that failed with WebGPU cannot be used for WebGL, so a new one is made. */
  let attempt = $state(0)
  let zoom = $state(Number(localStorage.getItem('zoom')) || 8)
  let shared = $state(-1)
  let ready = $state(false)

  onMount(() => {
    let raf = 0
    let stop = false
    const size = new ResizeObserver(() => fit())
    const boot = async () => {
      await initWasm()
      for (const webgl of [false, true]) {
        try {
          const v = await View.create(canvas!, webgl)
          if (stop) return v.free()
          view = v
          break
        } catch (e) {
          if (webgl) throw e
          attempt++
          await new Promise(requestAnimationFrame)
        }
      }
      view!.set_zoom(zoom)
      host.dataset.backend = view!.backend()
      size.observe(host)
      fit()
      ready = true
      app.onFrame = (f) => {
        // The view compares decks. Under the clock, one that runs 1:1 with it stands for it.
        const i = f.clock.leads ? f.decks.findIndex((d, i) => d.playing && d.ratio.num === d.ratio.den && app.snap.decks[i as DeckId].controls.sync.mode !== 'off') : -1
        view?.frame(JSON.stringify(i < 0 ? f : { ...f, leader: i }), performance.now())
      }
      let n = 0
      const loop = () => {
        raf = requestAnimationFrame(loop)
        const now = performance.now()
        view!.draw(now)
        if (n++ % 6 === 0) shared = view!.next_shared(now)
      }
      loop()
    }
    boot().catch((e) => (error = `Waveforms cannot be drawn on this computer: ${e}`))
    return () => {
      stop = true
      cancelAnimationFrame(raf)
      size.disconnect()
      app.onFrame = () => {}
      view?.free()
      view = undefined
    }
  })

  function fit() {
    const r = host.getBoundingClientRect()
    const dpr = window.devicePixelRatio
    if (!canvas || !view) return
    canvas.width = Math.max(1, Math.floor(r.width * dpr))
    canvas.height = Math.max(1, Math.floor(r.height * dpr))
    view.resize(r.width, r.height, dpr)
    // A new size empties the canvas, which would flicker while a splitter is dragged.
    view.draw(performance.now())
  }

  // One effect per input, so that a moved knob does not upload a waveform again.
  for (const d of DECKS) {
    const track = $derived(app.snap.decks[d].track)
    const grid = $derived(track?.grid)
    const cues = $derived(track?.cues)
    const rate = $derived(app.snap.decks[d].controls.rate)
    const wave = $derived(app.waves[d])
    $effect(() => { if (ready) view!.set_track(d, wave!) })
    $effect(() => { if (ready) view!.set_grid(d, JSON.stringify(grid ?? { sections: [] })) })
    $effect(() => { if (ready) view!.set_cues(d, JSON.stringify(cues ?? [])) })
    $effect(() => { if (ready) view!.set_idle_rate(d, rate) })
  }
  /** Decks with a track, and those in front. Others would only take room from them. */
  const strips = $derived(layout.tabs.map((t, side) => t.filter((d) => layout.open[side] === d || app.snap.decks[d].track)))
  const above = $derived(strips[0]!.toReversed())
  const below = $derived(strips[1]!)
  $effect(() => { if (ready) view!.show(new Uint32Array(above), new Uint32Array(below)) })
  $effect(() => {
    const palette = theme.palette()
    if (ready) view!.set_palette(palette)
  })
  $effect(() => {
    localStorage.setItem('zoom', String(zoom))
    if (ready) view!.set_zoom(zoom)
  })

  let drag: { d: DeckId; x: number; from: number } | null = null
  function down(e: PointerEvent) {
    if (e.button !== 0 || !view) return
    const r = host.getBoundingClientRect()
    const d = view.deck_at(e.clientY - r.top) as DeckId
    // Dragging a playing track would be heard by everybody.
    if (!app.snap.decks[d].track || app.frame.decks[d].playing) return
    host.setPointerCapture(e.pointerId)
    drag = { d, x: e.clientX, from: app.frame.decks[d].position }
  }
  function move(e: PointerEvent) {
    if (!drag || !view) return
    const mid = host.clientWidth / 2
    const now = performance.now()
    const moved = view.time_at(drag.d, mid + (e.clientX - drag.x), now) - view.time_at(drag.d, mid, now)
    void app.call('seek', { deck: drag.d, seconds: Math.max(0, drag.from - moved) })
  }
  function wheel(e: WheelEvent) {
    zoom = Math.min(48, Math.max(2, zoom * (e.deltaY > 0 ? 1.15 : 1 / 1.15)))
  }
</script>

<div
  class="waves" bind:this={host} role="application" aria-label="Waveforms. Scroll to zoom, drag a stopped track to move it."
  style:--ruler="calc((100% - 30px) * {above.length / (above.length + below.length)} + 15px)"
  onpointerdown={down} onpointermove={move} onpointerup={() => (drag = null)} onpointercancel={() => (drag = null)} onwheel={wheel}
>
  {#key attempt}<canvas bind:this={canvas}></canvas>{/key}
  {#if error}<p>{error}</p>{/if}
  {#if ready && layout.decks.every((d) => !app.snap.decks[d].track)}
    <p class="hint">Drag a track from the list below onto a deck, or double-click it.</p>
  {/if}
  {#if shared >= 0}<div class="shared">bars meet in {shared.toFixed(1)} s</div>{/if}
  <div class="zoom">
    <button aria-label="Zoom out" onclick={() => (zoom = Math.min(48, zoom * 1.4))}>−</button>
    <button aria-label="Zoom in" onclick={() => (zoom = Math.max(2, zoom / 1.4))}>+</button>
  </div>
</div>

<style>
  .waves { position: relative; min-height: 0; background: var(--wave-bg); touch-action: none; overflow: hidden; }
  canvas { display: block; width: 100%; height: 100%; }
  p { position: absolute; inset: 0; display: grid; place-content: center; margin: 0; color: color-mix(in srgb, var(--wave-line) 65%, var(--wave-bg)); pointer-events: none; }
  .shared {
    position: absolute; left: 10px; top: var(--ruler); transform: translateY(-50%); padding: 1px 8px; border-radius: 10px;
    background: color-mix(in srgb, var(--wave-shared) 18%, var(--wave-bg)); color: var(--wave-shared); font-size: 12px; pointer-events: none;
  }
  .zoom { position: absolute; right: 8px; top: var(--ruler); transform: translateY(-50%); display: flex; gap: 4px; }
  .zoom button { min-height: 22px; padding: 0 8px; }
</style>

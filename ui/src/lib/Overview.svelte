<script lang="ts">
  import { app } from './app.svelte'
  import type { DeckId } from './types'
  import { clock } from './format'
  import { theme } from './theme.svelte'

  let { d }: { d: DeckId } = $props()
  let canvas: HTMLCanvasElement
  let width = $state(0)

  const track = $derived(app.snap.decks[d].track)
  const wave = $derived(app.waves[d]!)
  const st = $derived(app.frame.decks[d])
  const length = $derived(track?.duration || 1)
  const pct = (t: number) => `${Math.min(100, Math.max(0, (t / length) * 100))}%`

  $effect(() => {
    const colors = theme.wave
    const dpr = window.devicePixelRatio
    const w = Math.max(1, Math.round(width * dpr))
    const h = Math.round(42 * dpr)
    canvas.width = w
    canvas.height = h
    const g = canvas.getContext('2d')!
    const n = wave.length / 3
    if (!n) return
    for (let x = 0; x < w; x++) {
      const a = Math.floor((x * n) / w)
      const b = Math.max(a + 1, Math.floor(((x + 1) * n) / w))
      const m = [0, 0, 0]
      for (let i = a; i < b && i < n; i++) for (let k = 0; k < 3; k++) m[k] = Math.max(m[k]!, wave[i * 3 + k]!)
      ;[colors.low[d]!, colors.mid, colors.high].forEach((c, k) => {
        const y = (m[k]! / 255) * h
        g.fillStyle = c
        g.fillRect(x, (h - y) / 2, 1, y)
      })
    }
  })

  function click(e: PointerEvent) {
    if (e.button !== 0 || !track) return
    if (st.playing && st.gain > 0.01 && !e.shiftKey) {
      app.toast('This deck is live. Hold Shift to jump anyway.')
      return
    }
    const r = (e.currentTarget as Element).getBoundingClientRect()
    void app.call('seek', { deck: d, seconds: ((e.clientX - r.left) / r.width) * length })
  }
</script>

<div class="overview" bind:clientWidth={width} role="presentation" onpointerdown={click} title={track ? `${clock(length)} long. Click to jump.` : ''}>
  <canvas bind:this={canvas}></canvas>
  {#if track}
    {#if st.loop_active}<div class="loop" style:left={pct(st.loop_start)} style:width="{((st.loop_end - st.loop_start) / length) * 100}%"></div>{/if}
    <div class="past" style:width={pct(st.position)}></div>
    {#each track.cues as c, i (i)}<div class="cue" style:left={pct(c.time)} style:background="rgb({c.color.join()})"></div>{/each}
    <div class="head" style:left={pct(st.position)}></div>
    {#if track.analysing}<span>Analysing…</span>{/if}
  {/if}
</div>

<style>
  .overview { position: relative; height: 42px; background: var(--wave-bg); border-radius: min(5px, var(--radius)); overflow: hidden; }
  canvas { width: 100%; height: 100%; display: block; }
  .past { position: absolute; inset: 0 auto 0 0; background: color-mix(in srgb, var(--wave-bg) 66%, transparent); }
  .head { position: absolute; top: 0; bottom: 0; width: 2px; margin-left: -1px; background: var(--wave-line); }
  .cue { position: absolute; top: 0; width: 3px; height: 9px; margin-left: -1px; }
  .loop { position: absolute; top: 0; bottom: 0; background: color-mix(in srgb, var(--wave-shared) 33%, transparent); }
  span { position: absolute; inset: 0; display: grid; place-content: center; color: var(--wave-line); }
</style>

<script lang="ts">
  import { meterName, sameMeter } from './format'
  import type { Meter } from './types'

  interface Props { current?: Meter; fromHere?: boolean; onpick: (m: Meter, fromHere: boolean) => void; onclose: () => void }
  let { current, fromHere = false, onpick, onclose }: Props = $props()
  let here = $state(false)
  let box: HTMLDivElement

  const m = (beats: number, unit: number, ...grouping: number[]): Meter => ({ beats, unit, grouping })
  const quarters = [m(3, 4), m(4, 4), m(5, 4), m(6, 4), m(7, 4)]
  const eighths = [
    m(5, 8, 2, 3), m(5, 8, 3, 2), m(6, 8, 3, 3), m(7, 8, 2, 2, 3), m(7, 8, 2, 3, 2), m(7, 8, 3, 2, 2), m(8, 8, 3, 3, 2),
    m(9, 8, 2, 2, 2, 3), m(9, 8, 3, 3, 3), m(10, 8, 3, 3, 2, 2), m(11, 8, 2, 2, 3, 2, 2), m(13, 8, 2, 2, 2, 3, 2, 2),
  ]
  let beats = $state(7)
  let unit = $state(8)
  let groups = $state('')
  const custom = $derived.by(() => {
    const g = groups.split(/[+ ,]+/).filter(Boolean).map(Number)
    const ok = beats >= 1 && beats <= 32 && Number.isInteger(beats) && (!g.length || (g.every((n) => n > 0) && g.reduce((a, b) => a + b, 0) === beats))
    return ok ? m(beats, unit, ...g) : null
  })
  $effect(() => { box.querySelector('button')?.focus({ preventScroll: true }) })
</script>

<svelte:window onpointerdown={(e) => { if (!box.contains(e.target as Node)) onclose() }} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="popover" bind:this={box} role="dialog" aria-label="Meter" tabindex="-1" onkeydown={(e) => e.key === 'Escape' && onclose()}>
  <div class="row">
    {#each quarters as q (meterName(q))}
      <button class={{ on: current && sameMeter(q, current) }} onclick={() => onpick(q, here)}>{meterName(q)}</button>
    {/each}
  </div>
  <div class="grid">
    {#each eighths as q (meterName(q) + q.grouping)}
      <button class={{ on: current && sameMeter(q, current) }} onclick={() => onpick(q, here)}>{meterName(q)} <small>{q.grouping.join('+')}</small></button>
    {/each}
  </div>
  <form class="row" onsubmit={(e) => { e.preventDefault(); if (custom) onpick(custom, here) }}>
    <input type="number" min="1" max="32" bind:value={beats} aria-label="Beats in a bar" />/
    <select bind:value={unit} aria-label="Beat unit">{#each [2, 4, 8, 16] as u (u)}<option value={u}>{u}</option>{/each}</select>
    <input type="text" placeholder="2+2+3" bind:value={groups} aria-label="Grouping" />
    <button disabled={!custom}>Set</button>
  </form>
  {#if fromHere}
    <label><input type="checkbox" bind:checked={here} /> Only from the playhead on</label>
  {/if}
</div>

<style>
  .popover { display: grid; gap: 8px; width: 330px; }
  .row { display: flex; gap: 5px; align-items: center; }
  .row > button { flex: 1; }
  .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 5px; }
  .grid button { padding: 3px 4px; }
  small { color: var(--muted); font-size: 11px; }
  .on small { color: inherit; }
  input[type='number'] { width: 54px; }
  input[type='text'] { width: 90px; }
  label { display: flex; gap: 7px; align-items: center; }
</style>

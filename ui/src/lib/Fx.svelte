<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import { amount } from './format'
  import { FX, KNOBS, knobName } from './fx'
  import Knob from './Knob.svelte'
  import type { DeckId, FxKind } from './types'

  /** One effect of a deck. The sound goes through unit 0 first. */
  let { d, unit }: { d: DeckId; unit: number } = $props()
  const id = $derived(`deck${d + 1}.fx${unit ? unit + 1 : ''}`)
  const fx = $derived(app.snap.decks[d].controls.fx[unit]!)
  const kind = $derived(fx.kind as Exclude<FxKind, 'none'>)
  const color = $derived(`var(--deck${d + 1})`)
  const length = $derived(`${fx.length.unit}.${fx.length.count}`)
  const beats = [1 / 8, 1 / 4, 1 / 3, 1 / 2, 3 / 4, 1, 1.5, 2, 4]
  const kinds = Object.entries(FX)
</script>

<div class="fx" role="group" aria-label="Effect {unit + 1}">
  <button class={{ on: fx.on }} aria-pressed={fx.on} {@attach act(`${id}.on`)} title={FX[kind].about}>FX {unit + 1}</button>
  <select value={fx.kind} onchange={(e) => app.press(`${id}.kind.${e.currentTarget.value}`)} aria-label="Effect {unit + 1}">
    {#each kinds as [k, f] (k)}<option value={k}>{f.name}</option>{/each}
  </select>
  <select value={length} onchange={(e) => app.press(`${id}.${e.currentTarget.value}`)} aria-label="Length of effect {unit + 1}" disabled={!FX[kind].timed}>
    {#each beats as n (n)}<option value="beats.{n}">{n === 1 / 3 ? '1/3 (triplet)' : n === 3 / 4 ? '3/4 (dotted)' : amount(n)} {n > 1 ? 'beats' : 'beat'}</option>{/each}
    {#each [1, 2, 4, 8] as n (n)}<option value="bars.{n}">{n} {n > 1 ? 'bars' : 'bar'}</option>{/each}
  </select>
  <div class="knobs4">
    <Knob label="Amount" action="{id}.wet" value={fx.wet} reset={fx.defaults[0]} size={28} {color} />
    {#each KNOBS as k, i (k)}
      <Knob label={knobName(kind, i, fx.params[i]!)} action="{id}.{k}" value={fx.params[i]!} reset={fx.defaults[1][i]} size={28} {color} />
    {/each}
  </div>
</div>

<style>
  .fx { display: flex; flex-wrap: wrap; gap: 2px 6px; align-items: center; }
  .fx > button { min-width: 42px; }
  select { flex: 0 1 auto; min-width: 0; width: 80px; }
  .knobs4 { display: grid; grid-template-columns: repeat(4, 51px); }
</style>

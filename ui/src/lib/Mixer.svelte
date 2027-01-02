<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import type { DeckId, Side } from './types'
  import Fader from './Fader.svelte'
  import { loudness } from './format'
  import HeadphonesIcon from './HeadphonesIcon.svelte'
  import Knob from './Knob.svelte'
  import { layout } from './layout.svelte'

  const m = $derived(app.snap.mixer)
  const cueOn = $derived(app.snap.output.status?.cue)
  /** From the outside in, as the waveforms are from top to bottom. */
  const left = $derived(layout.tabs[0].toReversed())
  const right = $derived(layout.tabs[1])
  /** More than one on each side: channels are narrow, and say which deck they are. */
  const many = $derived(layout.decks.length > 2)

  /** Keeps the channel of the open deck in view when there are more than fit. */
  const follow = (side: 0 | 1) => (box: HTMLElement) => {
    $effect(() => {
      void layout.tabs[side]
      const c = box.querySelector<HTMLElement>(`[data-deck="${layout.open[side]}"]`)
      if (!c) return
      const [a, b] = [c.offsetLeft - box.offsetLeft, c.offsetLeft - box.offsetLeft + c.offsetWidth]
      if (a < box.scrollLeft) box.scrollLeft = a
      else if (b > box.scrollLeft + box.clientWidth) box.scrollLeft = b - box.clientWidth
    })
  }
  const SIDES: [Side, string, string][] = [['a', 'A', 'Left side of the crossfader'], ['thru', '•', 'Not on the crossfader'], ['b', 'B', 'Right side of the crossfader']]
</script>

{#snippet channel(d: DeckId)}
  {const id = $derived(`deck${d + 1}`)}
  {const c = $derived(app.snap.decks[d].controls)}
  {const color = $derived(`var(--deck${d + 1})`)}
  <div class="channel" data-deck={d} style:--accent={color}>
    {#if many}<div class="name" aria-hidden="true">{d + 1}</div>{/if}
    {#if layout.shows('eq')}
    <div class="knobs">
      <Knob label="Gain" action="{id}.trim" value={c.trim} center {color} size={22} square />
      <Knob label="High" action="{id}.eq.high" value={c.high} center {color} size={28} />
      <Knob label="Mid" action="{id}.eq.mid" value={c.mid} center {color} size={28} />
      <Knob label="Low" action="{id}.eq.low" value={c.low} center {color} size={28} />
      <Knob label="Filter" action="{id}.filter" value={c.filter} center color="var(--filter)" white size={38} />
    </div>
    {/if}
    <div class="level">
      <div class="vu" role="img" aria-label="Level of deck {d + 1}"><i style:clip-path="inset({100 - loudness(app.frame.decks[d].level) * 100}% 0 0 0)"></i></div>
      <Fader label="Volume of deck {d + 1}" action="{id}.fader" value={c.fader} {color} reset={1} />
    </div>
    <button class={['pfl', { on: c.pfl }]} aria-label="Headphones, deck {d + 1}" aria-pressed={c.pfl} {@attach act(`${id}.pfl`)} title={cueOn ? 'Hear this deck in the headphones' : 'Choose a headphone output in Settings first'}><HeadphonesIcon /></button>
    <div class="sides" role="group" aria-label="Crossfader side of deck {d + 1}">
      {#each SIDES as [side, name, title] (side)}
        <button class={{ on: m.sides[d] === side }} aria-pressed={m.sides[d] === side} aria-label={title} {title} {@attach act(`${id}.side.${side}`)}>{name}</button>
      {/each}
    </div>
  </div>
{/snippet}

<section class={['mixer', { many, short: layout.short && !many }]} aria-label="Mixer">
  <div class="channels">
    <div class="group" {@attach follow(0)}>{#each left as d (d)}{@render channel(d)}{/each}</div>
    <div class="group" {@attach follow(1)}>{#each right as d (d)}{@render channel(d)}{/each}</div>
  </div>
  <Fader label="Crossfader (double-click: middle)" action="mixer.crossfader" value={m.crossfader} horizontal center reset={0.5} />
</section>

<style>
  .mixer { display: grid; gap: 4px; padding: 6px 12px; background: var(--texture) var(--panel); align-content: space-between; min-width: 220px; }
  .channels { display: flex; justify-content: space-evenly; gap: 14px; }
  .channel { flex: none; display: grid; grid-template-columns: auto auto; justify-content: center; grid-template-rows: 1fr auto; gap: 4px 8px; }
  .sides { grid-column: 1 / -1; display: grid; grid-template-columns: repeat(3, 1fr); }
  .sides button { min-height: 20px; min-width: 0; padding: 0; font-size: 10.5px; border-radius: 0; }
  .sides button + button { border-left: 0; }
  .sides button:first-child { border-radius: var(--radius) 0 0 var(--radius); }
  .sides button:last-child { border-radius: 0 var(--radius) var(--radius) 0; }
  /* Two channels on each side always fit; more of them scroll where the window is narrow. */
  .group { display: flex; gap: inherit; min-width: 0; max-width: max(108px, calc((100vw - 900px) / 2)); overflow: auto hidden; scrollbar-width: thin; }
  /* Many channels are narrow and tall: the fader stands below the knobs. */
  .many { grid-template-rows: 1fr auto; }
  .many .channels { gap: 8px; }
  .many .channel { grid-template: auto auto minmax(90px, 1fr) auto auto / 50px; }
  .many .level { justify-content: center; }
  .name { justify-self: stretch; text-align: center; border-radius: min(4px, var(--radius)); background: var(--accent); color: var(--on-accent); font-weight: 700; font-size: 12px; }
  .channel > button { grid-column: 1 / -1; min-height: 24px; font-size: 12px; }
  .channel > .pfl { display: grid; place-content: center; }
  .knobs { display: grid; gap: 0; align-content: start; }
  .short .knobs { grid-template-columns: auto auto; column-gap: 6px; }
  .short .knobs > :global(:is(:nth-child(2), :nth-child(3), :nth-child(4))) { grid-column: 2; }
  .short .knobs > :global(:nth-child(1)) { grid-area: 1 / 1; }
  .short .knobs > :global(:nth-child(5)) { grid-area: 3 / 1; }
  .level { display: flex; gap: 5px; }
  .vu { width: 6px; margin: 8px 0; border-radius: 3px; overflow: hidden; background: var(--well); }
  .vu i { display: block; height: 100%; background: linear-gradient(0deg, var(--vu) 50%, var(--vu-warn) 74%, var(--vu-bad) 95%); }
</style>

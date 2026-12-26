<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import Fader from './Fader.svelte'
  import HeadphonesIcon from './HeadphonesIcon.svelte'
  import Knob from './Knob.svelte'
  import { layout } from './layout.svelte'

  const m = $derived(app.snap.mixer)
  const cueOn = $derived(app.snap.output.status?.cue)
  const db = (v: number) => Math.max(0, Math.min(1, 1 + Math.log10(Math.max(v, 1e-4)) / 2.4))
</script>

{#snippet channel(d: 0 | 1)}
  {const id = $derived(`deck${d + 1}`)}
  {const c = $derived(app.snap.decks[d].controls)}
  {const color = $derived(`var(--deck${d + 1})`)}
  <div class="channel" style:--accent={color}>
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
      <div class="vu" role="img" aria-label="Level of deck {d + 1}"><i style:clip-path="inset({100 - db(app.frame.decks[d].level) * 100}% 0 0 0)"></i></div>
      <Fader label="Volume of deck {d + 1}" action="{id}.fader" value={c.fader} {color} reset={1} />
    </div>
    <button class={['pfl', { on: c.pfl }]} aria-label="Headphones, deck {d + 1}" aria-pressed={c.pfl} {@attach act(`${id}.pfl`)} title={cueOn ? 'Hear this deck in the headphones' : 'Choose a headphone output in Settings first'}><HeadphonesIcon /></button>
  </div>
{/snippet}

<section class={['mixer', { short: layout.short, flat: !layout.rows && !layout.shows('eq') }]} aria-label="Mixer">
  <div class="channels">
    {@render channel(0)}
    <div class="master">
      <Knob label="Master" action="mixer.master" value={m.master} size={34} reset={0.8} />
      <Knob label="Headphone volume" action="mixer.cuelevel" value={m.cue_level} size={34} reset={0.8}>
        {#snippet icon()}<HeadphonesIcon size={14} />{/snippet}
      </Knob>
      <Knob label="Cue/Mix" action="mixer.cuemix" value={m.cue_mix} size={34} reset={0} />
    </div>
    {@render channel(1)}
  </div>
  <Fader label="Crossfader (double-click: middle)" action="mixer.crossfader" value={m.crossfader} horizontal center reset={0.5} />
</section>

<style>
  .mixer { display: grid; gap: 4px; padding: 6px 12px; background: var(--texture) var(--panel); align-content: space-between; }
  .channels { display: flex; gap: 14px; }
  .channel { display: grid; grid-template-columns: auto auto; justify-content: center; grid-template-rows: 1fr auto; gap: 4px 8px; }
  .channel > button { grid-column: 1 / -1; min-height: 24px; font-size: 12px; }
  .channel > .pfl { display: grid; place-content: center; }
  .knobs { display: grid; gap: 0; align-content: start; }
  .short .knobs { grid-template-columns: auto auto; column-gap: 6px; }
  .short .knobs > :global(:is(:nth-child(2), :nth-child(3), :nth-child(4))) { grid-column: 2; }
  .short .knobs > :global(:nth-child(1)) { grid-area: 1 / 1; }
  .short .knobs > :global(:nth-child(5)) { grid-area: 3 / 1; }
  .level { display: flex; gap: 5px; }
  .vu { width: 6px; margin: 8px 0; border-radius: 3px; overflow: hidden; background: var(--well); }
  .vu i { display: block; height: 100%; background: linear-gradient(0deg, var(--vu) 60%, var(--vu-warn) 85%, var(--vu-bad) 97%); }
  .master { display: grid; gap: 4px; align-content: center; }
  .flat .master { grid-auto-flow: column; gap: 10px; }
</style>

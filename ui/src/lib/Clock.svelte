<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import Bpm from './Bpm.svelte'
  import { DECKS } from './layout.svelte'

  const k = $derived(app.frame.clock)
  const runs = $derived(k.leads || (app.frame.leader !== null && app.frame.decks[app.frame.leader as 0].playing))
  const now = $derived(runs ? Math.floor(k.beat) : -1)

  function set(bpm: number) {
    app.press(`clock.bpm.${bpm}`)
    const on = DECKS.filter((d) => app.frame.decks[d].playing)
    if (on.length && on.every((d) => app.snap.decks[d].controls.sync.mode === 'off')) app.toast('The clock is the master now. Turn Sync on for the decks that should follow it.')
  }
</script>

<div class={['clock', { leads: k.leads }]} role="group" aria-label="Clock">
  <div class="beats" aria-hidden="true">
    {#each { length: k.beats }, i (i)}<i class={{ first: i === 0, now: i === now }}></i>{/each}
  </div>
  <div class="bpm"><Bpm track={0} shown={k.bpm ? k.bpm.toFixed(1) : ''} own={k.bpm || null} onset={set} label="BPM of the clock"
    hint={k.leads ? 'Click to type the tempo of the clock' : 'Tempo of the master deck. Type another one and the clock becomes the master.'} /></div>
  <span>BPM</span>
  <button class={{ on: k.leads }} {@attach act('clock.leader')} aria-pressed={k.leads}
    title={k.leads ? 'Master: decks with Sync on follow the clock. Press to give the lead back to a deck.' : 'Make the clock the master. Decks with Sync on follow it.'}>Master</button>
</div>

<style>
  .clock { flex: none; display: flex; align-items: center; gap: 6px; padding: 2px 3px 2px 10px; background: var(--well); border: 1px solid var(--line); border-radius: var(--radius); }
  .leads { border-color: var(--shared); }
  .beats { display: flex; gap: 4px; }
  .beats i { width: 7px; height: 7px; border-radius: 50%; background: var(--line-strong); }
  .beats .now { background: var(--text); }
  .beats .first.now { background: var(--shared); }
  .bpm { width: 58px; font-size: 18px; font-weight: 600; }
  span { color: var(--muted); font-size: 11px; margin-right: 4px; }
  button { min-height: 24px; padding: 2px 8px; font-size: 12px; }
  @media (max-width: 1300px) { span { display: none; } }
</style>

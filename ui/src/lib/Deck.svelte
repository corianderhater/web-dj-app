<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import Art from './Art.svelte'
  import Bpm from './Bpm.svelte'
  import { drag } from './drag.svelte'
  import Fader from './Fader.svelte'
  import Fx from './Fx.svelte'
  import { FX } from './fx'
  import { FRACTIONS, amount, clock, meterName, sharedBeats } from './format'
  import { layout, type Section } from './layout.svelte'
  import MeterPicker from './MeterPicker.svelte'
  import Overview from './Overview.svelte'
  import PlayCue from './PlayCue.svelte'
  import type { Cue, DeckId, GridSection, Meter } from './types'

  let { d }: { d: DeckId } = $props()
  const shows = (s: Section) => layout.shows(s)
  const rows = $derived(layout.rows)
  const id = $derived(`deck${d + 1}`)
  const view = $derived(app.snap.decks[d])
  const c = $derived(view.controls)
  const t = $derived(view.track)
  const st = $derived(app.frame.decks[d])
  const leads = $derived(app.frame.leader === d)
  const waits = $derived(app.frame.next_leader === d)
  const color = $derived(`var(--deck${d + 1})`)

  // The section under the playhead decides what "beat" and "bar" mean here.
  const sectionOf = (i: DeckId): GridSection | undefined => {
    const all = app.snap.decks[i].track?.grid.sections
    return all?.findLast((s) => s.start <= app.frame.decks[i].position + 0.01) ?? all?.[0]
  }
  const section = $derived(sectionOf(d))
  const rate = $derived(st.playing && st.rate > 0 ? st.rate : c.rate)
  const bpm = $derived(section ? section.bpm * rate : 0)
  const percent = $derived((rate - 1) * 100)
  const loopBeats = $derived(st.loop_active && section ? ((st.loop_end - st.loop_start) * section.bpm) / 60 : 0)

  let unit = $state<'beats' | 'bars'>('beats')
  let picker = $state(false)
  let gridTools = $state(false)
  const inUnit = $derived(unit === 'beats' ? loopBeats : loopBeats / (section?.meter.beats ?? 4))
  const same = (a: number, b: number) => Math.abs(a - b) < 0.02

  const cue = (n: number): Cue | undefined => t?.cues.find((q) => typeof q.kind === 'object' && q.kind.hot === n)
  const syncName = $derived(c.sync.mode === 'ratio' ? `${c.sync.ratio.num}:${c.sync.ratio.den}` : c.sync.mode)
  const leading = $derived.by((): Meter | undefined => {
    const k = app.frame.clock
    if (k.leads) return { beats: k.beats, unit: 4, grouping: [] }
    return app.frame.leader === null || leads ? undefined : sectionOf(app.frame.leader as DeckId)?.meter
  })
  // How often the bars of this deck and the master start together.
  const meet = $derived(c.sync.mode === 'bar' && section && leading ? sharedBeats(leading, section.meter, st.ratio) : 0)
  const syncTitle = $derived(meet ? `Bars meet every ${meet} beats of the master` : 'Follow the master: same tempo, bars start together')
</script>

{#snippet units()}
  <div class="seg" role="group" aria-label="Unit of loops and jumps">
    <button class={{ on: unit === 'beats' }} onclick={() => (unit = 'beats')}>Beats</button>
    <button class={{ on: unit === 'bars' }} onclick={() => (unit = 'bars')}>Bars</button>
  </div>
{/snippet}

{#snippet master()}
  <button class={['master', { on: leads, waits }]} {@attach act(`${id}.leader`)} aria-pressed={leads}
    title={leads ? 'Master: decks with Sync on follow this one' : waits ? 'Becomes the master when it plays. Press again to cancel.' : 'Make this the master deck. Decks with Sync on follow it.'}>Master</button>
{/snippet}

<section class={['deck', { taking: drag.track !== null, over: drag.over === d }]} style:--accent={color} aria-label="Deck {d + 1}" {...drag.target(d)}>
  <div class="head">
    <div class="num">{d + 1}</div>
    {#if t}<Art id={t.row.id} size={34} />{/if}
    <div class="title">
      <b title={t?.row.path}>{view.loading ? 'Loading…' : (t?.row.title ?? 'Empty deck')}</b>
      <span>{t?.row.artist || (t ? ' ' : 'Drag a track here or double-click it')}</span>
    </div>
    <div class="fact"><b>{t ? clock(st.position, true) : '–'}</b><span>{t ? clock(st.position - t.duration) : ' '}</span></div>
    <div class="fact"><b>{t?.row.camelot ?? '–'}</b><span>{t?.row.key ?? ' '}</span></div>
    <div class="fact bpm">
      <b><Bpm track={t?.row.id} shown={bpm ? bpm.toFixed(1) : ''} own={section?.bpm} onset={(bpm) => app.grid(d, { op: 'bpm', bpm })} /></b>
      <span>{section ? (section.meter.unit === 8 ? '♪' : '♩') : ''} {percent >= 0 ? '+' : ''}{percent.toFixed(2)}%</span>
    </div>
    <div class="meterbox">
      <button class={['meterbtn', { check: t?.check_meter }]} disabled={!section} onclick={() => (picker = !picker)} title={t?.check_meter ? 'Not sure about the meter. Please check.' : 'Meter'}>
        {section ? meterName(section.meter) : '–'}{t?.check_meter ? ' ?' : ''}
        <small>{section?.meter.grouping.join('+') || (t && t.grid.sections.some((s) => meterName(s.meter) !== meterName(section!.meter)) ? 'changes' : ' ')}</small>
      </button>
      {#if picker}
        <MeterPicker current={section?.meter} fromHere onclose={() => (picker = false)}
          onpick={(meter, from_here) => { picker = false; void app.grid(d, { op: 'meter', meter, from_here }) }} />
      {/if}
    </div>
    <button class="plain eject" {@attach act(`${id}.eject`)} disabled={!t} aria-label="Eject" title="Eject">⏏</button>
  </div>

  <Overview {d} />

  {#if rows || shows('tempo')}
  <div class={['body', { short: layout.short }]}>
    {#if rows}
    <div class="left">
      {#if shows('cues')}
      <div class="pads">
        {#each Array.from({ length: 8 }, (_, i) => i) as n (n)}
          {const q = $derived(cue(n))}
          <div class={['pad', { set: q }]} style:--pad={q ? `rgb(${q.color.join()})` : 'var(--line-strong)'}>
            <button {@attach act(`${id}.hotcue.${n + 1}`)} disabled={!t} aria-label={q ? `Hot cue ${n + 1} at ${clock(q.time)}` : `Set hot cue ${n + 1}`}>
              <b>{n + 1}</b>{q ? (q.label || (q.loop_end ? 'loop' : clock(q.time))) : ''}
            </button>
            {#if q}<button class="x" aria-label="Clear hot cue {n + 1}" {@attach act(`${id}.hotcue.${n + 1}.clear`)}>✕</button>{/if}
          </div>
        {/each}
      </div>
      {/if}

      {#if shows('loops')}
      <div class="loops">
        {@render units()}
        {#each app.snap.settings.loop_buttons as n (n)}
          <button class={{ on: st.loop_active && same(inUnit, n) }} {@attach act(`${id}.loop.${unit}.${n}`)} disabled={!t}>{amount(n)}</button>
        {/each}
      </div>
      <div class="loops">
        {#each FRACTIONS.slice(0, 5) as [n, name] (name)}
          <button class={{ on: st.loop_active && same(loopBeats, n) }} {@attach act(`${id}.loop.beats.${name}`)} disabled={!t}>{name}</button>
        {/each}
        <i></i>
        <button {@attach act(`${id}.loop.halve`)} disabled={!t} title="Halve the loop">÷2</button>
        <button {@attach act(`${id}.loop.double`)} disabled={!t} title="Double the loop">×2</button>
        <button {@attach act(`${id}.loop.shorter.${unit === 'beats' ? 'beat' : 'bar'}`)} disabled={!t} title="One {unit === 'beats' ? 'beat' : 'bar'} shorter">−1</button>
        <button {@attach act(`${id}.loop.longer.${unit === 'beats' ? 'beat' : 'bar'}`)} disabled={!t} title="One {unit === 'beats' ? 'beat' : 'bar'} longer">+1</button>
        <i></i>
        <button {@attach act(`${id}.loop.in`)} disabled={!t}>In</button>
        <button {@attach act(`${id}.loop.out`)} disabled={!t}>Out</button>
        <button class={{ on: st.loop_active }} {@attach act(`${id}.loop.toggle`)} disabled={!t}>Loop</button>
      </div>
      {/if}
      {#if shows('jump') || shows('grid')}
      <div class="loops">
        {#if shows('jump')}
        {#if !shows('loops')}{@render units()}{/if}
        <span class="lbl">Jump</span>
        {#each [-4, -1, 1, 4] as n (n)}
          <button {@attach act(`${id}.jump.${unit}.${n}`)} disabled={!t} title="Jump {n} {unit}">{n > 0 ? `+${n}` : `−${-n}`}</button>
        {/each}
        <i></i>
        {/if}
        {#if shows('grid')}
        <button class={{ on: gridTools }} onclick={() => (gridTools = !gridTools)} disabled={!section} aria-expanded={gridTools}>Edit grid</button>
        <button {@attach act(`${id}.grid.downbeat`)} disabled={!section} title="The beat you hear now is beat 1">This is beat 1</button>
        {/if}
      </div>
      {/if}
      {#if gridTools && section && shows('grid')}
        <div class="loops">
          <button onclick={() => app.grid(d, { op: 'shift', seconds: -0.005 })} title="5 ms earlier">◂ grid</button>
          <button onclick={() => app.grid(d, { op: 'shift', seconds: 0.005 })} title="5 ms later">grid ▸</button>
          <button onclick={() => app.grid(d, { op: 'scale', factor: 0.5 })} title="Half as many beats">½ tempo</button>
          <button onclick={() => app.grid(d, { op: 'scale', factor: 2 })} title="Twice as many beats">2× tempo</button>
          <label class="lbl">BPM <input type="number" step="0.01" value={section.bpm.toFixed(2)} onchange={(e) => app.grid(d, { op: 'bpm', bpm: e.currentTarget.valueAsNumber || 0 })} /></label>
          <button disabled={!t?.can_undo} onclick={() => app.grid(d, { op: 'undo' })}>Undo</button>
          <button disabled={t?.source !== 'user'} onclick={() => app.grid(d, { op: 'reset' })} title="Back to the automatic or Rekordbox grid">Reset</button>
        </div>
      {/if}

      {#if shows('fx')}
      {#each c.fx as _, u (u)}<Fx {d} unit={u} />{/each}
      {/if}
    </div>
    {/if}

    {#if shows('tempo')}
    <div class="right">
      <div class="tempo">
        <Fader label="Tempo (double-click: original)" action="{id}.pitch" value={c.pitch} horizontal={layout.short} center reset={0.5} {color} />
        <small>±{Math.round(c.pitch_range * 100)}%</small>
      </div>
      <div class="col">
        {@render master()}
        <button class={{ on: c.sync.mode !== 'off' }} {@attach act(`${id}.sync`)} title={syncTitle}>Sync{meet ? ` ${meet}` : ''}</button>
        <select value={syncName} onchange={(e) => app.press(`${id}.sync.${e.currentTarget.value}`)} aria-label="Sync mode">
          <option value="off">Off</option><option value="beat">Beat</option><option value="bar">Bar</option>
          <option value="3:2">3:2</option><option value="2:3">2:3</option><option value="4:3">4:3</option><option value="3:4">3:4</option>
        </select>
        <button class={{ on: c.keylock }} {@attach act(`${id}.keylock`)} title="Keep the key when the tempo changes">Key lock</button>
        <button class={{ on: c.quantise }} {@attach act(`${id}.quantise`)} title="Cues and loops snap to the beat">Snap</button>
        <div class="two">
          <button {@attach act(`${id}.nudge.down`)} aria-label="Slow down while held">−</button>
          <button {@attach act(`${id}.nudge.up`)} aria-label="Speed up while held">+</button>
        </div>
      </div>
    </div>
    {/if}
  </div>
  {/if}

  <div class="transport">
    <PlayCue {d} />
    {#if !shows('tempo')}{@render master()}{/if}
    <!-- What is still running in a hidden section can be seen and stopped here. -->
    {#if st.loop_active && !shows('loops')}<button class="on" {@attach act(`${id}.loop.toggle`)} title="Leave the loop">Loop</button>{/if}
    {#each c.fx as fx, u (u)}
      {#if fx.on && !shows('fx')}<button class="on" {@attach act(`${id}.fx${u ? u + 1 : ''}.on`)} title="Turn the effect off">{FX[fx.kind as keyof typeof FX].name}</button>{/if}
    {/each}
    {#if c.sync.mode !== 'off' && !shows('tempo')}<button class="on" {@attach act(`${id}.sync`)} title={meet ? `${syncTitle}. Press to turn sync off.` : 'Turn sync off'}>Sync{meet ? ` ${meet}` : ''}</button>{/if}
  </div>
</section>

<style>
  .deck { position: relative; display: flex; flex-direction: column; gap: 6px; padding: 6px 10px 8px; background: var(--texture) var(--panel); min-width: 0; }
  /* Disabled buttons and number fields would not let a dragged track through. */
  .taking :global(*) { pointer-events: none; }
  .over::after { content: ''; position: absolute; inset: 0; z-index: 5; pointer-events: none; border: 2px solid var(--accent); background: color-mix(in srgb, var(--accent) 14%, transparent); }
  .deck :is(.body, .head) :is(button, select, input) { min-height: 24px; font-size: 12px; }
  /* In decks that are cut short, the title and the play button stay while the rest scrolls. */
  :global(.decks.cut) :is(.head, .transport) { position: sticky; background: var(--texture) var(--panel); }
  :global(.decks.cut) .head { top: 32px; z-index: 3; margin-top: -6px; padding-block: 6px 4px; }
  :global(.decks.cut) .transport { bottom: 0; z-index: 2; margin-bottom: -8px; padding-block: 4px 8px; }
  .head { display: flex; align-items: center; gap: 12px; min-width: 0; }
  .num { width: 26px; height: 26px; border-radius: 6px; display: grid; place-content: center; background: var(--accent); color: var(--on-accent); font-weight: 700; flex: none; }
  .title { flex: 1; min-width: 0; display: grid; }
  .title b, .title span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .title b { font: 600 15px/1.35 var(--title); }
  .title span, .fact span { color: var(--muted); font-size: 12px; min-height: 16px; }
  .fact { display: grid; text-align: right; min-width: 38px; white-space: pre; }
  .fact b { font-size: 16px; font-weight: 600; }
  .bpm { flex: none; width: 74px; grid-template-columns: minmax(0, 1fr); }
  .meterbox { position: relative; }
  .meterbox :global(.popover) { right: 0; top: calc(100% + 4px); }
  .deck .head .meterbtn { display: grid; min-width: 62px; line-height: 1.1; font-size: 15px; font-weight: 600; padding: 2px 8px; white-space: pre; }
  .deck .head .eject { padding: 0 5px; margin-left: -6px; font-size: 14px; color: var(--muted); }
  .meterbtn small { font-size: 10.5px; font-weight: 400; color: var(--muted); }
  .meterbtn.check { border-color: var(--warn); color: var(--warn-text); }
  .body { display: flex; gap: 10px; min-width: 0; }
  .left { flex: 1; min-width: 0; display: grid; grid-template-columns: minmax(0, 1fr); gap: 4px; align-content: start; }
  .pads { display: grid; grid-template-columns: repeat(8, minmax(0, 1fr)); gap: 4px; }
  .pad { position: relative; }
  .deck .pad > button:first-child { width: 100%; height: 32px; padding: 1px 3px; display: grid; justify-items: center; align-content: center; font-size: 10.5px; line-height: 1.15; border-bottom: 2px solid var(--pad); overflow: hidden; }
  .pad.set > button:first-child { background: color-mix(in srgb, var(--pad) 24%, var(--raised)); }
  .deck .pad .x { position: absolute; top: 1px; right: 1px; min-height: 0; padding: 1px 4px; font-size: 9px; background: none; border: 0; color: var(--muted); opacity: 0; }
  .deck .pad:hover .x, .deck .pad .x:focus-visible { opacity: 1; }
  .loops { display: flex; gap: 3px; align-items: center; flex-wrap: wrap; }
  .loops > button { min-width: 27px; padding: 2px 5px; }
  .loops i { width: 3px; }
  .lbl { color: var(--muted); }
  .lbl input { width: 76px; }
  .seg { display: flex; margin-right: 4px; }
  .seg button { border-radius: var(--radius) 0 0 var(--radius); padding: 2px 6px; }
  .seg button + button { border-radius: 0 var(--radius) var(--radius) 0; border-left: 0; }
  .seg .on { background: var(--pressed); color: var(--text); }
  .master.waits { border-color: var(--accent); border-style: dashed; }
  .right { display: flex; flex: none; gap: 6px; }
  .tempo { display: grid; grid-template-rows: 1fr auto; justify-items: center; color: var(--muted); }
  .col { display: grid; gap: 4px; align-content: start; width: 74px; }
  .col button, .col select { padding-inline: 4px; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 4px; }
  .transport { display: flex; align-items: center; gap: 8px; }
  /* A low deck has no height for a tempo fader, so it lies in a row of its own. */
  .body.short { flex-direction: column; gap: 4px; }
  .short .left { flex: none; }
  .short .right { flex-wrap: wrap; align-items: center; gap: 2px 8px; }
  .short .tempo { flex: 1 1 170px; grid-template: auto / minmax(0, 1fr) auto; align-items: center; gap: 4px; }
  .short .col { flex: 0 1 auto; grid-template-columns: repeat(6, auto); width: auto; }
</style>

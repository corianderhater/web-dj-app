<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import Clock from './Clock.svelte'
  import { web } from './device'
  import { base, bytes, long, loudness } from './format'
  import HeadphonesIcon from './HeadphonesIcon.svelte'
  import Knob from './Knob.svelte'
  import { layout } from './layout.svelte'
  import { preview } from './preview.svelte'
  import { reactive } from '../web/reactive.svelte'

  let { onsettings }: { onsettings: () => void } = $props()

  const rec = $derived(app.snap.recording)
  const s = $derived(app.snap.settings)
  const m = $derived(app.snap.mixer)
  const out = $derived(app.snap.output)
  const sep = $derived(app.snap.default_record_dir.includes('\\') ? '\\' : '/')
  const targets = $derived.by(() => {
    const t = [{ dir: '', name: 'This laptop' }]
    for (const d of app.snap.devices.filter((d) => d.removable)) {
      const root = d.root.endsWith(sep) ? d.root : d.root + sep
      t.push({ dir: `${root}Recordings`, name: `${d.name || 'USB stick'} (${d.root}), ${bytes(d.free)} free` })
    }
    if (s.record_dir && !t.some((x) => x.dir === s.record_dir)) t.push({ dir: s.record_dir, name: base(s.record_dir) })
    return t
  })
  const modes = [
    { key: 'preview', name: 'Preview', title: 'Browse, listen and prepare playlists' },
    { key: 'performance', name: 'Performance', title: 'The decks and the mixer' },
  ] as const
  const load = $derived(Math.round(app.frame.load * 100))
</script>

<header>
  <div class="side">
  <!-- A click must not take the focus: the keyboard plays the decks. -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="modes" role="group" aria-label="Mode" onmousedown={(e) => e.preventDefault()}>
    {#each modes as m (m.key)}
      <button class="plain" aria-pressed={layout.mode === m.key} title={m.title} onclick={() => { preview.release(); layout.setMode(m.key) }}>{m.name}</button>
    {/each}
  </div>
  <div class={['rec', { running: rec }]}>
    <button class={['recbtn', { on: rec }]} {@attach act('record.toggle')} aria-pressed={!!rec}>
      <i></i>{rec ? 'Stop' : 'Record'}
    </button>
    {#if rec}
      <button class={{ on: rec.paused }} {@attach act('record.pause')} aria-pressed={rec.paused}>Pause</button>
      <b class="time">{long(app.frame.recorded ?? 0)}</b>
      <span title={rec.file}>{bytes(rec.bytes)} · {rec.tracks} {rec.tracks === 1 ? 'track' : 'tracks'}{rec.free !== null ? ` · ${bytes(rec.free)} free` : ''}</span>
    {:else}
      {#if web}
        <button title="Download or delete what you have recorded" onclick={() => (reactive.listing = true)}>Recordings</button>
      {:else}<label>to
        <select value={s.record_dir ?? ''} onchange={(e) => app.saveSettings({ record_dir: e.currentTarget.value || null })}>
          {#each targets as t (t.dir)}<option value={t.dir}>{t.name}</option>{/each}
        </select>
      </label>{/if}
      {#if app.snap.mix}
        <button class={{ on: app.mixOpen }} aria-pressed={app.mixOpen} title="What was played in the last recording" onclick={() => (app.mixOpen = !app.mixOpen)}>Last mix</button>
      {/if}
    {/if}
  </div>
  </div>
  {#if layout.mode === 'performance'}<Clock />{/if}
  <div class="side end">
  {#if load > 60}<span class="load" title="Share of the time the sound engine has for each buffer">CPU {load}%</span>{/if}
  <div class="meter" role="img" aria-label="Master level">
    {#each app.frame.master as v, i (i)}<div><i style:clip-path="inset(0 {100 - loudness(v) * 100}% 0 0)"></i></div>{/each}
  </div>
  <div class="volumes">
    <Knob label="Master" action="mixer.master" value={m.master} size={30} reset={0.8} beside />
    <Knob label="Headphone volume" action="mixer.cuelevel" value={m.cue_level} size={30} reset={0.8} beside>
      {#snippet icon()}<HeadphonesIcon size={14} />{/snippet}
    </Knob>
    <Knob label="Cue/Mix" action="mixer.cuemix" value={m.cue_mix} size={30} reset={0} beside />
  </div>
  {#if out.error}
    <button class="bad" onclick={onsettings} title={out.error}>{out.status ? 'Using the default output' : 'No sound output'}</button>
  {:else if out.status}
    <button class="plain out" onclick={onsettings} title="Sound output: {out.status.main}{out.status.cue ? `, headphones: ${out.status.cue}` : ''}">
      {out.status.main}{#if out.status.cue}<span> · headphones: {out.status.cue}</span>{/if}
    </button>
  {/if}
  <button class={{ on: app.learning }} style:--accent="var(--warn)" onclick={() => app.toggleLearn()} aria-pressed={!!app.learning}>MIDI learn</button>
  <button onclick={onsettings}>Settings</button>
  </div>
</header>

<style>
  header { display: flex; align-items: center; gap: 10px; padding: 6px 12px; background: var(--texture) var(--panel); border-bottom: 1px solid var(--line); min-width: 0; }
  .modes { display: flex; gap: 14px; margin-right: 10px; }
  .modes button { padding: 3px 0; border-radius: 0; color: var(--muted); border-bottom: 2px solid transparent; }
  .modes button:hover { background: none; color: var(--text); }
  .modes [aria-pressed='true'] { color: var(--text); font-weight: 600; border-bottom-color: var(--text); }
  /* Equal sides keep the clock in the middle for as long as both have room. */
  .side { flex: 1 1 0; display: flex; align-items: center; gap: 10px; }
  .side:not(.end) { min-width: 0; }
  .end { justify-content: flex-end; }
  .rec { display: flex; align-items: center; gap: 8px; min-width: 0; white-space: nowrap; color: var(--muted); }
  .rec label { display: flex; align-items: center; min-width: 0; }
  .rec select { max-width: 230px; min-width: 0; margin-left: 5px; }
  .rec span { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
  .recbtn { display: inline-flex; align-items: center; gap: 7px; --accent: var(--bad); }
  .recbtn i { width: 10px; height: 10px; border-radius: 50%; background: var(--bad); }
  .recbtn.on i { background: var(--on-accent); border-radius: 2px; }
  .time { color: var(--text); font-size: 15px; }
  .volumes { flex: none; display: flex; gap: 12px; }
  .meter { display: grid; gap: 3px; flex: none; width: 90px; }
  .meter div { height: 6px; border-radius: 3px; background: var(--well); overflow: hidden; }
  .meter i { display: block; height: 100%; background: linear-gradient(90deg, var(--vu) 50%, var(--vu-warn) 74%, var(--vu-bad) 95%); }
  /* Takes the room that is left, so that a long name cannot push the buttons off the screen. */
  .out { flex: 1 1 90px; width: 90px; text-align: right; color: var(--muted); max-width: 320px; overflow: hidden; text-overflow: ellipsis; }
  .bad { border-color: var(--bad); color: var(--bad-text); }
  .load { color: var(--warn-text); white-space: nowrap; }
</style>

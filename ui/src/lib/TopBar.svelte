<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import ButtonsMenu from './ButtonsMenu.svelte'
  import { base, bytes, long } from './format'
  import { layout } from './layout.svelte'
  import { preview } from './preview.svelte'

  let { onsettings }: { onsettings: () => void } = $props()

  const rec = $derived(app.snap.recording)
  const s = $derived(app.snap.settings)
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
  const db = (v: number) => Math.max(0, Math.min(1, 1 + Math.log10(Math.max(v, 1e-4)) / 2.4))
  const modes = [
    { key: 'preview', name: 'Preview', title: 'Browse, listen and prepare playlists' },
    { key: 'performance', name: 'Performance', title: 'Two decks and the mixer' },
  ] as const
  const load = $derived(Math.round(app.frame.load * 100))
</script>

<header>
  <strong>Offline DJ</strong>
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
      <label>to
        <select value={s.record_dir ?? ''} onchange={(e) => app.saveSettings({ record_dir: e.currentTarget.value || null })}>
          {#each targets as t (t.dir)}<option value={t.dir}>{t.name}</option>{/each}
        </select>
      </label>
      {#if app.snap.mix}
        <button class={{ on: app.mixOpen }} aria-pressed={app.mixOpen} title="What was played in the last recording" onclick={() => (app.mixOpen = !app.mixOpen)}>Last mix</button>
      {/if}
    {/if}
  </div>
  <div class="grow"></div>
  {#if load > 60}<span class="load" title="Share of the time the sound engine has for each buffer">CPU {load}%</span>{/if}
  <div class="meter" role="img" aria-label="Master level">
    {#each app.frame.master as v, i (i)}<div><i style:clip-path="inset(0 {100 - db(v) * 100}% 0 0)"></i></div>{/each}
  </div>
  {#if out.error}
    <button class="bad" onclick={onsettings} title={out.error}>{out.status ? 'Using the default output' : 'No sound output'}</button>
  {:else if out.status}
    <button class="plain out" onclick={onsettings} title="Sound output">
      {out.status.main}{#if out.status.cue}<span> · headphones: {out.status.cue}</span>{/if}
    </button>
  {/if}
  {#if layout.mode === 'performance'}<ButtonsMenu />{/if}
  <button class={{ on: app.learning }} style:--accent="var(--warn)" onclick={() => app.toggleLearn()} aria-pressed={!!app.learning}>MIDI learn</button>
  <button onclick={onsettings}>Settings</button>
</header>

<style>
  header { display: flex; align-items: center; gap: 10px; padding: 6px 12px; background: var(--texture) var(--panel); border-bottom: 1px solid var(--line); min-width: 0; }
  strong { letter-spacing: 0.01em; margin-right: 8px; white-space: nowrap; }
  .modes { display: flex; gap: 14px; margin-right: 10px; }
  .modes button { padding: 3px 0; border-radius: 0; color: var(--muted); border-bottom: 2px solid transparent; }
  .modes button:hover { background: none; color: var(--text); }
  .modes [aria-pressed='true'] { color: var(--text); font-weight: 600; border-bottom-color: var(--text); }
  .grow { flex: 1; }
  .rec { display: flex; align-items: center; gap: 8px; min-width: 0; white-space: nowrap; color: var(--muted); }
  .rec select { max-width: 230px; margin-left: 5px; }
  .recbtn { display: inline-flex; align-items: center; gap: 7px; --accent: var(--bad); }
  .recbtn i { width: 10px; height: 10px; border-radius: 50%; background: var(--bad); }
  .recbtn.on i { background: var(--on-accent); border-radius: 2px; }
  .time { color: var(--text); font-size: 15px; }
  .meter { display: grid; gap: 3px; width: 120px; }
  .meter div { height: 6px; border-radius: 3px; background: var(--well); overflow: hidden; }
  .meter i { display: block; height: 100%; background: linear-gradient(90deg, var(--vu) 60%, var(--vu-warn) 85%, var(--vu-bad) 97%); }
  .out { color: var(--muted); max-width: 320px; overflow: hidden; text-overflow: ellipsis; }
  .bad { border-color: var(--bad); color: var(--bad-text); }
  .load { color: var(--warn-text); white-space: nowrap; }
</style>

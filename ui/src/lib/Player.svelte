<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import Art from './Art.svelte'
  import Fader from './Fader.svelte'
  import { clock } from './format'
  import { outlines, preview } from './preview.svelte'
  import Strip from './Strip.svelte'

  const view = $derived(app.snap.decks[0])
  const t = $derived(view.track)
  const st = $derived(app.frame.decks[0])
  const length = $derived(t?.duration || 1)
  const id = $derived(t?.row.id)
  const columns = $derived(t?.columns)
  const cues = $derived(t?.cues.filter((c) => typeof c.kind === 'object') ?? [])
  const silent = $derived(!!t && st.playing && st.gain < 0.01)
  let line = $state.raw<Uint8Array>()

  $effect(() => {
    const n = id
    void columns
    if (n === undefined) return void (line = undefined)
    let here = true
    void outlines([n], 600).then((l) => { if (here) line = l })
    return () => (here = false)
  })
  function open() {
    app.set('deck1.fader', 1)
    app.set('mixer.crossfader', 0.5)
  }
</script>

<section class="player" aria-label="Preview player">
  <Art {id} size={84} />
  <div class="about">
    <b title={t?.row.path}>{view.loading ? 'Loading…' : (t?.row.title ?? 'Nothing chosen')}</b>
    <span>{t?.row.artist || (t ? '' : 'Click a waveform in the list to listen')}</span>
    <div class="transport">
      <button class={['play', { on: st.playing }]} {@attach act('deck1.play')} disabled={!t} aria-pressed={st.playing}>{st.playing ? 'Pause' : 'Play'}</button>
      <button {@attach act('deck1.cue')} disabled={!t}>Cue</button>
    </div>
  </div>
  <div class="wave">
    <div class="line">
      <Strip {line} at={st.position / length} bar={2} label="Outline of the track" onseek={(x) => { if (id !== undefined) void preview.play(id, x) }} />
      {#each cues as c (typeof c.kind === 'object' && c.kind.hot)}<i style:left="{(c.time / length) * 100}%" style:background="rgb({c.color.join()})"></i>{/each}
      {#if t}<i class="now" style:left="{Math.min(100, (st.position / length) * 100)}%"></i>{/if}
    </div>
    <div class="times">
      <span>{t ? clock(st.position) : '–'}</span>
      {#if silent}<span class="warn">Deck 1 is closed in the mixer. <button onclick={open}>Open it</button></span>{/if}
      <span>{t ? clock(st.position - t.duration) : '–'}</span>
    </div>
  </div>
  <dl>
    <div><dt>BPM</dt><dd>{t?.row.bpm?.toFixed(1) ?? '–'}</dd></div>
    <div><dt>Key</dt><dd>{t?.row.camelot ?? '–'}</dd></div>
    <div><dt>Meter</dt><dd>{t?.row.meter ?? '–'}</dd></div>
  </dl>
  <div class="volume"><small>Volume</small><Fader label="Volume of the preview (deck 1)" action="deck1.fader" value={view.controls.fader} horizontal reset={1} color="var(--deck1)" /></div>
</section>

<style>
  .player { display: grid; grid-template-columns: auto minmax(150px, 260px) minmax(0, 1fr) auto 120px; gap: 20px; align-items: center; padding: 14px 16px; background: var(--texture) var(--panel); border-bottom: 1px solid var(--line); }
  .about { display: grid; gap: 1px; min-width: 0; }
  .about b, .about > span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-height: 18px; }
  .about b { font: 600 15px/1.35 var(--title); }
  .about > span { color: var(--muted); }
  .transport { display: flex; gap: 6px; margin-top: 8px; }
  .play { min-width: 74px; font-weight: 600; --accent: var(--deck1); }
  .wave { display: grid; gap: 4px; min-width: 0; }
  .line { position: relative; height: 62px; }
  .line i { position: absolute; top: 0; width: 2px; height: 9px; margin-left: -1px; pointer-events: none; }
  .line .now { height: 100%; width: 1px; background: var(--text); }
  .times { display: flex; justify-content: space-between; align-items: center; gap: 12px; color: var(--muted); font-size: 12px; min-height: 22px; }
  .times button { min-height: 20px; padding: 0 7px; }
  .warn { color: var(--warn-text); }
  dl { display: flex; gap: 18px; margin: 0; }
  dl div { min-width: 40px; }
  dt, small { font-size: 10.5px; color: var(--muted); }
  dd { margin: 2px 0 0; font-size: 17px; }
</style>

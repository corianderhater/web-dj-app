<script lang="ts">
  import { onMount } from 'svelte'
  import { app } from './app.svelte'
  import { amount } from './format'
  import { HELP } from './keys'
  import Convert from './Convert.svelte'
  import { ios, web } from './device'
  import { SECTIONS, layout } from './layout.svelte'
  import Shared from './Shared.svelte'
  import { THEMES, theme } from './theme.svelte'
  import OutputAccess from '../web/OutputAccess.svelte'
  import MidiAccess from '../web/MidiAccess.svelte'
  import type { AudioDevice, CueOutput, SoulseekSettings } from './types'

  let { onclose }: { onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let devices = $state.raw<AudioDevice[]>([])
  let taps = $state(0)
  let measured = $state<number | null>(null)
  let skipped = $state.raw<string[]>([])

  const s = $derived(app.snap.settings)
  const main = $derived(devices.find((d) => (s.output.main ? d.id === s.output.main : d.is_default)))
  const cueValue = $derived(s.output.cue.kind === 'device' ? s.output.cue.id : s.output.cue.kind)
  const gone = (id: string | null) => id !== null && devices.length > 0 && !devices.some((d) => d.id === id)

  onMount(() => {
    dialog.showModal()
    void refresh()
  })
  async function refresh() {
    devices = (await app.call<AudioDevice[]>('audio_devices')) ?? []
  }
  const soulseek = (part: Partial<SoulseekSettings>) => app.saveSettings({ soulseek: { ...s.soulseek, ...part } })
  /** Leaves out what cannot be in the name of a folder, as the download does. */
  function dayPrefix(input: HTMLInputElement) {
    input.value = input.value.replace(/[<>:"/\\|?*\p{Cc}]/gu, '').replace(/^[. ]+/, '').trimEnd()
    void soulseek({ day_prefix: input.value })
  }
  async function downloadsTo() {
    const folder = await app.call<string | null>('pick_folder')
    if (folder) await soulseek({ folder })
  }
  function setCue(v: string) {
    const cue: CueOutput = v === 'off' || v === 'channels34' ? { kind: v } : { kind: 'device', id: v }
    void app.saveSettings({ output: { ...s.output, cue } })
  }
  async function tap() {
    const r = await app.call<number | null>('calibration_tap', { reset: false })
    if (r === undefined) return
    taps++
    if (r !== null) measured = Math.round(Math.max(0, r - app.frame.latency_ms))
  }
  async function resetTaps() {
    ;[taps, measured] = [0, null]
    await app.call('calibration_tap', { reset: true })
  }
  function loops(text: string) {
    const v = text.split(/[ ,;]+/).filter(Boolean).map((x) => { const [a, b] = x.split('/').map(Number); return b ? a! / b : a! })
    const ok = v.filter((n) => Number.isFinite(n) && n > 0 && n <= 64)
    if (ok.length) void app.saveSettings({ loop_buttons: [...new Set(ok)].slice(0, 12) })
  }
  async function importMapping(port: string) {
    const r = await app.call<string[] | null>('midi_import', { port })
    if (!r) return
    skipped = r
    app.toast(r.length ? `Mapping loaded. ${r.length} controls could not be converted.` : 'Mapping loaded.')
  }
</script>

<dialog bind:this={dialog} {onclose} aria-labelledby="settings-title">
  <header><h2 id="settings-title">Settings</h2><button onclick={() => dialog.close()}>Close</button></header>
  <div class="content">
    <h3>Look</h3>
    <div class="looks" role="radiogroup" aria-label="Look">
      {#each THEMES as t (t.key)}
        <button class="plain" role="radio" aria-checked={theme.key === t.key} onclick={() => theme.set(t.key)}>
          <span class="swatch" data-theme={t.key} aria-hidden="true"><i></i><b></b><b></b></span>{t.name}
        </button>
      {/each}
    </div>

    <h3>Buttons on the decks</h3>
    <div class="sections" role="group" aria-label="Buttons on the decks">
      {#each SECTIONS as b (b.key)}
        <label><input type="checkbox" checked={layout.shows(b.key)} onchange={() => layout.toggle(b.key)} /> {b.name}</label>
      {/each}
      <button disabled={!layout.hidden.length} onclick={() => layout.showAll()}>Show all</button>
    </div>

    <h3>Sound</h3>
    <label for="main">Main output</label>
    <div>
      <select id="main" value={s.output.main ?? ''} onchange={(e) => app.saveSettings({ output: { ...s.output, main: e.currentTarget.value || null } })}>
        <option value="">System default</option>
        {#if gone(s.output.main)}<option value={s.output.main}>Not connected</option>{/if}
        {#each devices as d (d.id)}<option value={d.id}>{d.name} ({d.channels} ch, {d.sample_rate / 1000} kHz)</option>{/each}
      </select>
      <button onclick={refresh}>Refresh</button>
    </div>
    <label for="cue">Headphones</label>
    <select id="cue" value={cueValue} onchange={(e) => setCue(e.currentTarget.value)}>
      <option value="off">Off</option>
      <option value="channels34" disabled={(main?.channels ?? 0) < 4}>Channels 3/4 of the main output</option>
      {#if s.output.cue.kind === 'device' && gone(s.output.cue.id)}<option value={s.output.cue.id}>Not connected</option>{/if}
      {#each devices.filter((d) => d.id !== main?.id) as d (d.id)}<option value={d.id}>{d.name}</option>{/each}
    </select>
    {#if web}<OutputAccess ondone={refresh} />{/if}
    <label for="buffer">Buffer</label>
    <div>
      <select id="buffer" value={String(s.output.buffer)} onchange={(e) => app.saveSettings({ output: { ...s.output, buffer: Number(e.currentTarget.value) } })}>
        {#each [64, 128, 256, 512, 1024] as b (b)}<option value={String(b)}>{b} frames</option>{/each}
      </select>
      <span>{app.frame.latency_ms.toFixed(0)} ms to the speakers. Choose a larger buffer if the sound crackles.</span>
    </div>
    <label for="delay">Main output delay</label>
    <div>
      <input id="delay" type="range" min="0" max="500" step="1" value={s.main_delay_ms} onchange={(e) => app.saveSettings({ main_delay_ms: e.currentTarget.valueAsNumber })} />
      <b>{Math.round(s.main_delay_ms)} ms</b>
      <span>Delays the headphones to match slow speakers, such as Bluetooth.</span>
    </div>
    <span></span>
    <div>
      <button onpointerdown={tap}>Tap along{taps ? ` (${taps})` : ''}</button>
      <button disabled={!taps} onclick={resetTaps}>Start again</button>
      {#if measured !== null}
        <button class="primary" onclick={() => app.saveSettings({ main_delay_ms: measured! })}>Use {measured} ms</button>
      {/if}
      <span>Play a 4/4 track over the speakers and tap on the beat, at least 8 times. Then fine-tune by ear.</span>
    </div>

    <h3>Mixing</h3>
    <label for="range">Tempo range</label>
    <select id="range" value={String(s.pitch_range)} onchange={(e) => app.saveSettings({ pitch_range: Number(e.currentTarget.value) })}>
      {#each [0.06, 0.08, 0.1, 0.16, 0.25, 0.5] as r (r)}<option value={String(r)}>±{Math.round(r * 100)}%</option>{/each}
    </select>
    <label for="loops">Loop buttons</label>
    <div><input id="loops" type="text" value={s.loop_buttons.map(amount).join(', ')} onchange={(e) => loops(e.currentTarget.value)} /> <span>In beats or bars, up to 12</span></div>
    <span>Loudness</span>
    <label><input type="checkbox" checked={s.auto_gain} onchange={(e) => app.saveSettings({ auto_gain: e.currentTarget.checked })} /> Bring all tracks to the same loudness</label>
    <span>Crossfader</span>
    <label><input type="checkbox" checked={s.crossfader_cut} onchange={(e) => app.saveSettings({ crossfader_cut: e.currentTarget.checked })} /> Sharp curve for cutting</label>

    <h3>Library</h3>
    <span>Tempo of new tracks</span>
    <div>
      <input type="number" aria-label="Lowest BPM" min="40" max="200" value={s.min_bpm} onchange={(e) => app.saveSettings({ min_bpm: e.currentTarget.valueAsNumber || 70 })} /> to
      <input type="number" aria-label="Highest BPM" min="80" max="400" value={s.max_bpm} onchange={(e) => app.saveSettings({ max_bpm: e.currentTarget.valueAsNumber || 180 })} /> BPM
      <span>Used when the analysis has to choose between half and double tempo.</span>
    </div>
    <label for="mp3">Rekordbox MP3 grids</label>
    <div>
      <input id="mp3" type="number" step="1" value={s.rekordbox_mp3_offset_ms} onchange={(e) => app.saveSettings({ rekordbox_mp3_offset_ms: e.currentTarget.valueAsNumber || 0 })} /> ms
      <span>Shift, if grids on MP3s from a stick are all early or late by the same amount.</span>
    </div>

    {#if !web}
    <h3>Soulseek</h3>
    <span>Account</span>
    <div>
      {#if s.soulseek.username}{s.soulseek.username}{:else}<span>None yet. Connect from the library.</span>{/if}
      {#if s.soulseek.saved}<button onclick={() => app.call('soulseek_disconnect', { forget: true })}>Forget the password</button>{/if}
    </div>
    <span>Downloads go to</span>
    <div>
      <span class="path">{s.soulseek.folder ?? app.snap.default_download_dir}</span>
      <button onclick={downloadsTo}>Change…</button>
      {#if s.soulseek.folder}<button onclick={() => soulseek({ folder: null })}>Use the default</button>{/if}
    </div>
    <span>Dig sessions</span>
    <label><input type="checkbox" checked={s.soulseek.by_day} onchange={(e) => soulseek({ by_day: e.currentTarget.checked })} /> A new folder for each day</label>
    <label for="day-prefix">Folder name starts with</label>
    <div>
      <input id="day-prefix" type="text" maxlength="60" disabled={!s.soulseek.by_day} value={s.soulseek.day_prefix} onchange={(e) => dayPrefix(e.currentTarget)} />
      <span>Such as “{`${s.soulseek.day_prefix} 2026 12 25`.trim()}”. Used for new downloads.</span>
    </div>
    {#if !ios}
      <span>Format</span>
      <Convert />
    {/if}
    <span>You share</span>
    <Shared />
    <label for="port">Port</label>
    <div>
      <input id="port" type="number" min="1024" max="65535" value={s.soulseek.port} onchange={(e) => soulseek({ port: Math.min(65535, Math.max(1024, Math.round(e.currentTarget.valueAsNumber) || 2234)) })} />
      <span>More users can reach you if your router forwards it. Used from the next connection on.</span>
    </div>
    <span>Start</span>
    <label><input type="checkbox" disabled={!s.soulseek.saved} checked={s.soulseek.at_start} onchange={(e) => soulseek({ at_start: e.currentTarget.checked })} /> Connect when the app starts{s.soulseek.saved ? '' : ' (needs a remembered password)'}</label>
    {/if}

    <h3>Recording</h3>
    <label for="format">Format</label>
    <select id="format" value={s.record_format} onchange={(e) => app.saveSettings({ record_format: e.currentTarget.value as 'wav' | 'flac' })}>
      <option value="wav">WAV, 24 bit</option><option value="flac">FLAC, converted after the recording</option>
    </select>
    {#if !web}
      <span>Folder on this laptop</span>
      <span class="path">{app.snap.default_record_dir}</span>
    {/if}

    <h3>MIDI controllers</h3>
    {#if web}<MidiAccess />{/if}
    {#each app.snap.midi as p (p.name)}
      <span>{p.name}</span>
      <div><button onclick={() => importMapping(p.name)}>Load mapping…</button> <span>{p.bindings ? `${p.bindings} controls mapped` : 'Nothing mapped yet. Use MIDI learn or load a mapping.'}</span></div>
    {:else}
      <span></span><span>No controller connected. New ones show up here by themselves.</span>
    {/each}
    <span></span>
    <span>Mappings can be Mixxx .midi.xml files or this app’s .toml files. Controls that use Mixxx scripts are listed after loading, so that you can learn them by hand.</span>
    {#if skipped.length}
      <span></span>
      <details><summary>{skipped.length} controls not converted</summary><ul>{#each skipped as k (k)}<li>{k}</li>{/each}</ul></details>
    {/if}

    <h3>Keyboard</h3>
    {#each HELP as [k, what] (k)}<kbd>{k}</kbd><span>{what}</span>{/each}
  </div>
</dialog>

<style>
  header { display: flex; justify-content: space-between; align-items: center; padding: 12px 18px; border-bottom: 1px solid var(--line); position: sticky; top: 0; background: var(--pop); z-index: 1; }
  h2 { margin: 0; font-size: 17px; }
  .content { display: grid; grid-template-columns: 160px minmax(0, 1fr); gap: 9px 16px; padding: 4px 18px 20px; align-items: center; }
  h3 { grid-column: 1 / -1; margin: 14px 0 0; font-size: 13px; padding-bottom: 5px; border-bottom: 1px solid var(--line); }
  .content > label, .content > div > span, .content > span { color: var(--muted); }
  .content > div { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .content > .looks { grid-column: 1 / -1; display: grid; grid-template-columns: repeat(5, 1fr); gap: 6px; }
  .content > .sections { grid-column: 1 / -1; gap: 8px 18px; }
  .looks button { display: grid; gap: 5px; justify-items: center; padding: 6px; }
  .looks [aria-checked='true'] { border-color: var(--shared); background: var(--hover); font-weight: 600; }
  /* Each swatch carries its own theme, so it shows the real colours and texture. */
  .swatch { width: 100%; height: 52px; display: grid; grid-template: 1fr 14px / 1fr 1fr; gap: 6px; padding: 6px; border-radius: 5px; border: 1px solid var(--line-strong); background: var(--texture) var(--panel); }
  .swatch i { grid-column: 1 / -1; background: linear-gradient(90deg, var(--wave-low1) 0 30%, var(--wave-bg) 30% 70%, var(--wave-low2) 70%); border-radius: 2px; }
  .swatch b { background: var(--sheen-on) var(--deck1); border-radius: min(4px, var(--radius)); }
  .swatch b + b { background: var(--sheen-on) var(--deck2); }
  select { max-width: 420px; justify-self: start; }
  input[type='number'] { width: 76px; }
  input[type='range'] { width: 220px; padding: 0; }
  label:has(input) { display: flex; gap: 8px; align-items: center; color: var(--text); }
  kbd { font: inherit; font-weight: 600; }
  .path { overflow-wrap: anywhere; }
</style>

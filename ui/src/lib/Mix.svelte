<script lang="ts">
  import { app } from './app.svelte'
  import { base, long } from './format'
  import type { Mix, MixTrack } from './types'

  let { mix, onclose }: { mix: Mix; onclose: () => void } = $props()

  type Cell = string | number | null
  /** Always with hours, so that spreadsheets do not take minutes for hours. */
  const time = (s: number) => {
    const p = (n: number) => String(Math.floor(n) % 60).padStart(2, '0')
    return `${Math.floor(s / 3600)}:${p(s / 60)}:${p(s)}`
  }
  const COLUMNS: { id: string; name: string; right?: boolean; of: (t: MixTrack, i: number) => Cell }[] = [
    { id: 'number', name: '#', right: true, of: (_, i) => i + 1 },
    { id: 'start', name: 'Time', right: true, of: (t) => time(t.start) },
    { id: 'artist', name: 'Artist', of: (t) => t.artist },
    { id: 'title', name: 'Title', of: (t) => t.title },
    { id: 'album', name: 'Album', of: (t) => t.album },
    { id: 'genre', name: 'Genre', of: (t) => t.genre },
    { id: 'year', name: 'Year', right: true, of: (t) => t.year },
    { id: 'bpm', name: 'BPM', right: true, of: (t) => t.bpm && Math.round(t.bpm * 100) / 100 },
    { id: 'meter', name: 'Meter', of: (t) => t.meter },
    { id: 'key', name: 'Key', of: (t) => t.key },
    { id: 'camelot', name: 'Camelot', of: (t) => t.camelot },
    { id: 'length', name: 'Length', right: true, of: (t) => t.duration && time(t.duration) },
    { id: 'file', name: 'File', of: (t) => t.path },
  ]
  let chosen = $state((localStorage.getItem('mix-columns') ?? 'number,start,artist,title').split(','))
  $effect(() => localStorage.setItem('mix-columns', chosen.join()))
  const columns = $derived(COLUMNS.filter((c) => chosen.includes(c.id)))
  /** Unknown values are empty: no text, or 0 for a year or a length. */
  const rows = $derived(mix.tracks.map((t, i) => columns.map((c) => c.of(t, i) || null)))
  let saving = $state(false)

  const toggle = (id: string) => (chosen = chosen.includes(id) ? chosen.filter((c) => c !== id) : [...chosen, id])

  async function save(format: 'xlsx' | 'csv' | 'txt') {
    saving = true
    // The recorder has already written a plain track list under the title alone.
    const file = await app.call<string | null>('save_table', {
      name: `${mix.title} playlist`, dir: mix.dir, format, table: { header: columns.map((c) => c.name), rows },
    })
    saving = false
    if (file) app.toast(`Playlist saved: ${base(file)}`)
  }
</script>

<section class="mix" aria-labelledby="mix-title">
  <header>
    <h2 id="mix-title">{mix.title}</h2>
    <span class="muted">{mix.tracks.length} {mix.tracks.length === 1 ? 'track' : 'tracks'} · {long(mix.seconds)}</span>
    <div class="grow"></div>
    <span class="muted">Export to</span>
    <button class="primary" disabled={saving || !columns.length} onclick={() => save('xlsx')}>Excel</button>
    <button disabled={saving || !columns.length} onclick={() => save('csv')}>CSV</button>
    <button disabled={saving || !columns.length} onclick={() => save('txt')}>Text</button>
    <button class="plain" aria-label="Close the playlist" onclick={onclose}>✕</button>
  </header>
  <!-- Buttons, not checkboxes: a focused input would switch off the deck keys. -->
  <div class="columns" role="group" aria-label="Columns to export">
    <span class="muted">Columns</span>
    {#each COLUMNS as c (c.id)}
      <button class={{ on: chosen.includes(c.id) }} aria-pressed={chosen.includes(c.id)} onclick={() => toggle(c.id)}>{c.name}</button>
    {/each}
  </div>
  <div class="table">
    {#if columns.length}
      <table>
        <thead><tr>{#each columns as c (c.id)}<th class={{ right: c.right }}>{c.name}</th>{/each}</tr></thead>
        <tbody>
          {#each rows as row, i (i)}
            <tr>{#each row as cell, n (columns[n]!.id)}<td class={{ right: columns[n]!.right }} title={String(cell ?? '')}>{cell ?? ''}</td>{/each}</tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <p class="muted">Choose at least one column.</p>
    {/if}
  </div>
</section>

<style>
  .mix { display: flex; flex-direction: column; min-height: 0; min-width: 0; background: var(--sheet); border-top: 1px solid var(--line-strong); }
  header, .columns { display: flex; align-items: center; gap: 8px; padding: 6px 12px; }
  .columns { flex-wrap: wrap; gap: 5px; padding-top: 0; }
  h2 { margin: 0; font-size: 15px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .grow { flex: 1; }
  .muted { color: var(--muted); white-space: nowrap; }
  .table { flex: 1; min-height: 0; overflow: auto; padding: 0 12px 8px; }
  table { border-collapse: collapse; user-select: text; }
  th, td { padding: 4px 14px 4px 0; text-align: left; white-space: nowrap; max-width: 420px; overflow: hidden; text-overflow: ellipsis; }
  th { position: sticky; top: 0; background: var(--sheet); color: var(--muted); font-weight: 600; }
  td { border-top: 1px solid var(--line); }
  .right { text-align: right; }
</style>

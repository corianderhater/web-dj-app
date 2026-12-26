<script lang="ts">
  import { onMount } from 'svelte'
  import { app } from './app.svelte'
  import type { PlaylistFolder, PlaylistInfo } from './types'

  let { root, onclose }: { root: string; onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let lists = $state.raw<PlaylistInfo[]>([])
  let folders = $state.raw<PlaylistFolder[]>([])
  let chosen = $state<number[]>([])
  let aiff = $state(false)
  let sent = $state(false)

  const p = $derived(app.exporting)
  const r = $derived(sent ? app.report : null)
  const device = $derived(app.snap.devices.find((d) => d.root === root))
  const badFormat = $derived(device && !/^(fat|exfat|msdos|hfs|vfat)/i.test(device.file_system) ? device.file_system : '')

  onMount(() => {
    app.report = null
    dialog.showModal()
    void Promise.all([app.call<PlaylistFolder[]>('playlist_folders'), app.call<PlaylistInfo[]>('playlists')]).then(([f, l]) => {
      folders = f ?? []
      lists = (l ?? []).filter((x) => !x.device && x.tracks > 0)
    })
  })
  /** The playlists in a folder and the folders in it, in the order they are shown. */
  const inside = (folder: number | null): number[] =>
    [...folders.filter((f) => f.parent === folder).flatMap((f) => inside(f.id)), ...lists.filter((l) => l.folder === folder).map((l) => l.id)]
  function choose(ids: number[], on: boolean) {
    const rest = chosen.filter((id) => !ids.includes(id))
    chosen = on ? [...rest, ...ids] : rest
  }
  async function start() {
    app.report = null
    sent = true
    app.exporting = { done: 0, total: 1, current: 'Starting' }
    const to = root || (await app.call<string>('export_folder'))
    const ok = to && await app.call<null>('export', { root: to, playlists: inside(null).filter((id) => chosen.includes(id)), options: { flac_to_aiff: aiff } })
    if (!to || ok === undefined) [sent, app.exporting] = [false, null]
  }
</script>

{#snippet branch(folder: number | null, depth: number)}
  {#each folders.filter((f) => f.parent === folder) as f (f.id)}
    {const ids = $derived(inside(f.id))}
    {const on = $derived(ids.filter((id) => chosen.includes(id)).length)}
    {#if ids.length}
      <label style:padding-left="{depth * 20}px"><input type="checkbox" checked={on === ids.length} indeterminate={on > 0 && on < ids.length} onchange={(e) => choose(ids, e.currentTarget.checked)} /> <b>{f.name}</b></label>
      {@render branch(f.id, depth + 1)}
    {/if}
  {/each}
  {#each lists.filter((l) => l.folder === folder) as l (l.id)}
    <label style:padding-left="{depth * 20}px"><input type="checkbox" checked={chosen.includes(l.id)} onchange={(e) => choose([l.id], e.currentTarget.checked)} /> {l.name} <span class="muted">{l.tracks}</span></label>
  {/each}
{/snippet}

<dialog bind:this={dialog} {onclose} oncancel={(e) => { if (p) e.preventDefault() }} aria-labelledby="export-title">
  <h2 id="export-title">Export to {device?.name || root || 'a folder'}</h2>
  {#if p}
    <progress max={p.total || 1} value={p.done}></progress>
    <p class="current">{p.current}</p>
    <footer><button onclick={() => app.call('cancel_export')}>Cancel</button></footer>
  {:else if r}
    {#if r.error}
      <p class="bad">The export did not finish: {r.error}</p>
    {:else if r.report}
      <p>{r.report.playlists} {r.report.playlists === 1 ? 'playlist' : 'playlists'} with {r.report.tracks} tracks are {root ? 'on the stick' : 'in the folder'}. {r.report.copied} files copied, {r.report.already_there} were already there.</p>
      {#if r.report.problems.length}<h3 class="bad">Checks that failed</h3><ul>{#each r.report.problems as x, i (i)}<li>{x}</li>{/each}</ul>{/if}
      {#if r.report.notes.length}<h3>Good to know</h3><ul>{#each r.report.notes as x, i (i)}<li>{x}</li>{/each}</ul>{/if}
      {#if root}<p class="muted">Eject the stick before you unplug it.</p>
      {:else}<p class="muted">In the Files app, open Offline DJ, then Exports, and copy the newest folder to your cloud drive. On a computer, copy everything in it to the top level of an empty USB stick. A stick that already has a library would lose it.</p>{/if}
    {/if}
    <footer><button class="primary" onclick={() => dialog.close()}>Done</button></footer>
  {:else}
    {#if badFormat}<p class="bad">This stick is formatted as {badFormat}. CDJs need FAT32, and newer ones also read exFAT.</p>{/if}
    {#if lists.length}
      <p class="muted">Choose playlists, or a folder with all that is in it. {root ? 'Folders are made on the stick too. Music and playlists that are already there stay.' : 'Every export makes a new folder with a copy of the music.'}</p>
      <div class="lists">
        {@render branch(null, 0)}
      </div>
      <label><input type="checkbox" bind:checked={aiff} /> Convert FLAC to AIFF for players older than the CDJ-2000NXS2</label>
    {:else}
      <p>You have no playlists with tracks yet. Create one in the library first.</p>
    {/if}
    <footer><button onclick={() => dialog.close()}>Close</button><button class="primary" disabled={!chosen.length} onclick={start}>Export</button></footer>
  {/if}
</dialog>

<style>
  dialog { padding: 18px; width: min(560px, 94vw); }
  h2 { margin: 0 0 10px; font-size: 17px; }
  h3 { font-size: 13px; margin: 12px 0 4px; }
  ul { margin: 0; padding-left: 18px; max-height: 26vh; overflow-y: auto; }
  progress { width: 100%; accent-color: var(--shared); }
  .current { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--muted); }
  .lists { display: grid; max-height: 40vh; overflow-y: auto; margin: 8px 0 14px; padding: 6px 10px; background: var(--field); border-radius: 8px; }
  label { display: flex; align-items: center; gap: 8px; padding: 4px 0; }
  footer { display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px; }
  .muted { color: var(--muted); }
  .bad { color: var(--bad-text); }
</style>

<script lang="ts">
  import { onMount } from 'svelte'
  import { SvelteSet } from 'svelte/reactivity'
  import { invoke } from '@tauri-apps/api/core'
  import { app } from './app.svelte'
  import { bytes, clock, sound } from './format'
  import type { Hit } from './types'

  let { hit, onclose }: { hit: Hit; onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let files = $state.raw<Hit[] | null>(null)
  let error = $state('')
  /** Unchecked files. Everything else is wanted. */
  const off = new SvelteSet<string>()

  const under = (path: string) => path.slice(0, Math.max(path.lastIndexOf('\\'), path.lastIndexOf('/')))
  const mine = $derived(new Map(app.snap.soulseek.downloads.filter((d) => d.user === hit.user && d.state !== 'failed').map((d) => [d.path, d])))
  const open = $derived((files ?? []).filter((f) => !f.blocked && !mine.has(f.path)))
  const chosen = $derived(open.filter((f) => !off.has(f.path)))
  const size = $derived(chosen.reduce((n, f) => n + f.size, 0))

  onMount(() => {
    dialog.showModal()
    void load()
  })
  async function load() {
    error = ''
    try {
      files = await invoke<Hit[]>('soulseek_folder', { user: hit.user, path: hit.path })
    } catch (e) {
      error = String(e)
    }
  }
  function check(list: Hit[], on: boolean) {
    for (const f of list) {
      if (on) off.delete(f.path)
      else off.add(f.path)
    }
  }
  async function download() {
    const list = chosen
    dialog.close()
    for (const f of list) await app.call('soulseek_download', { user: f.user, path: f.path, size: f.size })
  }
</script>

<dialog bind:this={dialog} {onclose} aria-labelledby="folder-title">
  <h2 id="folder-title" title={under(hit.path)}>{hit.folder || 'Folder'}</h2>
  <p class="muted">Shared by {hit.user}</p>
  {#if error}
    <p class="bad" role="alert">{error}</p>
  {:else if !files}
    <p class="muted" role="status">Asking {hit.user} what is in this folder</p>
  {:else if !files.length}
    <p>There is no music in this folder that the app can play.</p>
  {:else}
    <label class="all">
      <input type="checkbox" disabled={!open.length} checked={open.length > 0 && chosen.length === open.length} indeterminate={chosen.length > 0 && chosen.length < open.length} onchange={(e) => check(open, e.currentTarget.checked)} />
      <span>All files</span><span class="muted">{chosen.length} of {files.length} chosen, {bytes(size)}</span>
    </label>
    <div class="files">
      {#each files as f, i (f.path)}
        {const d = $derived(mine.get(f.path))}
        {#if under(f.path) !== under(files[i - 1]?.path ?? hit.path)}<h3 title={under(f.path)}>{f.folder}</h3>{/if}
        <label class="file" title={f.blocked ? 'This computer cannot store a file with this name' : f.name}>
          <input type="checkbox" disabled={f.blocked || !!d} checked={!f.blocked && !d && !off.has(f.path)} onchange={(e) => check([f], e.currentTarget.checked)} />
          <span class={{ muted: f.blocked || d }}>{f.name}</span>
          <span class="muted">{f.blocked ? 'Cannot be saved' : d ? (d.state === 'done' ? 'In the library' : 'On its way') : sound(f)}</span>
          <span class="num">{f.seconds ? clock(f.seconds) : ''}</span>
          <span class="num">{bytes(f.size)}</span>
        </label>
      {/each}
    </div>
  {/if}
  <footer>
    <button onclick={() => dialog.close()}>Cancel</button>
    {#if error}<button class="primary" onclick={load}>Try again</button>
    {:else}<button class="primary" disabled={!chosen.length} onclick={download}>Download{chosen.length ? ` ${chosen.length} ${chosen.length === 1 ? 'file' : 'files'}` : ''}</button>{/if}
  </footer>
</dialog>

<style>
  dialog { padding: 18px; width: min(720px, 94vw); }
  h2 { margin: 0; font-size: 17px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  h3 { margin: 10px 0 2px; font-size: 13px; }
  p { margin: 4px 0 12px; }
  .all { display: flex; align-items: center; gap: 10px; padding: 0 10px; }
  .all .muted { margin-left: auto; }
  .files { max-height: 52vh; overflow-y: auto; margin-top: 8px; padding: 6px 10px; background: var(--field); border-radius: 8px; }
  .file { display: grid; grid-template-columns: auto minmax(0, 1fr) 110px 50px 62px; gap: 10px; align-items: center; min-height: 28px; }
  .file span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .num { text-align: right; }
  footer { display: flex; justify-content: flex-end; gap: 8px; margin-top: 16px; }
  .muted { color: var(--muted); }
  .bad { color: var(--bad-text); }
</style>

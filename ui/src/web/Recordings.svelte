<script lang="ts">
  import { onMount } from 'svelte'
  import { app } from '../lib/app.svelte'
  import { bytes } from '../lib/format'
  import { reactive } from './reactive.svelte'
  import { deleteRecording, recordings, takeRecording, type Recorded } from './storage'

  let { onclose }: { onclose: () => void } = $props()
  let dialog: HTMLDialogElement
  let list = $state.raw<Recorded[]>([])
  /** Deleting cannot be undone, so it takes a second click. */
  let sure = $state('')

  onMount(() => dialog.showModal())
  $effect(() => {
    void reactive.recordings
    void recordings().then((r) => (list = r))
  })
  async function remove(name: string) {
    if (sure !== name) {
      sure = name
      return
    }
    await deleteRecording(name).catch(() => app.toast(`${name} is still in use.`, true))
    reactive.recordings++
  }
</script>

<dialog bind:this={dialog} {onclose} aria-labelledby="recordings-title">
  <header><h2 id="recordings-title">Recordings</h2><button onclick={() => dialog.close()}>Close</button></header>
  <div class="content">
    <p>These are only in this browser. Download what you want to keep: clearing the browser’s data deletes them.</p>
    {#each list as r (r.name)}
      <div class="line">
        <span class="name">{r.name}</span><span class="muted">{bytes(r.size)}</span>
        <button class="primary" onclick={() => takeRecording(r.name).catch((e) => app.toast(String(e), true))}>Download</button>
        <button onclick={() => remove(r.name)}>{sure === r.name ? 'Really delete?' : 'Delete'}</button>
      </div>
    {:else}
      <p class="muted">Nothing here yet. Press Record at the top to record your mix.</p>
    {/each}
  </div>
</dialog>

<style>
  header { display: flex; justify-content: space-between; align-items: center; padding: 12px 18px; border-bottom: 1px solid var(--line); }
  h2 { margin: 0; font-size: 17px; }
  .content { padding: 14px 18px 20px; display: grid; gap: 10px; }
  p { margin: 0; }
  .line { display: flex; gap: 10px; align-items: center; }
  .name { flex: 1; overflow-wrap: anywhere; }
  .muted { color: var(--muted); }
</style>

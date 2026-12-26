<script lang="ts">
  import { app } from './app.svelte'

  const s = $derived(app.snap.settings.soulseek)
  const save = (share: string[]) => app.saveSettings({ soulseek: { ...s, share } })
  async function add() {
    const path = await app.call<string | null>('pick_folder')
    if (path && !s.share.includes(path)) await save([...s.share, path])
  }
</script>

<div class="shared">
  {#each s.share as f (f)}
    <div><span>{f}</span><button type="button" class="plain" aria-label="Stop sharing {f}" onclick={() => save(s.share.filter((x) => x !== f))}>✕</button></div>
  {/each}
  <button type="button" onclick={add}>Share a folder…</button>
  <p>
    {#if s.share.length}Anyone on Soulseek can download everything in these folders. Share only what you have the right to share.
    {:else}You share nothing. Some users only send files to people who share.{/if}
  </p>
</div>

<style>
  .shared { display: grid; gap: 4px; justify-items: start; }
  .shared div { display: flex; align-items: center; gap: 6px; }
  span { overflow-wrap: anywhere; }
  p { margin: 2px 0 0; color: var(--muted); }
</style>

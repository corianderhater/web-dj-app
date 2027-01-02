<script lang="ts">
  import { onMount } from 'svelte'
  import { app } from '../lib/app.svelte'
  import { askForDevices, canChooseDevices, devicesNamed } from './sound'

  let { ondone }: { ondone: () => void } = $props()
  let named = $state(true)
  onMount(async () => { named = await devicesNamed() })

  async function ask() {
    try {
      await askForDevices()
      named = true
      ondone()
    } catch {
      app.toast('The browser did not allow it. You can change that with the icon beside the address.', true)
    }
  }
</script>

{#if !canChooseDevices}
  <span></span><span>This browser plays only on the system’s own output. Chrome and Edge can use a second one for headphones.</span>
{:else if !named}
  <span></span>
  <div>
    <button onclick={ask}>Show all sound devices…</button>
    <span>The browser names them only to pages that may use the microphone, so it will ask about that. Nothing is listened to.</span>
  </div>
{/if}

<style>
  span { color: var(--muted); }
  div { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
</style>

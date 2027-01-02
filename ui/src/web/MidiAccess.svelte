<script lang="ts">
  import { app } from '../lib/app.svelte'
  import { connect, supported } from './midi'
  import { reactive } from './reactive.svelte'

  const ask = () => connect().catch(() => app.toast('The browser did not allow controllers. You can change that with the icon beside the address.', true))
</script>

{#if !supported}
  <span></span><span>This browser does not support controllers. Use Chrome or Edge on a computer.</span>
{:else if !reactive.midi}
  <span></span><div><button onclick={ask}>Connect controllers…</button></div>
{/if}

<style>
  span { color: var(--muted); }
</style>

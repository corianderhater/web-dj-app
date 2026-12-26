<script lang="ts">
  import { SECTIONS, layout } from './layout.svelte'

  let open = $state(false)
  let box: HTMLDivElement
</script>

<svelte:window onpointerdown={(e) => { if (!box.contains(e.target as Node)) open = false }} onkeydown={(e) => { if (e.key === 'Escape') open = false }} />

<!-- A click must not take the focus: the keyboard plays the decks. -->
<div class="buttons" bind:this={box} role="presentation" onmousedown={(e) => e.preventDefault()}>
  <button onclick={() => (open = !open)} aria-expanded={open} title="Choose which buttons are on screen">Buttons ▾</button>
  {#if open}
    <div class="popover" role="group" aria-label="Buttons on screen">
      {#each SECTIONS as s (s.key)}
        <button class="plain" role="switch" aria-checked={layout.shows(s.key)} onclick={() => layout.toggle(s.key)}>{s.name}<i></i></button>
      {/each}
      <hr />
      <button class="plain all" disabled={!layout.hidden.length} onclick={() => layout.showAll()}>Show all</button>
    </div>
  {/if}
</div>

<style>
  .buttons { position: relative; }
  .popover { right: 0; top: calc(100% + 5px); display: grid; gap: 1px; padding: 6px; min-width: 210px; }
  .popover button { display: flex; align-items: center; justify-content: space-between; gap: 18px; min-height: 32px; }
  [aria-checked='false'] { color: var(--muted); }
  i { position: relative; width: 32px; height: 18px; border-radius: 9px; background: var(--line-strong); }
  i::after { content: ''; position: absolute; left: 2px; top: 2px; width: 14px; height: 14px; border-radius: 50%; background: var(--text); transition: left 0.12s; }
  [aria-checked='true'] i { background: var(--shared); }
  [aria-checked='true'] i::after { left: 16px; background: var(--on-accent); }
  hr { width: 100%; border: 0; border-top: 1px solid var(--line); margin: 4px 0; }
</style>

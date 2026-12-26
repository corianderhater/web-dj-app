<script lang="ts">
  let { size = 16 }: { size?: number } = $props()
</script>

<svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
  <path d="M4 15v-2.5a8 8 0 0 1 16 0V15" />
  <path class="cup" d="M3 14.5h3.5a1 1 0 0 1 1 1V20a1 1 0 0 1-1 1H5a2 2 0 0 1-2-2zM21 14.5h-3.5a1 1 0 0 0-1 1V20a1 1 0 0 0 1 1H19a2 2 0 0 0 2-2z" />
</svg>

<style>
  svg { display: block; pointer-events: none; }
  path { fill: none; stroke: currentColor; stroke-width: 2.2; stroke-linecap: round; }
  .cup { fill: currentColor; stroke: none; }
</style>

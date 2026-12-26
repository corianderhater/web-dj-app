<script lang="ts">
  let { playing, size = 16 }: { playing: boolean; size?: number } = $props()
</script>

<svg viewBox="0 0 16 16" width={size} height={size} aria-hidden="true">
  <path d={playing ? 'M3.5 2.5h3v11h-3zM9.5 2.5h3v11h-3z' : 'M4.5 2v12l9-6z'} />
</svg>

<style>
  svg { display: block; fill: currentColor; pointer-events: none; }
</style>

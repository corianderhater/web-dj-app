<script lang="ts">
  import { onMount } from 'svelte'
  import { pour } from './water'

  /** The moving water behind the whole window. Without WebGL 2 the look falls back to a still picture of it. */
  let canvas: HTMLCanvasElement

  onMount(() => {
    const root = document.documentElement.classList
    const dry = () => root.remove('wet')
    let stop = () => {}
    try {
      stop = pour(canvas)
      root.add('wet')
      canvas.addEventListener('webglcontextlost', dry)
    } catch (e) {
      console.warn('The water cannot move on this computer:', e)
    }
    return () => {
      dry()
      stop()
    }
  })
</script>

<canvas bind:this={canvas} aria-hidden="true"></canvas>

<style>
  canvas { position: fixed; inset: 0; z-index: -1; width: 100%; height: 100%; pointer-events: none; }
  :global(html:not(.wet)) canvas { display: none; }
</style>

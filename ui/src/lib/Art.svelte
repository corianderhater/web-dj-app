<script lang="ts">
  import { cover, coverNow } from './art'

  let { id, size }: { id: number | undefined; size: number } = $props()
  let src = $state('')

  $effect(() => {
    const n = id
    src = (n !== undefined && coverNow(n)) || ''
    if (n === undefined || coverNow(n) !== undefined) return
    let here = true
    // Rows that only fly past while scrolling are not worth reading a file for.
    const t = setTimeout(() => void cover(n).then((s) => { if (here) src = s }), 80)
    return () => {
      here = false
      clearTimeout(t)
    }
  })
</script>

<span class="art" style:width="{size}px" style:height="{size}px" aria-hidden="true">
  {#if src}<img {src} alt="" draggable="false" />{:else}<i></i>{/if}
</span>

<style>
  .art { display: grid; place-items: center; flex: none; background: var(--row); outline: 1px solid var(--line); outline-offset: -1px; overflow: hidden; }
  img { width: 100%; height: 100%; display: block; }
  i { width: 38%; height: 38%; border: 1px solid var(--line-strong); border-radius: 50%; }
</style>

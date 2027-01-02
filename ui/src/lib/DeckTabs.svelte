<script lang="ts">
  import { app } from './app.svelte'
  import { drag } from './drag.svelte'
  import { clock } from './format'
  import { DECKS, layout } from './layout.svelte'
  import type { DeckId } from './types'

  /** The decks of one side, as the tabs of a browser. */
  let { side }: { side: 0 | 1 } = $props()
  const tabs = $derived(layout.tabs[side])
  const next = $derived(layout.next(side))

  function close(d: DeckId) {
    if (tabs.length < 2) return
    if (app.frame.decks[d].playing) return app.toast(`Deck ${d + 1} is playing. Stop it before you close it.`)
    // Also empties the deck and puts its knobs back.
    app.press(`deck${d + 1}.close`)
    layout.close(d)
  }
</script>

<!-- A click must not take the focus: the keyboard plays the decks. -->
<div class="tabs" role="presentation" onmousedown={(e) => e.preventDefault()}>
  <div class="list" role="tablist" aria-label="Decks on the {side ? 'right' : 'left'}">
    {#each tabs as d (d)}
      {const t = $derived(app.snap.decks[d].track)}
      {const st = $derived(app.frame.decks[d])}
      {const on = $derived(layout.open[side] === d)}
      <div class={['tab', { on, playing: st.playing, over: drag.over === d }]} style:--accent="var(--deck{d + 1})" role="presentation" onauxclick={(e) => { if (e.button === 1) close(d) }} {...drag.target(d)}>
        <button class="plain pick" role="tab" aria-selected={on} aria-label="Deck {d + 1}: {t?.row.title ?? 'empty'}{st.playing ? ', playing' : ''}" title={t ? `${t.row.artist ? `${t.row.artist} – ` : ''}${t.row.title}` : `Deck ${d + 1} is empty`} onclick={() => layout.show(d)}>
          <b>{d + 1}</b><span>{app.snap.decks[d].loading ? 'Loading…' : (t?.row.title ?? 'Empty deck')}</span>
          {#if t && st.playing}<small>{clock(st.position - t.duration)}</small>{/if}
        </button>
        {#if tabs.length > 1}<button class="plain x" aria-label="Close deck {d + 1}" title="Close this deck" onclick={() => close(d)}>✕</button>{/if}
      </div>
    {/each}
  </div>
  <button class="plain add" disabled={next === undefined} aria-label="Add a deck on the {side ? 'right' : 'left'}" onclick={() => { if (next !== undefined) layout.show(next) }}
    title={next === undefined ? `${DECKS.length / 2} decks on each side are the most` : `Add deck ${next + 1}`}>+</button>
</div>

<style>
  .tabs { display: flex; align-items: end; height: 32px; padding: 4px 4px 0 0; background: var(--bg); flex: none; min-width: 0; }
  :global(.decks.cut) .tabs { position: sticky; top: 0; z-index: 4; }
  .list { flex: 1; display: flex; min-width: 0; overflow: auto hidden; scrollbar-width: none; }
  .tab { container-type: inline-size; flex: 0 1 220px; min-width: 42px; display: flex; align-items: center; height: 28px; padding-right: 4px; border-radius: 8px 8px 0 0; color: var(--muted); border-top: 2px solid transparent; }
  .tab:hover { background: color-mix(in srgb, var(--panel) 55%, transparent); }
  .tab.on { background: var(--texture) var(--panel); color: var(--text); border-top-color: var(--accent); }
  .tab.over { background: color-mix(in srgb, var(--accent) 30%, var(--panel)); color: var(--text); box-shadow: inset 0 0 0 2px var(--accent); }
  .tabs button { min-height: 0; color: inherit; background: none; }
  .pick { flex: 1; min-width: 0; height: 100%; display: flex; align-items: center; gap: 7px; padding: 0 2px 0 7px; font-size: 12px; }
  .pick b { flex: none; min-width: 17px; padding: 0 3px; border-radius: 4px; background: var(--accent); color: var(--on-accent); line-height: 17px; font-size: 11px; }
  .pick span { flex: 0 1 auto; overflow: hidden; text-overflow: ellipsis; }
  .pick small { margin-left: auto; font-size: 11px; }
  /* With many decks only the numbers are left. The one in front can still be closed, the others by a middle click. */
  .tab.on { min-width: 60px; }
  @container (max-width: 57px) { .tabs .x { display: none; } }
  @container (max-width: 135px) { .pick small { display: none; } }
  /* A deck behind another one that is running must not be forgotten. */
  .tab.playing b { box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 45%, transparent); }
  .tabs .x { padding: 2px 5px; font-size: 9px; border-radius: 50%; }
  .tabs .x:hover, .tabs .add:hover:not(:disabled) { background: var(--hover); color: var(--text); }
  .tabs .add { width: 28px; height: 24px; margin: 0 2px 2px; padding: 0; font-size: 19px; line-height: 1; border-radius: 6px; flex: none; }
</style>

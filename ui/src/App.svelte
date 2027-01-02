<script lang="ts">
  import { onMount } from 'svelte'
  import { learnPick } from './lib/act'
  import { app } from './lib/app.svelte'
  import Deck from './lib/Deck.svelte'
  import DeckTabs from './lib/DeckTabs.svelte'
  import Export from './lib/Export.svelte'
  import { keydown, keyup, releaseAll } from './lib/keys'
  import { DECKS, layout } from './lib/layout.svelte'
  import Library from './lib/Library.svelte'
  import Mix from './lib/Mix.svelte'
  import Mixer from './lib/Mixer.svelte'
  import Player from './lib/Player.svelte'
  import Settings from './lib/Settings.svelte'
  import Splitter from './lib/Splitter.svelte'
  import { theme } from './lib/theme.svelte'
  import TopBar from './lib/TopBar.svelte'
  import Water from './lib/Water.svelte'
  import Waveforms from './lib/Waveforms.svelte'

  let settings = $state(false)
  let exportTo = $state<string | null>(null)
  let failed = $state('')
  onMount(() => { app.start().catch((e) => (failed = String(e))) })

  /** A music file dropped on the window would replace the whole app with that file. */
  function refuse(e: DragEvent) {
    if (e.defaultPrevented) return
    e.preventDefault()
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'none'
  }

  $effect(() => {
    document.body.classList.toggle('learn', !!app.learning)
    document.querySelectorAll('.picked').forEach((e) => e.classList.remove('picked'))
    if (typeof app.learning === 'string') {
      document.querySelectorAll(`[data-action="${CSS.escape(app.learning)}"]`).forEach((e) => e.classList.add('picked'))
    }
  })

  // A controller can start decks that have no tab. What is heard has to be on screen.
  $effect(() => {
    for (const d of DECKS) if (app.frame.decks[d].playing) layout.add(d)
  })

  const MIN = { waves: 96, decks: 120, library: 120 }
  /** Heights chosen with the splitters; `null` is the default. The library gets the rest. */
  let waves = $state(Number(localStorage.getItem('waves')) || null)
  let decks = $state(Number(localStorage.getItem('decks')) || null)
  let wavesNow = $state(0)
  let decksNow = $state(0)
  /** Height the decks need, and whether that would push the library off the screen. */
  let sides = $state([0, 0])
  let screen = $state(window.innerHeight)
  const cut = $derived(!!decks || Math.max(...sides) > screen - 290)
  let main = $state<HTMLElement>()
  let deckRow = $state<HTMLElement>()
  $effect(() => {
    localStorage.setItem('waves', String(waves ?? ''))
    localStorage.setItem('decks', String(decks ?? ''))
  })
  /** How far the library can still shrink. */
  const spare = () => Math.max(0, main!.querySelector<HTMLElement>('.library')!.offsetHeight - MIN.library)

  function dragWaves() {
    const from = wavesNow
    const most = from + spare()
    return (moved: number) => (waves = Math.max(MIN.waves, Math.min(most, from + moved)))
  }
  /** Moving up takes from the waveforms first, so that the deck controls stay whole for as long as possible. */
  function dragDecks() {
    const wave = wavesNow
    const deck = decksNow
    const room = spare()
    const full = deckRow!.scrollHeight
    return (moved: number) => {
      const by = Math.min(room, moved)
      const w = by < 0 ? Math.max(MIN.waves, wave + by) : wave + Math.max(0, by - (full - deck))
      const h = Math.max(MIN.decks, deck + by - (w - wave))
      waves = w
      decks = h < full ? h : null
    }
  }
</script>

<svelte:window bind:innerHeight={screen} onkeydown={keydown} onkeyup={keyup} onblur={releaseAll} onpointerdowncapture={learnPick} oncontextmenu={(e) => e.preventDefault()} ondragover={refuse} ondrop={refuse} />

{#if theme.key === 'water'}<Water />{/if}
{#if app.ready}
  <div class={['app', layout.mode, { many: layout.decks.length > 2 }]} bind:this={main} style:--waves={waves ? `${waves}px` : null}>
    <TopBar onsettings={() => (settings = true)} />
    {#if app.learning}
      <div class="learnbar" role="status">
        {#if typeof app.learning === 'string'}
          Now press or move the control on your controller for <b>{app.learning}</b>.
        {:else}
          MIDI learn: click any button, knob or fader on screen, then move the matching control on your controller.
        {/if}
        <button onclick={() => app.toggleLearn()}>Done</button>
      </div>
    {/if}
    {#if layout.mode === 'preview'}
      <Player />
    {:else}
      <div class="wavebox" bind:clientHeight={wavesNow}><Waveforms /></div>
      <Splitter label="Resize the waveforms" value={wavesNow} drag={dragWaves} onreset={() => (waves = null)} />
      <div class={['decks', { cut }]} bind:this={deckRow} bind:clientHeight={decksNow} style:--decks={decks ? `${decks}px` : null}>
        {#each [0, 1] as const as side (side)}
          {#if side}<Mixer />{/if}
          <div class="side" bind:clientHeight={sides[side]}>
            <DeckTabs {side} />
            {#key layout.open[side]}<Deck d={layout.open[side]} />{/key}
          </div>
        {/each}
      </div>
      <Splitter label="Resize the library" value={decksNow} drag={dragDecks} onreset={() => { waves = null; decks = null }} />
    {/if}
    <Library onexport={(root) => (exportTo = root)} />
    {#if app.mixOpen && app.snap.mix}<Mix mix={app.snap.mix} onclose={() => (app.mixOpen = false)} />{/if}
  </div>
  {#if settings}<Settings onclose={() => (settings = false)} />{/if}
  {#if exportTo !== null}<Export root={exportTo} onclose={() => (exportTo = null)} />{/if}
{:else if failed}
  <p class="failed">The app could not start: {failed}</p>
{/if}

<div class="toasts" aria-live="polite">
  {#each app.toasts as t (t.id)}
    <div class={{ error: t.error }}>
      <span>{t.text}</span>
      <button class="plain" aria-label="Dismiss" onclick={() => app.dismiss(t.id)}>✕</button>
    </div>
  {/each}
</div>

<style>
  .app {
    height: 100%; display: grid; grid-template-columns: minmax(0, 1fr);
    grid-template-rows: auto auto minmax(96px, var(--waves, var(--waves-usual, clamp(110px, 52vh - 250px, 300px)))) auto auto auto minmax(120px, 1fr);
  }
  .app.many { --waves-usual: clamp(170px, 56vh - 250px, 380px); }
  .app.preview { grid-template-rows: auto auto auto minmax(120px, 1fr); }
  .app > :global(.player) { grid-row: 3; }
  /* The playlist of a mix covers the library only, so the decks stay in reach. */
  .app > :global(:is(.library, .mix)) { grid-area: 7 / 1; }
  .app.preview > :global(:is(.library, .mix)) { grid-row: 4; }
  .app > :global(.mix) { z-index: 5; }
  .app > :global(.mix) { z-index: 5; }
  .decks { grid-row: 5; display: grid; grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr); gap: 1px; background: var(--line); }
  .side { display: flex; flex-direction: column; min-width: 0; }
  .side > :global(.deck) { flex: 1 0 auto; }
  /* The decks may not push the library off the screen. */
  .decks.cut { max-height: var(--decks, calc(100vh - 290px)); overflow: hidden auto; }
  /* The meter list hangs out of the deck and needs the room. */
  .decks.cut:has(:global(.popover)) { max-height: none; overflow: visible; }
  .wavebox { grid-row: 3; display: grid; min-height: 0; }
  .wavebox + :global(.splitter) { grid-row: 4; }
  .decks + :global(.splitter) { grid-row: 6; }
  .learnbar { grid-row: 2; display: flex; gap: 12px; align-items: center; padding: 6px 12px; background: var(--note); color: var(--on-note); }
  .learnbar button { margin-left: auto; }
  .failed { padding: 40px; }
  .toasts { position: fixed; right: 14px; bottom: 14px; z-index: 60; display: grid; gap: 8px; width: min(420px, 90vw); }
  .toasts div { display: flex; align-items: start; gap: 8px; padding: 9px 8px 9px 13px; border-radius: 9px; background: var(--pop); border: 1px solid var(--line-strong); box-shadow: 0 8px 26px var(--shade); overflow-wrap: anywhere; }
  .toasts .error { border-color: var(--bad); }
  .toasts span { flex: 1; padding-top: 4px; }
</style>

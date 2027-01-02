<script lang="ts">
  import { act } from './act'
  import { app } from './app.svelte'
  import type { DeckId } from './types'
  import PlayIcon from './PlayIcon.svelte'

  /** The round cue and play buttons of a deck. */
  let { d }: { d: DeckId } = $props()
  const id = $derived(`deck${d + 1}`)
  const empty = $derived(!app.snap.decks[d].track)
  const playing = $derived(app.frame.decks[d].playing)
</script>

<button class="round cue" {@attach act(`${id}.cue`)} disabled={empty}>Cue</button>
<button class={['round', 'play', { on: playing }]} style:--accent="var(--deck{d + 1})" {@attach act(`${id}.play`)} disabled={empty}
  aria-label={playing ? 'Pause' : 'Play'} title={playing ? 'Pause' : 'Play'}><PlayIcon {playing} /></button>

<style>
  .round { flex: none; width: 38px; height: 38px; padding: 0; display: grid; place-content: center; border-radius: 50%; }
  .cue { font-size: 12px; font-weight: 600; color: var(--cue); }
</style>

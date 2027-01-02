<script lang="ts">
  import { app } from './app.svelte'

  /** `shown`: what the digits say. `own`: the tempo of the track itself, which is what is typed. */
  let { track, shown, own, onset, hint, label = 'BPM of the track' }: { track: number | undefined; shown: string; own: number | null | undefined; onset: (bpm: number) => unknown; hint?: string; label?: string } = $props()

  const was = $derived(own?.toFixed(2) ?? '')
  let typed = $state<{ track: number; was: string; text: string } | null>(null)
  // The deck or the line may get another track in the meantime.
  const open = $derived(typed !== null && typed.track === track)

  function save() {
    const t = open ? typed : null
    typed = null
    if (!t || !t.text.trim() || t.text === t.was) return
    const bpm = Number(t.text.trim().replace(',', '.'))
    if (bpm >= 20 && bpm <= 600) onset(bpm)
    else app.toast('Type a BPM between 20 and 600.', true)
  }
</script>

{#if open && typed}
  <input type="text" inputmode="decimal" aria-label={label} {@attach (e: HTMLInputElement) => { e.focus(); e.select() }} bind:value={typed.text}
    onclick={(e) => e.stopPropagation()} ondblclick={(e) => e.stopPropagation()} onblur={save}
    onkeydown={(e) => { if (e.key === 'Enter') save(); else if (e.key === 'Escape') typed = null }} />
{:else}
  <button class="plain" disabled={track === undefined} title={track === undefined ? undefined : hint ?? `Click to type the BPM of the track${was ? ` (${was} at its original speed)` : ''}`}
    aria-label={shown ? `${shown} BPM, change` : 'Type the BPM'} ondblclick={(e) => e.stopPropagation()}
    onclick={(e) => { if (e.shiftKey || e.ctrlKey || e.metaKey) return; e.stopPropagation(); typed = { track: track!, was, text: was } }}>{shown || '–'}</button>
{/if}

<style>
  button, input { width: 100%; min-width: 0; min-height: 0; padding: 0 3px; font: inherit; line-height: 1.25; text-align: right; color: inherit; }
  button:disabled { opacity: 1; }
  input { cursor: text; user-select: text; }
</style>

<script lang="ts">
  import { onMount } from 'svelte'
  import App from '../App.svelte'
  import { app } from '../lib/app.svelte'
  import { theme } from '../lib/theme.svelte'
  import { host, missing } from './host'
  import { reactive } from './reactive.svelte'
  import Recordings from './Recordings.svelte'
  import * as sticks from './sticks'

  const SOURCE = 'https://github.com/corianderhater/web-dj-app'
  const HOME = 'https://pischingersound.com'

  const lacking = missing()
  let loaded = $state(0)
  let ready = $state(false)
  let running = $state(false)
  let busy = $state(false)
  let failed = $state('')
  let known = $state.raw<string[]>([])

  const playing = $derived(app.frame.decks.some((d) => d.playing))
  const recording = $derived(!!app.snap.recording)

  onMount(() => {
    void theme.key
    if (lacking) return
    void sticks.earlier().then((k) => (known = k))
    alone().then(() => host.start((part) => (loaded = part))).then(() => {
      ready = true
      host.onCrash = (why) => (failed = why)
    }, (e) => (failed = text(e)))
  })
  /** Two tabs cannot share the library, so the first keeps it for as long as it is open. */
  const alone = () => new Promise<void>((ok, no) => {
    void navigator.locks.request('offline-dj', { ifAvailable: true }, (lock) => {
      if (!lock) return no('Offline DJ is already open in another tab. Use that one, or close it and start again here.')
      ok()
      return new Promise(() => {})
    })
  })
  const text = (e: unknown) => (e instanceof Error ? e.message : String(e))

  /** Browsers allow sound only after a click. */
  async function begin(open?: () => Promise<string | null>) {
    busy = true
    try {
      // First, because the browser opens its window only right after the click.
      if (open && !(await open())) return
      await host.invoke('start_audio')
      // Otherwise the browser may empty the library when the disk is full.
      void navigator.storage.persist?.()
      running = true
    } catch (e) {
      app.toast(text(e), true)
    } finally {
      busy = false
    }
  }
  async function drop(name: string) {
    await sticks.forget(name)
    known = known.filter((k) => k !== name)
  }

  $effect(() => {
    if (!playing && !recording) return
    const stay = (e: BeforeUnloadEvent) => e.preventDefault()
    addEventListener('beforeunload', stay)
    return () => removeEventListener('beforeunload', stay)
  })
  $effect(() => {
    if (!playing || !('wakeLock' in navigator)) return
    let lock: WakeLockSentinel | undefined
    let over = false
    const hold = async () => {
      if (document.visibilityState !== 'visible') return
      lock = await navigator.wakeLock.request('screen').catch(() => undefined)
      if (over) void lock?.release()
    }
    void hold()
    // The browser lets go of it when the tab is hidden.
    document.addEventListener('visibilitychange', hold)
    return () => {
      over = true
      document.removeEventListener('visibilitychange', hold)
      void lock?.release()
    }
  })
</script>

{#if failed}
  <main class="start" role="alert">
    <h1>Offline DJ {ready ? 'has stopped' : 'could not start'}</h1>
    <p>{failed}</p>
    <p>Your library and finished recordings are kept.</p>
    <div class="row"><button class="primary" onclick={() => location.reload()}>Start again</button></div>
  </main>
{:else if running}
  <App />
  {#if reactive.listing}<Recordings onclose={() => (reactive.listing = false)} />{/if}
{:else}
  <main class="start">
    <h1>Offline DJ</h1>
    <p>Mix the music on your USB stick or computer, here in the browser. Nothing is installed, and your music is never uploaded.</p>
    {#if lacking}
      <p class="bad" role="alert">{lacking}</p>
    {:else if !ready}
      <progress max="1" value={loaded || undefined} aria-label="Loading"></progress>
    {:else}
      <div class="row">
        <button class="primary" disabled={busy} onclick={() => begin(() => sticks.choose())}>Open USB stick or folder</button>
        <button disabled={busy} onclick={() => begin()}>Start without music</button>
      </div>
      {#if known.length}
        <h2>Opened before</h2>
        <ul>
          {#each known as name (name)}
            <li><button disabled={busy} onclick={() => begin(() => sticks.reopen(name))}>{name}</button>
              <button class="plain" aria-label="Forget {name}" title="Forget" onclick={() => drop(name)}>✕</button></li>
          {/each}
        </ul>
      {/if}
      {#if busy}<p role="status">Reading…</p>{/if}
    {/if}
    {#if !sticks.canWrite}<p class="muted">This browser can play from a stick, but not export to one or use controllers everywhere. Everything works in Chrome and Edge on a computer.</p>{/if}
    <footer><a href={HOME}>pischinger sound</a> · Free software, GPL 3.0: <a href={SOURCE}>source code</a></footer>
    {#each app.toasts as t (t.id)}<p class={{ bad: t.error }} role="alert">{t.text}</p>{/each}
  </main>
{/if}

<style>
  .start { max-width: 560px; margin: 0 auto; min-height: 100%; padding: 40px 24px; display: flex; flex-direction: column; justify-content: center; gap: 14px; font-size: 15px; line-height: 1.5; overflow: auto; }
  h1 { margin: 0; font-size: 30px; }
  h2 { margin: 8px 0 0; font-size: 13px; color: var(--muted); }
  p { margin: 0; }
  .row { display: flex; flex-wrap: wrap; gap: 10px; }
  .start button:not(.plain) { min-height: 40px; padding: 6px 16px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-wrap: wrap; gap: 8px; }
  li { display: flex; align-items: center; }
  progress { width: 100%; accent-color: var(--shared); }
  .bad { color: var(--bad-text); }
  .muted, footer { color: var(--muted); font-size: 13px; }
  footer { margin-top: 18px; }
  a { color: inherit; }
</style>

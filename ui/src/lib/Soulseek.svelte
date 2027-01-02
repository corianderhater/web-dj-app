<script lang="ts">
  import { app } from './app.svelte'
  import { layout } from './layout.svelte'
  import { bytes, clock, sound } from './format'
  import { ios } from './device'
  import Convert from './Convert.svelte'
  import FolderDownload from './FolderDownload.svelte'
  import Shared from './Shared.svelte'
  import type { Download, Hit, PlaylistInfo } from './types'

  let { query = $bindable() }: { query: string } = $props()

  const v = $derived(app.snap.soulseek)
  const s = $derived(app.snap.settings.soulseek)
  const on = $derived(v.state === 'on')
  let username = $state(app.snap.settings.soulseek.username)
  let password = $state('')
  let remember = $state(true)
  let other = $state(false)
  let all = $state(false)
  /** The file whose folder is open. */
  let folderOf = $state.raw<Hit | null>(null)

  const good = (h: Hit) => h.quality === 'lossless' || h.quality === 'high'
  const hits = $derived(app.found?.hits ?? [])
  const shown = $derived(all ? hits : hits.filter(good))
  const rest = $derived(hits.length - hits.filter(good).length)
  const key = (x: { user: string; path: string }) => `${x.user}\n${x.path}`
  const mine = $derived(new Map(v.downloads.map((d) => [key(d), d])))
  const finished = $derived(v.downloads.filter((d) => d.state === 'done'))

  function connect() {
    const saved = s.saved && !other
    void app.call('soulseek_connect', { username: saved ? s.username : username, password: saved ? null : password, remember: saved || remember })
    password = ''
    other = false
  }
  const disconnect = (forget: boolean) => app.call('soulseek_disconnect', { forget })
  const search = () => app.call('soulseek_search', { query })
  function download(h: Hit) {
    if (!h.blocked) void app.call('soulseek_download', { user: h.user, path: h.path, size: h.size })
  }
  let lists = $state.raw<PlaylistInfo[]>([])
  const loadLists = async () => { lists = ((await app.call<PlaylistInfo[]>('playlists')) ?? []).filter((l) => !l.device) }
  $effect(() => { if (finished.length) void loadLists() })
  async function addTo(d: Download, select: HTMLSelectElement) {
    const list = lists.find((l) => l.id === Number(select.value))
    select.value = ''
    if (!list) return
    const done = await app.call<number | null>('edit_playlist', { edit: { op: 'add', id: list.id, tracks: [d.track] } })
    if (done !== undefined) app.toast(`Added to ${list.name}`)
  }
  const remove = (d: Download) => app.call('soulseek_remove', { id: d.id })

  const rate = (n: number) => (n >= 1e6 ? `${(n / 1e6).toFixed(1)} MB/s` : `${Math.round(n / 1e3)} kB/s`)
  function progress(d: Download) {
    switch (d.state) {
      case 'waiting': return on ? 'Asking' : 'Waiting for a connection'
      case 'queued': return d.place ? `Number ${d.place} in the queue` : 'Waiting for the other user'
      case 'loading': return `${Math.floor((d.received / d.size) * 100)}%, ${rate(d.speed)}`
      case 'converting': return 'Converting'
      case 'saving': return 'Saving'
      case 'done': return d.note ? `In the library. ${d.note}` : 'In the library'
      case 'failed': return d.error ?? 'Failed'
    }
  }
</script>

<div class="online">
  <div class="tools">
    <form onsubmit={(e) => { e.preventDefault(); void search() }}>
      <input id="search" type="search" placeholder="Search Soulseek: artist and title" bind:value={query} disabled={!on} onkeydown={(e) => { if (e.key === 'Escape') e.currentTarget.blur() }} />
      <button class="primary" disabled={!on || !query.trim()}>Search</button>
    </form>
    {#if app.found}
      <span>{shown.length} {shown.length === 1 ? 'file' : 'files'}{app.found.searching ? ', still searching' : ''}</span>
      <label title="Files under 320 kbps, or whose quality is not known"><input type="checkbox" bind:checked={all} /> Show lower quality too ({rest})</label>
    {/if}
    <div class="grow"></div>
    {#if on && !ios}<Convert />{/if}
    {#if on}<span>Connected as {s.username}</span>
    {:else if v.state === 'connecting'}<span>Connecting</span>
    {:else if v.state === 'waiting'}<span class="warn">{v.error} Trying again soon.</span>{/if}
    {#if v.state !== 'off'}<button onclick={() => disconnect(false)}>{on ? 'Disconnect' : 'Cancel'}</button>{/if}
  </div>

  <div class="body">
    {#if v.state === 'off'}
      <form class="login" onsubmit={(e) => { e.preventDefault(); connect() }}>
        <div class="part">
          <h2>Connect to Soulseek</h2>
          <p>People on Soulseek share music from their own computers. The app goes online only after you connect. Download only what you have the right to.</p>
          {#if v.error}<p class="bad" role="alert">{v.error}</p>{/if}
          {#if s.saved && !other}
            <div class="row">
              <button class="primary">Connect as {s.username}</button>
              <button type="button" onclick={() => (other = true)}>Use another account</button>
            </div>
          {:else}
            <label>User name <input type="text" autocomplete="off" spellcheck="false" bind:value={username} /></label>
            <label>Password <input type="password" autocomplete="off" bind:value={password} /></label>
            <p>No account yet? Choose a free name and any password, and it is created. An account works in one program at a time.</p>
            <label class="check"><input type="checkbox" bind:checked={remember} /> Remember the password on this computer</label>
            <div class="row"><button class="primary" disabled={!username.trim() || !password}>Connect</button></div>
          {/if}
        </div>
        <div class="part">
          <h2>What you share</h2>
          <Shared />
        </div>
      </form>
    {:else}
      <div class="tr th">
        <span>File</span><span>Folder</span><span>Quality</span><span class="num">Time</span><span class="num">Size</span><span>User</span><span>Can send</span><span></span><span></span>
      </div>
      <div class="scroll">
        {#each shown as h (key(h))}
          {const d = $derived(mine.get(key(h)))}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="tr" ondblclick={() => { if (!d) download(h) }}>
            <span title={h.path}>{h.name}</span>
            <span class="soft">{h.folder}</span>
            <span class={h.quality}>{sound(h)}</span>
            <span class="num">{h.seconds ? clock(h.seconds) : ''}</span>
            <span class="num">{bytes(h.size)}</span>
            <span class="soft">{h.user}</span>
            <span class="soft">{h.free_slot ? 'now' : 'later'}{h.speed ? `, ${rate(h.speed)}` : ''}</span>
            {#if d && d.state !== 'failed'}<span>{d.state === 'done' ? 'In the library' : d.state === 'loading' ? progress(d).split(',')[0] : 'On its way'}</span>
            {:else}<button disabled={h.blocked} title={h.blocked ? 'This computer cannot store a file with this name' : ''} onclick={() => download(h)}>Download</button>{/if}
            <button disabled={!on} title="Choose from all the music in “{h.folder}”" onclick={() => (folderOf = h)} ondblclick={(e) => e.stopPropagation()}>Folder…</button>
          </div>
        {:else}
          <p class="empty">
            {#if !app.found}Search for an artist and a title.
            {:else if app.found.searching}Searching for “{app.found.query}”
            {:else if rest}Only lower quality was found for “{app.found.query}”. <button onclick={() => (all = true)}>Show it</button>
            {:else}Nobody has “{app.found.query}” right now. Fewer words find more.{/if}
          </p>
        {/each}
      </div>
    {/if}
  </div>

  {#if v.downloads.length}
    <section class="downloads" aria-label="Downloads">
      <h3>Downloads {#if finished.length}<button class="plain" onclick={() => finished.forEach(remove)}>Clear finished</button>{/if}</h3>
      {#each v.downloads as d (d.id)}
        <div class="job">
          <span title={d.path}>{d.name}</span>
          <progress max={d.size || 1} value={d.received} aria-label="Progress of {d.name}"></progress>
          <span class={d.state === 'failed' ? 'bad' : d.note ? 'warn' : 'soft'} title={progress(d)}>{progress(d)}</span>
          <div class="row">
            {#if d.track !== null}
              {#if lists.length}
                <select aria-label="Add {d.name} to a playlist" onchange={(e) => addTo(d, e.currentTarget)}>
                  <option value="">Add to playlist</option>
                  {#each lists as l (l.id)}<option value={l.id}>{l.name}</option>{/each}
                </select>
              {/if}
              {#each layout.decks as n (n)}<button onclick={() => app.load(n, d.track!)}>Deck {n + 1}</button>{/each}
            {/if}
            {#if d.state === 'failed'}<button onclick={() => app.call('soulseek_retry', { id: d.id })}>Try again</button>{/if}
            {#if d.state === 'done' || d.state === 'failed'}<button class="plain" aria-label="Take {d.name} off the list" title="Take off the list" onclick={() => remove(d)}>✕</button>
            {:else}<button disabled={d.state === 'saving' || d.state === 'converting'} onclick={() => remove(d)}>Cancel</button>{/if}
          </div>
        </div>
      {/each}
    </section>
  {/if}
</div>

{#if folderOf}<FolderDownload hit={folderOf} onclose={() => (folderOf = null)} />{/if}

<style>
  .online { display: grid; grid-template-rows: auto minmax(0, 1fr) auto; min-width: 0; min-height: 0; }
  .tools { display: flex; flex-wrap: wrap; gap: 6px 12px; align-items: center; padding: 6px 10px; color: var(--muted); white-space: nowrap; }
  .tools form { display: flex; gap: 6px; flex: 0 1 420px; }
  .tools input[type='search'] { flex: 1; min-width: 80px; }
  .tools > span { overflow: hidden; text-overflow: ellipsis; }
  .tools label, .check { display: flex; align-items: center; gap: 6px; }
  .grow { flex: 1; }
  .body { display: grid; grid-template-rows: auto minmax(0, 1fr); min-height: 0; border-top: 1px solid var(--line); }
  .tr { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr) 104px 50px 62px minmax(0, 1fr) 118px 90px 74px; gap: 10px; align-items: center; height: 32px; padding: 0 12px; }
  .th { height: 28px; padding-right: 23px; border-bottom: 1px solid var(--line); color: var(--muted); font-size: 12px; }
  .tr span, .job > span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .scroll { overflow-y: scroll; position: relative; }
  .scroll .tr { content-visibility: auto; contain-intrinsic-height: 32px; }
  .scroll .tr:hover { background: var(--row); }
  .num { text-align: right; }
  .soft { color: var(--soft); }
  .lossless { color: var(--shared-text); }
  .low, .unknown { color: var(--warn-text); }
  .empty { display: grid; justify-items: center; gap: 8px; margin: 40px 20px; color: var(--muted); }
  .login { grid-row: 1 / -1; overflow-y: auto; display: grid; grid-template-columns: minmax(0, 480px) minmax(0, 320px); gap: 40px; align-content: start; padding: 12px; }
  .part { display: grid; gap: 8px; align-content: start; }
  .login h2 { margin: 0; font-size: 15px; }
  .login p { margin: 0; color: var(--muted); }
  .part > label:not(.check) { display: grid; grid-template-columns: 90px 1fr; align-items: center; }
  input[type='password'] { cursor: text; background: var(--field); }
  h3 { margin: 6px 0 0; font-size: 13px; }
  .row { display: flex; gap: 6px; justify-content: flex-start; }
  .downloads { border-top: 1px solid var(--line); padding: 4px 12px 8px; max-height: 180px; overflow-y: auto; }
  .downloads h3 { display: flex; align-items: center; gap: 10px; margin: 2px 0; }
  .job { display: grid; grid-template-columns: minmax(0, 2fr) 120px minmax(0, 1.4fr) 200px; gap: 12px; align-items: center; min-height: 32px; }
  .job .row { justify-content: flex-end; }
  progress { width: 100%; accent-color: var(--shared); }
  .warn { color: var(--warn-text); }
  .login .bad, .bad { color: var(--bad-text); }
</style>

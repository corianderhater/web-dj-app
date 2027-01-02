<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import { app } from './app.svelte'
  import Art from './Art.svelte'
  import Bpm from './Bpm.svelte'
  import { drag } from './drag.svelte'
  import { base, clock, fullName, tagColor } from './format'
  import { DECKS, layout } from './layout.svelte'
  import MeterPicker from './MeterPicker.svelte'
  import { preview } from './preview.svelte'
  import PlayIcon from './PlayIcon.svelte'
  import Soulseek from './Soulseek.svelte'
  import Splitter from './Splitter.svelte'
  import { ios, web } from './device'
  import Strip from './Strip.svelte'
  import type { Item, Page, Place, PlaylistFolder, PlaylistInfo, TagInfo, TrackRow, View } from './types'

  let { onexport }: { onexport: (root: string) => void } = $props()

  const listening = $derived(layout.mode === 'preview')
  const ROW = $derived(listening ? 42 : 30)
  const PAGE = 200
  const SIDEBAR = 220
  /** How far each level of a tree is moved in. */
  const STEP = 14
  const columns = [
    { key: 'number', name: '#' }, { key: 'title', name: 'Title' }, { key: 'artist', name: 'Artist' }, { key: 'album', name: 'Album' }, { key: 'bpm', name: 'BPM' },
    { key: 'meter', name: 'Meter' }, { key: 'key', name: 'Key' }, { key: 'duration', name: 'Time' }, { key: 'genre', name: 'Genre' },
  ]

  type Named = 'playlist' | 'folder' | 'tag'
  const NAMES = { playlist: 'Playlist name', folder: 'Folder name', tag: 'Tag name' }
  const EDIT = { playlist: 'edit_playlist', folder: 'edit_playlist_folder', tag: 'edit_tag' }

  /** The icons over the sidebar: a name, and an outline in a 24 by 24 box. Soulseek has its own bird, pixel by pixel. */
  const SECTIONS = [
    { key: 'folders', name: 'Folders', icon: 'M3 5.5h6.5l2 2.5H21v11.5H3z' },
    { key: 'playlists', name: 'Playlists', icon: 'M3 6h13M3 11h9M3 16h6M17 18V9.5l4 1.5M17 18a2.3 2.3 0 1 1-4.6 0a2.3 2.3 0 1 1 4.6 0' },
    { key: 'tags', name: 'Tags', icon: 'M3 3.5h8.5L21 13l-8 8L3 11.5zM7.5 8h.01' },
    { key: 'sticks', name: 'USB sticks', icon: 'M6.5 10h11v11h-11zM8.5 10V3h7v7M11 6.5h.01M13 6.5h.01' },
    { key: 'soulseek', name: 'Soulseek', icon: 'M9 0h1v1h2v1h1v1h1v2h1v2h1v1h-2v-1h-1v2h2v1h1v-1h3v-1h2v-1h2v-1h1v3h-1v1h-1v1h-1v1h-1v1h-2v1h-1v1h-2v1h-1v1h-1v1h-1v1h-1v1h-2v2h-1v1h-1v-1h-3v-1h1v-1h2v-1h1v-1h1v-2h-1v-1h-3v-1h-2v-1h-1v-1h-1v-1h-1v-2h-1v-3h1v1h1v1h2v1h4v1h3v-2h-1v-4h-2v-2h2zM13 4h-1v1h1z' },
  ] as const
  type Section = (typeof SECTIONS)[number]['key']

  let view = $state<View>({ kind: 'all' })
  /** Soulseek is on screen instead of the list, which stays as it was. */
  let online = $state(false)
  /** What the sidebar lists when Soulseek is not on screen. */
  let listed = $state<Section>(SECTIONS.find((x) => x.key === localStorage.getItem('section'))?.key ?? 'playlists')
  const section = $derived<Section>(online ? 'soulseek' : listed)
  let query = $state('')
  let text = $state('')
  /** By number: the order the user gave the list. */
  let sort = $state('number')
  let descending = $state(false)
  let folders = $state.raw<string[]>([])
  let lists = $state.raw<PlaylistInfo[]>([])
  let groups = $state.raw<PlaylistFolder[]>([])
  /** Folders on the disk and what is right below them, as far as the tree is open. */
  let below = $state.raw(new Map<string, string[]>())
  /** Open branches of the sidebar: a path, or a playlist folder's `branch`. */
  let open = $state.raw(new Set<string>(JSON.parse(localStorage.getItem('open') ?? '[]')))
  let total = $state(0)
  let pages = $state.raw(new Map<number, TrackRow[]>())
  let scroll = $state(0)
  let height = $state(400)
  let index = $state(-1)
  /** Selected lines: playlist entry (or track) to track. */
  let chosen = $state.raw(new Map<number, number>())
  let tags = $state.raw<TagInfo[]>([])
  /** Only tracks with all of these tags are listed. */
  let filter = $state.raw<number[]>([])
  let menu = $state<{ x: number; y: number; row: TrackRow } | null>(null)
  let tagMenu = $state<{ x: number; y: number; tag: TagInfo } | null>(null)
  /** Tags that all selected tracks have, for the menu. */
  let common = $state.raw<number[]>([])
  let listMenu = $state<{ x: number; y: number; what: 'playlist' | 'folder'; id: number; name: string } | null>(null)
  let dragging = $state(false)
  /** The playlist or playlist folder that is being dragged. */
  let moving = $state.raw<{ what: 'playlist' | 'folder'; id: number } | null>(null)
  /** The place in the sidebar under the dragged tracks. */
  let over = $state('')
  /** Dragged tracks would land in front of this line. */
  let slot = $state(-1)
  /** The line whose number is being typed. */
  let numbering = $state<{ line: number; was: number; text: string } | null>(null)
  let meterFor = $state<{ x: number; y: number; row: TrackRow } | null>(null)
  let naming = $state<{ what: Named; id: number | null; name: string; tracks: number[]; folder: number | null } | null>(null)
  let sidebar = $state(Number(localStorage.getItem('sidebar')) || SIDEBAR)
  let library: HTMLElement
  let table: HTMLDivElement
  let ghost: HTMLDivElement
  let run = 0
  let question = 0
  let cursor: number | null = null
  let anchor = 0
  const wanted = new Set<number>()

  const first = $derived(Math.max(0, Math.floor(scroll / ROW) - 8))
  const last = $derived(Math.min(total, Math.ceil((scroll + height) / ROW) + 8))
  const row = (i: number) => pages.get(Math.floor(i / PAGE))?.[i % PAGE]
  const key = (r: TrackRow) => r.entry ?? r.id
  const own = $derived(lists.filter((l) => !l.device))
  const current = $derived(view.kind === 'playlist' ? lists.find((l) => l.id === (view as { id: number }).id) : undefined)
  const editable = $derived(!!current && !current.device)
  const movable = $derived(sort === 'number')

  /** Asks for the pages on screen, two at a time: a drag of the scroll bar passes hundreds. */
  function fill() {
    if (!total) return
    for (let n = Math.floor(first / PAGE); n <= Math.floor(Math.max(0, last - 1) / PAGE); n++) {
      if (pages.has(n) || wanted.has(n) || wanted.size >= 2) continue
      wanted.add(n)
      void fetchPage(n, run)
    }
  }

  async function fetchPage(n: number, id: number) {
    const q = { view, text, tags: filter, sort, descending, offset: n * PAGE, limit: PAGE }
    const p = await app.call<Page>('query', { q })
    // An answer to an older question must not mix with the current list.
    if (id !== run) return
    wanted.delete(n)
    if (!p) return
    total = p.total
    pages = new Map(pages).set(n, p.rows)
    // The list may have shifted; the cursor stays on its track.
    const at = p.rows.findIndex((r) => key(r) === cursor)
    if (at >= 0) {
      if (anchor === index) anchor = n * PAGE + at
      index = n * PAGE + at
    }
    fill()
  }

  /** `keep`: refresh in place after a change, instead of starting a new list. */
  function reload(keep: boolean) {
    const id = ++run
    wanted.clear()
    if (!keep) {
      pages = new Map()
      question++
      chosen = new Map()
      cursor = null
      anchor = 0
      index = -1
      if (table) table.scrollTop = 0
      scroll = 0
    }
    const from = Math.floor(first / PAGE)
    const to = Math.max(from, Math.floor(Math.max(0, last - 1) / PAGE))
    if (keep) pages = new Map([...pages].filter(([n]) => n >= from && n <= to))
    for (let n = from; n <= to; n++) {
      wanted.add(n)
      void fetchPage(n, id)
    }
  }

  // New question: new list.
  $effect(() => {
    void [view, text, filter, sort, descending]
    const t = setTimeout(() => reload(false), text ? 90 : 0)
    return () => clearTimeout(t)
  })
  function refresh() {
    reload(true)
    void app.call<PlaylistInfo[]>('playlists').then((l) => l && (lists = l))
    void app.call<TagInfo[]>('tags').then((t) => t && (tags = t))
    void app.call<PlaylistFolder[]>('playlist_folders').then((g) => g && (groups = g))
    void app.call<string[]>('folders').then((f) => {
      if (f) folders = f
      void look()
    })
  }
  /** Reads the folders on the disk, one level further than is open, to know which can open. */
  let looks = 0
  async function look() {
    const id = ++looks
    const found = new Map<string, string[]>()
    for (let level = folders; level.length; ) {
      const subs = await app.call<string[][]>('subfolders', { paths: level })
      if (!subs || id !== looks) return
      level.forEach((p, i) => found.set(p, subs[i]!.sort((a, b) => base(a).localeCompare(base(b), undefined, { numeric: true }))))
      level = level.flatMap((p) => (open.has(p) ? found.get(p)! : [])).filter((p) => !found.has(p))
    }
    below = found
  }
  const branch = (id: number) => `folder ${id}`
  function toggle(name: string, on = !open.has(name)) {
    if (on === open.has(name)) return
    const o = new Set(open)
    if (on) o.add(name)
    else o.delete(name)
    open = o
    localStorage.setItem('open', JSON.stringify([...o]))
    if (on && below.has(name)) void look()
  }
  // The library changed: same list, fresh rows. Analysis reports often, so not every time.
  let queued = false
  $effect(() => {
    void app.library
    if (queued) return
    queued = true
    setTimeout(() => {
      queued = false
      refresh()
    }, 250)
  })
  $effect(fill)
  $effect(() => {
    if (!listening) return
    const ids: number[] = []
    for (let i = first; i < last; i++) if (row(i)?.analysed) ids.push(row(i)!.id)
    preview.want(ids)
  })
  // The other mode has rows of another height; the same tracks stay on screen.
  let rowWas = 0
  $effect(() => {
    const now = ROW
    if (rowWas && rowWas !== now) table.scrollTop = (untrack(() => scroll) / rowWas) * now
    rowWas = now
  })

  function pick(i: number) {
    if (i < 0 || i >= total) return
    const r = row(i)
    index = anchor = i
    cursor = r ? key(r) : null
    chosen = new Map(r ? [[key(r), r.id]] : [])
    app.select(r?.id ?? null)
    const y = i * ROW
    if (y < table.scrollTop) table.scrollTop = y
    else if (y + ROW > table.scrollTop + height) table.scrollTop = y + ROW - height
  }
  /** Selects lines that may not have been loaded. No `limit`: up to the end. */
  async function choose(offset = 0, limit = 0) {
    const asked = question
    const l = await app.call<Item[]>('items', { q: { view, text, tags: filter, sort, descending, offset, limit } })
    if (l && asked === question) chosen = new Map(l.map(([track, entry]) => [entry ?? track, track]))
  }
  function click(e: MouseEvent, i: number, r: TrackRow) {
    if (e.shiftKey) void choose(Math.min(anchor, i), Math.abs(anchor - i) + 1)
    else if (e.ctrlKey || e.metaKey) {
      const c = new Map(chosen)
      if (!c.delete(key(r))) c.set(key(r), r.id)
      chosen = c
      anchor = i
    } else {
      // There is no right click, so a second tap opens the menu.
      if (ios && chosen.size === 1 && chosen.has(key(r))) return openMenu(e, i, r)
      return pick(i)
    }
    index = i
    cursor = key(r)
    app.select(r.id)
  }
  function keydown(e: KeyboardEvent) {
    const at = e.target as Element
    if (e.key === 'Escape') menu = tagMenu = listMenu = null
    else if (online || at.closest('input, select, textarea, dialog')) return
    else if ((e.ctrlKey || e.metaKey) && e.code === 'KeyA') {
      e.preventDefault()
      void choose()
    } else if (listening && (e.key === ' ' || e.key === 'Enter') && !at.closest('button, [role=slider], [role=separator]')) {
      e.preventDefault()
      const r = row(index)
      if (e.repeat) return
      if (r && (e.key === 'Enter' || !app.snap.decks[0].track)) void preview.play(r.id)
      else app.press('deck1.play')
    } else if (e.key === 'Delete' && at.closest('.table') && editable && chosen.size) void removeEntries()
  }
  onMount(() => {
    app.onBrowse = (n) => {
      online = false
      pick(Math.min(total - 1, Math.max(0, index + n)))
    }
    return () => (app.onBrowse = () => {})
  })

  /** An empty deck first, then one that is not playing. */
  function autoload(r: TrackRow) {
    if (listening) return void preview.play(r.id)
    const f = app.frame.decks
    // Those in front come first.
    const all = [...layout.open, ...layout.decks]
    const free = all.find((d) => !app.snap.decks[d].track && !app.snap.decks[d].loading) ?? all.find((d) => !f[d].playing)
    if (free === undefined) app.toast('All decks are playing. Stop one or add another with +.')
    else app.load(free, r.id)
  }
  function sortBy(key: string) {
    if (sort !== key) [sort, descending] = [key, false]
    else if (!descending) descending = true
    else [sort, descending] = ['number', false]
  }
  async function addFolder() {
    const path = await app.call<string | null>('pick_folder')
    if (path) await app.call('add_folder', { path })
  }
  /** In a browser the user has just opened the stick, so it is what they want to see. */
  let sticks = new Set<string>()
  $effect(() => {
    if (!web) return
    const now = app.snap.devices.filter((d) => d.has_library).map((d) => d.id)
    const fresh = now.find((id) => !sticks.has(id))
    sticks = new Set(now)
    if (fresh) untrack(() => {
      listed = 'sticks'
      show({ kind: 'device', key: fresh })
    })
  })
  async function saveName() {
    const n = naming
    naming = null
    if (!n?.name.trim()) return
    const { what, id, name, tracks, folder } = $state.snapshot(n)
    const edit = id === null ? { op: 'create', name, tracks, folder } : { op: 'rename', id, name }
    const made = await app.call<number | null>(EDIT[what], { edit })
    refresh()
    // With tracks in it, the user is busy collecting and stays where they are.
    if (made && !tracks.length) show({ kind: 'playlist', id: made })
  }
  function openSection(to: Section) {
    online = to === 'soulseek'
    if (online) return
    listed = to
    localStorage.setItem('section', to)
  }
  /** Tracks held over an icon open its list, so that they can be dropped there. */
  const opens = (to: Section) => ({
    ondragover: () => {
      const id = `section ${to}`
      if (!dragging || over === id || section === to || (to !== 'playlists' && to !== 'tags')) return
      clearTimeout(waiting)
      over = id
      waiting = window.setTimeout(() => openSection(to), 350)
    },
    ondragleave: () => {
      if (over !== `section ${to}`) return
      over = ''
      clearTimeout(waiting)
    },
  })
  function create(what: Named, tracks: number[] = [], folder: number | null = null) {
    // The name is typed in the sidebar.
    openSection(what === 'tag' ? 'tags' : 'playlists')
    reveal(folder)
    naming = { what, id: null, name: '', tracks, folder }
  }
  function rename(what: 'playlist' | 'folder', id: number, name: string) {
    const folder = (what === 'folder' ? groups.find((g) => g.id === id)?.parent : lists.find((l) => l.id === id)?.folder) ?? null
    reveal(folder)
    naming = { what, id, name, tracks: [], folder }
  }
  /** Opens a playlist folder and all that it is in. */
  function reveal(folder: number | null) {
    for (let g = groups.find((x) => x.id === folder); g; g = groups.find((x) => x.id === g!.parent)) toggle(branch(g.id), true)
  }
  const inside = (folder: number | null, id: number): boolean => folder !== null && (folder === id || inside(groups.find((g) => g.id === folder)?.parent ?? null, id))
  /** Whether what is being dragged can go there: not where it is, and no folder into itself. */
  function fits(folder: number | null) {
    if (!moving) return false
    const { what, id } = moving
    if (what === 'playlist') return lists.find((l) => l.id === id)?.folder !== folder
    return groups.find((g) => g.id === id)?.parent !== folder && !inside(folder, id)
  }
  async function moveTo(folder: number | null) {
    const m = moving
    if (!m || !fits(folder)) return
    await app.call(EDIT[m.what], { edit: { op: 'place', id: m.id, folder } })
    reveal(folder)
    refresh()
  }
  async function removeGroup(id: number) {
    await app.call('edit_playlist_folder', { edit: { op: 'delete', id } })
    toggle(branch(id), false)
    refresh()
  }
  const tracks = () => [...chosen.values()]
  async function add(id: number) {
    await app.call('edit_playlist', { edit: { op: 'add', id, tracks: tracks() } })
    refresh()
  }
  async function setTag(id: number, on: boolean) {
    const t = tracks()
    await app.call('edit_tag', { edit: { op: 'set', id, tracks: t, on } })
    // They leave the list, and must not stay selected out of sight.
    if (!on && filter.includes(id)) [chosen, menu] = [new Map(), null]
    if (menu) common = (await app.call<number[]>('common_tags', { tracks: t })) ?? []
    refresh()
  }
  async function removeTag(id: number) {
    await app.call('edit_tag', { edit: { op: 'delete', id } })
    if (filter.includes(id)) filter = filter.filter((t) => t !== id)
    refresh()
  }
  function toggleFilter(id: number) {
    if (!filter.includes(id)) filter = [...filter, id]
    else if (!online) filter = filter.filter((t) => t !== id)
    online = false
  }
  async function removeList(id: number) {
    await app.call('edit_playlist', { edit: { op: 'delete', id } })
    if (view.kind === 'playlist' && view.id === id) view = { kind: 'all' }
    refresh()
  }
  async function removeEntries() {
    if (view.kind !== 'playlist') return
    const entries = [...chosen.keys()]
    chosen = new Map()
    await app.call('edit_playlist', { edit: { op: 'remove', id: view.id, entries } })
    refresh()
  }

  function dragstart(e: DragEvent, i: number, r: TrackRow) {
    // Text is being selected in a field of the row.
    if ((e.currentTarget as Element).querySelector('input:focus')) return e.preventDefault()
    if (!chosen.has(key(r))) pick(i)
    dragging = lift(e, chosen.size > 1 ? `${chosen.size} tracks` : r.title)
    if (dragging) drag.track = r.id
  }
  function lift(e: DragEvent, name: string) {
    if (!e.dataTransfer) return false
    e.dataTransfer.setData('application/x-offline-dj', '1')
    e.dataTransfer.effectAllowed = 'copyMove'
    ghost.textContent = name
    e.dataTransfer.setDragImage(ghost, -12, -4)
    return true
  }
  /** Lets a playlist or playlist folder in the sidebar be dragged and right-clicked. */
  const source = (what: 'playlist' | 'folder', id: number, name: string) => ({
    draggable: true,
    ondragstart: (e: DragEvent) => { if (lift(e, name)) moving = { what, id } },
    ondragend: dragend,
    oncontextmenu: (e: MouseEvent) => {
      e.preventDefault()
      menu = tagMenu = null
      listMenu = { ...place(e, 250, 150), what, id, name }
    },
  })
  function dragend() {
    drag.end()
    dragging = false
    moving = null
    clearTimeout(waiting)
    over = ''
    slot = -1
  }
  let waiting = 0
  /**
   * Lets an element in the sidebar take the dragged tracks. With `folder` it takes
   * playlists and their folders as well, and opens when the pointer rests on it.
   */
  const target = (id: string, take: () => unknown, folder?: number | null) => ({
    ondragover: (e: DragEvent) => {
      if (over !== id) {
        clearTimeout(waiting)
        if (folder != null && (dragging || moving)) waiting = window.setTimeout(() => toggle(branch(folder), true), 600)
      }
      const here = dragging || (folder !== undefined && fits(folder))
      over = dragging || moving ? id : ''
      if (!here) return
      e.preventDefault()
      e.dataTransfer!.dropEffect = dragging ? 'copy' : 'move'
    },
    ondragleave: () => {
      if (over !== id) return
      over = ''
      clearTimeout(waiting)
    },
    ondrop: (e: DragEvent) => {
      e.preventDefault()
      if (dragging) void take()
      else if (folder !== undefined) void moveTo(folder)
      dragend()
    },
  })
  /** Playlists on a stick, whose names contain their folders: "2026 / May / Club". */
  function onStick(device: string, prefix: string) {
    const names = new Set<string>()
    const here: PlaylistInfo[] = []
    for (const l of lists) {
      if (l.device !== device || !l.name.startsWith(prefix)) continue
      const end = l.name.indexOf(' / ', prefix.length)
      if (end < 0) here.push(l)
      else names.add(l.name.slice(prefix.length, end))
    }
    return { names: [...names], here }
  }
  function dragover(e: DragEvent) {
    if (!dragging || !movable) return
    e.preventDefault()
    e.dataTransfer!.dropEffect = 'move'
    slot = Math.min(total, Math.max(0, Math.round((e.clientY - table.getBoundingClientRect().top + table.scrollTop) / ROW)))
  }
  async function drop(e: DragEvent) {
    e.preventDefault()
    // Beside a line that is on screen: others may be hidden by the search.
    const [above, under] = [row(slot - 1), row(slot)]
    const [low, high] = descending ? [under, above] : [above, under]
    const to: Place | null = high ? { before: key(high) } : low ? { after: key(low) } : null
    const go = dragging && movable && slot >= 0
    dragend()
    if (go && to) await move([...chosen.keys()], to)
  }
  async function move(lines: number[], to: Place) {
    await app.call('move_in_list', { view, tags: filter, lines, to })
    refresh()
  }
  function saveNumber() {
    const n = numbering
    numbering = null
    const to = Math.round(Number(n?.text))
    if (n && to >= 1 && to !== n.was) void move([n.line], { number: Math.min(to, 4e9) })
  }
  function openMenu(e: MouseEvent, i: number, r: TrackRow) {
    e.preventDefault()
    if (!chosen.has(key(r))) pick(i)
    common = []
    menu = { ...place(e, 320, Math.min(innerHeight * 0.6, 190 + (own.length + tags.length) * 28)), row: r }
    void app.call<number[]>('common_tags', { tracks: tracks() }).then((t) => t && (common = t))
  }
  const isView = (v: View) => !online && JSON.stringify(v) === JSON.stringify(view)
  function show(v: View) {
    view = v
    online = false
  }
  const loading = $derived(app.snap.soulseek.downloads.filter((d) => d.state !== 'done' && d.state !== 'failed').length)
  function askSoulseek() {
    query = text
    online = true
    if (app.snap.soulseek.state === 'on') void app.call('soulseek_search', { query })
  }
  const place = (e: MouseEvent, w: number, h: number) => ({ x: Math.min(e.clientX, innerWidth - w), y: Math.max(8, Math.min(e.clientY, innerHeight - h)) })

  $effect(() => localStorage.setItem('sidebar', String(sidebar)))
  function dragSidebar() {
    const from = library.querySelector('nav')!.offsetWidth
    return (moved: number) => (sidebar = Math.max(140, Math.min(library.clientWidth / 2, from + moved)))
  }
</script>

<!-- No pointer events arrive during a drag, so one that does means the drag is over. The
     dragged row may have been scrolled away by then and cannot say so itself. -->
<svelte:window onpointerdown={(e) => { if (!(e.target as Element).closest('.menu')) menu = tagMenu = listMenu = null }} onpointermove={() => { if (dragging || moving) dragend() }} onkeydown={keydown} />

{#snippet nameForm(tag: boolean, folder: number | null, depth: number)}
  {#if naming && (naming.what === 'tag') === tag && naming.folder === folder}
    <form style:padding-left="{depth * STEP}px" onsubmit={(e) => { e.preventDefault(); void saveName() }}>
      <!-- `autofocus` would leave the focus on the track or button that was clicked last. -->
      <input type="text" {@attach (e: HTMLInputElement) => e.focus()} placeholder={NAMES[naming.what] + (naming.tracks.length ? ` (${naming.tracks.length} tracks)` : '')}
        bind:value={naming.name} onblur={saveName} onkeydown={(e) => { if (e.key === 'Escape') naming = null }} />
    </form>
  {/if}
{/snippet}

{#snippet arrow(name: string, title: string, shown = true)}
  {#if shown}
    <button class={['plain', 'arrow', { down: open.has(name) }]} aria-expanded={open.has(name)} aria-label="{open.has(name) ? 'Close' : 'Open'} {title}" onclick={() => toggle(name)}>▸</button>
  {:else}<i class="arrow"></i>{/if}
{/snippet}

{#snippet disk(path: string, depth: number)}
  <div class="line" style:padding-left="{depth * STEP}px">
    {@render arrow(path, base(path), !!below.get(path)?.length)}
    <button class={['item', { sel: isView({ kind: 'folder', path }) }]} title={path} onclick={() => show({ kind: 'folder', path })} ondblclick={() => { if (below.get(path)?.length) toggle(path) }}>{base(path)}</button>
    {#if !depth}
      <button class="plain del" aria-label="Remove folder {base(path)} from the library" title="Remove from the library (files stay)" onclick={() => { chosen = new Map(); void app.call('remove_folder', { path }) }}>✕</button>
    {/if}
  </div>
  {#if open.has(path)}{#each below.get(path) ?? [] as p (p)}{@render disk(p, depth + 1)}{/each}{/if}
{/snippet}

{#snippet branchOf(folder: number | null, depth: number)}
  {@render nameForm(false, folder, depth)}
  {#each groups.filter((g) => g.parent === folder) as g (g.id)}
    {const id = $derived(branch(g.id))}
    <div class="line" style:padding-left="{depth * STEP}px">
      {@render arrow(id, g.name)}
      <button class={['item', 'folder', { over: over === id && (dragging || fits(g.id)) }]} title={g.name} onclick={() => toggle(id)}
        {...source('folder', g.id, g.name)} {...target(id, () => create('playlist', tracks(), g.id), g.id)}>{g.name}</button>
    </div>
    {#if open.has(id)}{@render branchOf(g.id, depth + 1)}{/if}
  {/each}
  {#each own.filter((l) => l.folder === folder) as l (l.id)}
    {const shown = $derived(isView({ kind: 'playlist', id: l.id }))}
    <div class="line" style:padding-left="{depth * STEP}px">
      {@render arrow('', '', false)}
      <button class={['item', { sel: shown, over: dragging && over === `list${l.id}` }]} title={l.name} onclick={() => show({ kind: 'playlist', id: l.id })}
        {...source('playlist', l.id, l.name)} {...shown ? {} : target(`list${l.id}`, () => add(l.id))}>{l.name} <small>{l.tracks}</small></button>
    </div>
  {/each}
{/snippet}

{#snippet stick(device: string, prefix: string, depth: number)}
  {const at = $derived(onStick(device, prefix))}
  {#each at.names as name (name)}
    {const inner = $derived(`${prefix}${name} / `)}
    {const id = $derived(`stick ${device} ${inner}`)}
    <div class="line" style:padding-left="{depth * STEP}px">
      {@render arrow(id, name)}
      <button class="item folder" title={name} onclick={() => toggle(id)}>{name}</button>
    </div>
    {#if open.has(id)}{@render stick(device, inner, depth + 1)}{/if}
  {/each}
  {#each at.here as l (l.id)}
    <div class="line" style:padding-left="{depth * STEP}px">
      {@render arrow('', '', false)}
      <button class={['item', { sel: isView({ kind: 'playlist', id: l.id }) }]} title={l.name} onclick={() => show({ kind: 'playlist', id: l.id })}>{l.name.slice(prefix.length)} <small>{l.tracks}</small></button>
    </div>
  {/each}
{/snippet}

<section class={['library', { listening }]} aria-label="Library" bind:this={library} style:--sidebar="{sidebar}px" style:--row="{ROW}px">
  <nav aria-label="Sources">
    <div class="sections" role="group" aria-label="Show in the sidebar">
      {#each SECTIONS.filter((x) => !web || x.key !== 'soulseek') as x (x.key)}
        {const note = $derived(x.key === 'soulseek' && loading ? `, ${loading} on the way` : '')}
        <button class={['plain', { sel: section === x.key, over: over === `section ${x.key}` }]} aria-pressed={section === x.key}
          aria-label={x.name + note} title={x.name + note} onclick={() => openSection(x.key)} {...opens(x.key)}>
          <svg class={{ bird: x.key === 'soulseek' }} viewBox={x.key === 'soulseek' ? '-1 0 25 24' : '0 0 24 24'} width="19" height="19" aria-hidden="true"><path d={x.icon} /></svg>
          {#if note}<small>{loading}</small>{/if}
        </button>
      {/each}
    </div>
    <button class={['item', { sel: isView({ kind: 'all' }) }]} onclick={() => show({ kind: 'all' })}>All tracks</button>
    {#if section === 'folders'}
      <h3>Folders <button class="plain" onclick={addFolder} aria-label="Add a folder" title="Add a folder">+</button></h3>
      {#each folders as f (f)}{@render disk(f, 0)}{/each}
    {:else if section === 'playlists'}
      <h3 class={{ ready: dragging || fits(null), over: over === 'new-playlist' && (dragging || fits(null)) }} {...target('new-playlist', () => create('playlist', tracks()), null)}>
        <span>{dragging ? 'Drop for a new playlist' : fits(null) ? 'Drop to take it out of the folder' : 'Playlists'}</span>
        <button class="plain" onclick={() => create('folder')} title="New folder for playlists">+ Folder</button>
        <button class="plain" onclick={() => create('playlist')} aria-label="New playlist" title="New playlist">+</button></h3>
      {@render branchOf(null, 0)}
    {:else if section === 'tags'}
      <h3 class={{ ready: dragging, over: over === 'new-tag' }} {...target('new-tag', () => create('tag', tracks()))}>
        {dragging ? 'Drop for a new tag' : 'Tags'} <button class="plain" onclick={() => create('tag')} aria-label="New tag" title="New tag">+</button></h3>
      {@render nameForm(true, null, 0)}
      {#each tags as t (t.id)}
        <button class={['item', { sel: !online && filter.includes(t.id), over: over === `tag${t.id}` }]} aria-pressed={filter.includes(t.id)} title="Show only tracks with this tag. Drop tracks here to tag them."
          onclick={() => toggleFilter(t.id)} oncontextmenu={(e) => { e.preventDefault(); menu = listMenu = null; tagMenu = { ...place(e, 200, 80), tag: t } }}
          {...target(`tag${t.id}`, () => setTag(t.id, true))}><i class="dot" style:background={tagColor(t.id)}></i>{t.name} <small>{t.tracks}</small></button>
      {:else}
        {#if naming?.what !== 'tag'}<p>Create one with +, then drop tracks on it.</p>{/if}
      {/each}
    {:else if section === 'sticks'}
      {#if web}<button class="item" onclick={addFolder}>Open USB stick or folder…</button>{/if}
      {#if ios}
        <button class="item" onclick={() => onexport('')}>Export playlists to a folder…</button>
      {/if}
      {#each app.snap.devices as dev (dev.id + dev.root)}
        <h3>{dev.name || 'USB stick'}{web ? '' : ` (${base(dev.root)})`}
          <button class="plain" onclick={() => onexport(dev.root)} title="Export playlists for CDJs">Export…</button></h3>
        {#if dev.has_library}
          <button class={['item', { sel: isView({ kind: 'device', key: dev.id }) }]} onclick={() => show({ kind: 'device', key: dev.id })}>All tracks</button>
          {@render stick(dev.id, '', 0)}
        {:else}
          <p>No Rekordbox library</p>
        {/if}
      {:else}
        <p>{web ? 'Open' : 'Plug in'} a USB stick to play from it or to export playlists for CDJs.</p>
      {/each}
    {:else}
      <h3>Soulseek</h3>
      <p>{{ on: 'Connected', connecting: 'Connecting', waiting: 'Trying again soon', off: 'Not connected' }[app.snap.soulseek.state]}{loading ? `. ${loading} on the way.` : ''}</p>
    {/if}
  </nav>
  <Splitter label="Resize the list of playlists" vertical value={sidebar} drag={dragSidebar} onreset={() => (sidebar = SIDEBAR)} />

  {#if online}<Soulseek bind:query />{/if}
  <div class="main" hidden={online}>
    <div class="tools">
      <input id={online ? undefined : 'search'} type="search" placeholder="Search title, artist, album, genre" bind:value={text} onkeydown={(e) => { if (e.key === 'Escape' || e.key === 'Enter') { e.currentTarget.blur(); if (e.key === 'Enter') pick(0) } }} />
      <span>{total.toLocaleString()} {total === 1 ? 'track' : 'tracks'}</span>
      {#if chosen.size > 1}<span>{chosen.size.toLocaleString()} selected</span>{/if}
      {#each tags.filter((t) => filter.includes(t.id)) as t (t.id)}
        <button class="tag" style:--tag={tagColor(t.id)} onclick={() => toggleFilter(t.id)} aria-label="Stop filtering by {t.name}">{t.name} ✕</button>
      {/each}
      {#if dragging && !movable}<span class="busy">To change the order, sort by # first</span>{/if}
      {#if app.snap.waiting > 0}<span class="busy">Analysing, {app.snap.waiting.toLocaleString()} to go</span>{/if}
      <div class="grow"></div>
      {#if current && editable}
        <button onclick={() => rename('playlist', current.id, current.name)}>Rename</button>
        <button onclick={() => removeList(current.id)}>Delete playlist</button>
      {/if}
    </div>
    <div class="table" role="grid" aria-multiselectable="true" aria-rowcount={total} aria-label="Tracks">
      <div class="tr th" role="row">
        {#each columns as c (c.key)}
          <button class="plain c-{c.key}" role="columnheader" aria-label={c.key === 'number' ? 'Number' : undefined} title={c.key === 'number' ? 'Your own order. Drag tracks, or click a number to change it.' : undefined}
            aria-sort={sort === c.key ? (descending ? 'descending' : 'ascending') : 'none'} onclick={() => sortBy(c.key)}>
            {c.name}{sort === c.key ? (descending ? ' ↓' : ' ↑') : ''}
          </button>
          {#if c.key === 'number'}
            <span role="columnheader" aria-label="Cover"></span>
            {#if listening}<span class="c-line" role="columnheader">Preview</span>{/if}
          {/if}
        {/each}
        <span class="c-tags" role="columnheader">Tags</span>
      </div>
      <div class="scroll" role="presentation" bind:this={table} bind:clientHeight={height} onscroll={() => (scroll = table.scrollTop)}
        ondragover={dragover} ondrop={drop} ondragleave={(e) => { if (!table.contains(e.relatedTarget as Node | null)) slot = -1 }}>
        {#if total === 0}
          <div class="empty">
            {#if text}<p>Nothing found for “{text}”.</p>{#if !web}<button onclick={askSoulseek}>Search Soulseek</button>{/if}
            {:else if filter.length}<p>No tracks here with {filter.length > 1 ? 'all of these tags' : 'this tag'}.</p>
            {:else if view.kind === 'playlist'}<p>Open a folder or another playlist and drag tracks from there onto this one.</p>
            {:else if folders.length === 0 && view.kind === 'all'}
              <p>{web ? 'Open a USB stick or a folder with music.' : 'Add a folder with music, or plug in a Rekordbox USB stick.'}</p><button class="primary" onclick={addFolder}>{web ? 'Open USB stick or folder' : 'Add a folder'}</button>
            {:else}<p>No tracks here yet.</p>{/if}
          </div>
        {/if}
        <div style:height="{total * ROW}px" class="space">
          {#each Array.from({ length: Math.max(0, last - first) }, (_, i) => first + i) as i (i)}
            {const r = $derived(row(i))}
            {#if r}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div class={['tr', { sel: chosen.has(key(r)), missing: r.missing }]} role="row" tabindex="-1" style:top="{i * ROW}px"
                aria-selected={chosen.has(key(r))} aria-rowindex={i + 1} draggable={numbering?.line !== key(r)}
                ondragstart={(e) => dragstart(e, i, r)} ondragend={dragend}
                onclick={(e) => click(e, i, r)} ondblclick={() => { if (!ios) autoload(r) }} oncontextmenu={(e) => openMenu(e, i, r)}>
                {#if numbering?.line === key(r)}
                  <input class="c-number" type="text" inputmode="numeric" aria-label="New number of {r.title}" {@attach (e: HTMLInputElement) => { e.focus(); e.select() }} bind:value={numbering.text}
                    onclick={(e) => e.stopPropagation()} ondblclick={(e) => e.stopPropagation()} onblur={saveNumber}
                    onkeydown={(e) => { if (e.key === 'Enter') saveNumber(); else if (e.key === 'Escape') numbering = null }} />
                {:else}
                  <button class="plain c-number" title="Change the number" aria-label="Number {r.number}, change" ondblclick={(e) => e.stopPropagation()}
                    onclick={(e) => { if (e.shiftKey || e.ctrlKey || e.metaKey) return; e.stopPropagation(); numbering = { line: key(r), was: r.number, text: String(r.number) } }}>{r.number}</button>
                {/if}
                {#if listening}
                  {const on = $derived(preview.playing(r.id))}
                  {const mine = $derived(app.snap.decks[0].track?.row.id === r.id)}
                  <button class={['cover', { on }]} aria-label="{on ? 'Pause' : 'Play'} {r.title}" onclick={() => preview.toggle(r.id)} ondblclick={(e) => e.stopPropagation()}>
                    <Art id={r.id} size={34} /><b aria-hidden="true"><PlayIcon playing={on} size={12} /></b></button>
                  <span class="c-line"><Strip line={preview.lines.get(r.id)} at={mine ? app.frame.decks[0].position / (r.duration || 1) : 0} label="Outline of {r.title}" onseek={(x) => void preview.play(r.id, x)} /></span>
                {:else}<Art id={r.id} size={24} />{/if}
                <span class="c-title" title={r.path}>
                  {#each DECKS as d (d)}{#if app.snap.decks[d].track?.row.id === r.id}<i style:background="var(--deck{d + 1})">{d + 1}</i>{/if}{/each}{r.title}</span>
                <span class="c-artist">{r.artist}</span>
                <span class="c-album">{r.album}</span>
                <span class="c-bpm"><Bpm track={r.id} shown={r.bpm?.toFixed(1) ?? ''} own={r.bpm} onset={(bpm) => app.call('set_track_bpm', { id: r.id, bpm })} /></span>
                <span class="c-meter">
                  {#if r.meter}<button class={['plain', { check: r.check_meter }]} title={r.check_meter ? 'Not sure. Click to choose the meter.' : 'Change the meter'}
                    onclick={(e) => { e.stopPropagation(); meterFor = { ...place(e, 345, 300), row: r } }}>{r.meter}{r.check_meter ? ' ?' : ''}</button>{/if}
                </span>
                <span class="c-key">{r.camelot ?? ''}</span>
                <span class="c-duration">{clock(r.duration)}</span>
                <span class="c-genre">{r.genre}</span>
                <span class="c-tags">{#each tags.filter((t) => r.tags.includes(t.id)) as t (t.id)}<b class="tag" style:--tag={tagColor(t.id)}>{t.name}</b>{/each}</span>
              </div>
            {/if}
          {/each}
          {#if slot >= 0}<div class="slot" style:top="{slot * ROW - 1}px"></div>{/if}
        </div>
      </div>
    </div>
  </div>

  {#if menu}
    <div class="popover menu" role="menu" style:left="{menu.x}px" style:top="{menu.y}px">
      {#each layout.decks as d (d)}<button role="menuitem" class="plain" onclick={() => { app.load(d, menu!.row.id); menu = null }}>Load on deck {d + 1}</button>{/each}
      {#if editable}<button role="menuitem" class="plain" onclick={() => { void removeEntries(); menu = null }}>Remove from this playlist</button>{/if}
      <hr />
      {#each tags as t (t.id)}
        {const on = $derived(common.includes(t.id))}
        <button role="menuitemcheckbox" aria-checked={on} class="plain" onclick={() => setTag(t.id, !on)}><i class="dot" style:background={tagColor(t.id)}></i>{t.name}{on ? ' ✓' : ''}</button>
      {/each}
      <button role="menuitem" class="plain" onclick={() => { create('tag', tracks()); menu = null }}>New tag…</button>
      <hr />
      {#each own as l (l.id)}{#if l.id !== current?.id}<button role="menuitem" class="plain" onclick={() => { void add(l.id); menu = null }}>Add to {fullName(l, groups)}</button>{/if}{/each}
      <button role="menuitem" class="plain" onclick={() => { create('playlist', tracks()); menu = null }}>New playlist…</button>
    </div>
  {/if}
  {#if tagMenu}
    <div class="popover menu" role="menu" style:left="{tagMenu.x}px" style:top="{tagMenu.y}px">
      <button role="menuitem" class="plain" onclick={() => { const { id, name } = tagMenu!.tag; naming = { what: 'tag', id, name, tracks: [], folder: null }; tagMenu = null }}>Rename</button>
      <button role="menuitem" class="plain" onclick={() => { void removeTag(tagMenu!.tag.id); tagMenu = null }}>Delete and take it off {tagMenu.tag.tracks} {tagMenu.tag.tracks === 1 ? 'track' : 'tracks'}</button>
    </div>
  {/if}
  {#if listMenu}
    {const { what, id, name } = $derived(listMenu)}
    <!-- Closing comes last: `id` is gone with the menu. -->
    {const go = (f: () => unknown) => () => { void f(); listMenu = null }}
    <div class="popover menu" role="menu" style:left="{listMenu.x}px" style:top="{listMenu.y}px">
      {#if what === 'folder'}
        <button role="menuitem" class="plain" onclick={go(() => create('playlist', [], id))}>New playlist in here</button>
        <button role="menuitem" class="plain" onclick={go(() => create('folder', [], id))}>New folder in here</button>
        <hr />
      {/if}
      <button role="menuitem" class="plain" onclick={go(() => rename(what, id, name))}>Rename</button>
      {#if what === 'folder'}<button role="menuitem" class="plain" onclick={go(() => removeGroup(id))}>Delete folder, keep its playlists</button>
      {:else}<button role="menuitem" class="plain" onclick={go(() => removeList(id))}>Delete playlist</button>{/if}
    </div>
  {/if}
  <div class="ghost" bind:this={ghost} aria-hidden="true"></div>
  {#if meterFor}
    <div class="float" style:left="{meterFor.x}px" style:top="{meterFor.y}px">
      <MeterPicker onclose={() => (meterFor = null)} onpick={(meter) => { const id = meterFor!.row.id; meterFor = null; void app.call('set_track_meter', { id, meter }) }} />
    </div>
  {/if}
</section>

<style>
  .library { display: grid; grid-template-columns: min(var(--sidebar), 50%) auto minmax(0, 1fr); grid-template-rows: minmax(0, 1fr); min-height: 0; background: var(--sheet); }
  nav { overflow-y: auto; padding: 0 6px 8px; background: inherit; }
  .sections { position: sticky; top: 0; z-index: 1; display: flex; margin: 0 -6px 6px; padding: 4px 6px 0; background: inherit; border-bottom: 1px solid var(--line); }
  .sections button { position: relative; flex: 1; min-width: 0; min-height: 34px; padding: 0; display: grid; place-content: center; color: var(--muted); border-radius: var(--radius) var(--radius) 0 0; }
  .sections .sel { color: var(--text); border-bottom: 2px solid var(--text); border-radius: 0; }
  .sections svg { fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; pointer-events: none; }
  /* One pixel of the bird is one on screen. */
  .sections .bird { width: 25px; height: 24px; fill: currentColor; stroke: none; }
  .sections small { position: absolute; top: 2px; left: calc(50% + 5px); min-width: 14px; padding: 0 3px; border-radius: 7px; background: var(--shared); color: var(--on-accent); font-size: 10px; line-height: 14px; pointer-events: none; }
  h3 { display: flex; align-items: center; justify-content: space-between; margin: 10px 2px 2px 8px; font-size: 11.5px; font-weight: 600; color: var(--muted); overflow: hidden; white-space: nowrap; }
  h3 button { min-height: 22px; padding: 0 7px; }
  .ready > span { pointer-events: none; }
  h3 > span { flex: 1; overflow: hidden; text-overflow: ellipsis; }
  .arrow { flex: none; width: 18px; min-height: 0; padding: 0; color: var(--muted); transition: rotate 0.1s; }
  .arrow.down { rotate: 90deg; }
  .line .item { min-width: 0; padding-left: 5px; }
  .folder { font-weight: 600; }
  .item { width: 100%; text-align: left; background: none; border: 0; overflow: hidden; text-overflow: ellipsis; }
  .item.sel { background: var(--hover); }
  .item small { color: var(--muted); margin-left: 4px; }
  /* Otherwise moving across the count would look like leaving the playlist. */
  .item :global(*), .ready button { pointer-events: none; }
  h3.ready { color: var(--shared-text); }
  .over { outline: 2px solid var(--shared); outline-offset: -2px; border-radius: 6px; background: var(--hover); }
  .dot { display: inline-block; width: 8px; height: 8px; border-radius: 50%; margin-right: 7px; }
  .tag { display: inline-block; font-weight: 500; font-size: 11.5px; line-height: 17px; padding: 0 7px; margin-right: 4px; border-radius: 9px; color: color-mix(in srgb, var(--tag) var(--tag-ink), var(--text)); background: color-mix(in srgb, var(--tag) 18%, transparent); }
  button.tag { border: 0; min-height: 22px; margin: 0; }
  .slot { position: absolute; left: 0; right: 0; height: 2px; background: var(--shared); pointer-events: none; }
  .ghost { position: fixed; top: -100px; left: 0; max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; padding: 5px 11px; border-radius: 7px; background: var(--shared); color: var(--on-accent); font-weight: 600; }
  .line { display: flex; }
  .del { opacity: 0; padding: 0 6px; color: var(--muted); }
  .line:hover .del, .del:focus-visible { opacity: 1; }
  nav p { margin: 2px 8px; color: var(--muted); }
  nav input { width: 100%; }
  .main { display: grid; grid-template-rows: auto minmax(0, 1fr); min-width: 0; min-height: 0; }
  .main[hidden] { display: none; }
  .tools { display: flex; gap: 12px; align-items: center; padding: 6px 10px; color: var(--muted); }
  .tools input { width: min(340px, 40%); }
  .busy { color: var(--shared-text); }
  .grow { flex: 1; }
  .table { display: grid; grid-template-rows: auto minmax(0, 1fr); min-height: 0; }
  .tr { display: grid; grid-template-columns: 46px 24px minmax(0, 3fr) minmax(0, 2fr) minmax(0, 1.6fr) 62px 74px 48px 54px minmax(0, 1.1fr) minmax(0, 1.7fr); height: var(--row); align-items: center; padding: 0 12px; gap: 10px; }
  .listening .tr { grid-template-columns: 46px 34px minmax(110px, 2.2fr) minmax(0, 3fr) minmax(0, 2fr) minmax(0, 1.6fr) 62px 74px 48px 54px minmax(0, 1.1fr) minmax(0, 1.4fr); }
  .listening .space .tr { border-bottom: 1px solid var(--line); }
  .space .c-line { height: 24px; }
  .cover { position: relative; min-height: 0; padding: 0; border: 0; background: none; }
  .cover b { position: absolute; inset: 0; width: 24px; height: 24px; margin: auto; display: grid; place-content: center; border-radius: 50%; color: #fff; background: #17181acc; opacity: 0; }
  .tr:hover .cover b, .cover:focus-visible b, .cover.on b { opacity: 1; }
  .th { border-block: 1px solid var(--line); height: 28px; padding-right: 23px; }
  .th .c-tags, .th .c-line { color: var(--muted); font-size: 12px; }
  .th button { min-height: 0; padding: 0; text-align: left; color: var(--muted); font-size: 12px; overflow: hidden; }
  .scroll { overflow-y: scroll; position: relative; }
  .space { position: relative; }
  .space .tr { position: absolute; left: 0; right: 0; user-select: none; }
  .space .tr:focus { outline: none; }
  .space .tr:hover { background: var(--row); }
  .space .tr.sel { background: var(--row-sel); }
  .missing { opacity: 0.42; }
  .tr span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tr .c-bpm, .tr .c-duration, .tr .c-number { text-align: right; }
  .space .c-number { width: 100%; min-width: 0; min-height: 22px; padding: 0 4px; color: var(--muted); }
  .space input.c-number { color: var(--text); user-select: text; }
  .c-artist, .c-album, .c-genre { color: var(--soft); }
  .c-title i { display: inline-block; font-style: normal; font-size: 10px; font-weight: 700; color: var(--on-accent); border-radius: 3px; padding: 0 4px; margin-right: 6px; }
  .c-meter button { min-height: 22px; padding: 0 5px; margin-left: -5px; }
  .th .c-meter { padding: 0; }
  .check { color: var(--warn-text); }
  .empty { position: absolute; inset: 0; display: grid; place-content: center; justify-items: center; color: var(--muted); z-index: 1; }
  .menu { position: fixed; display: grid; padding: 5px; min-width: 180px; max-width: 320px; max-height: 60vh; overflow-y: auto; }
  .menu button { text-align: left; overflow: hidden; text-overflow: ellipsis; }
  hr { width: 100%; border: 0; border-top: 1px solid var(--line); margin: 4px 0; }
  .float { position: fixed; z-index: 30; }
</style>

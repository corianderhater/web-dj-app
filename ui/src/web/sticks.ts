/** USB sticks and folders that the user opens. */
import { host } from './host'

export const canWrite = 'showDirectoryPicker' in window
type Handle = FileSystemDirectoryHandle & {
  queryPermission(o: { mode: 'read' | 'readwrite' }): Promise<PermissionState>
  requestPermission(o: { mode: 'read' | 'readwrite' }): Promise<PermissionState>
}
type Pick = (o: { id: string; mode: 'read' | 'readwrite' }) => Promise<Handle>

const open = new Map<string, Handle | null>()

/** The browser's name for the root of a drive can be empty or a bare `\`. */
const nameOf = (name: string) => name.replace(/[/\\]/g, '').trim() || 'USB stick'

/** Another folder of the same name must not take the place of the first. */
async function place(handle: Handle): Promise<string> {
  const base = nameOf(handle.name)
  for (let n = 1; ; n++) {
    const name = n === 1 ? base : `${base} (${n})`
    const there = open.get(name)
    if (!open.has(name) || (there && await there.isSameEntry(handle))) return name
  }
}

async function use(name: string, handle: Handle | null, files: File[] = []): Promise<string> {
  await host.mount(name, handle ?? files)
  open.set(name, handle)
  await host.invoke('opened', { path: `/sticks/${name}` })
  return `/sticks/${name}`
}

/** Asks for a stick or folder. Returns its path, or nothing if the user changed their mind. */
export async function choose(mode: 'read' | 'readwrite' = 'read'): Promise<string | null> {
  if (!canWrite) return chooseFiles()
  let handle: Handle
  try {
    handle = await (window as unknown as { showDirectoryPicker: Pick }).showDirectoryPicker({ id: 'music', mode })
  } catch (e) {
    if (e instanceof DOMException && e.name === 'AbortError') return null
    throw e
  }
  const name = await place(handle)
  await remember(name, handle).catch(() => {})
  return use(name, handle)
}

function chooseFiles() {
  return new Promise<string | null>((done, fail) => {
    const input = Object.assign(document.createElement('input'), { type: 'file', webkitdirectory: true })
    input.oncancel = () => done(null)
    input.onchange = () => {
      const files = [...(input.files ?? [])]
      if (!files.length) return fail('There are no files in this folder.')
      use(nameOf(files[0]!.webkitRelativePath.split('/')[0]!), null, files).then(done, fail)
    }
    input.click()
  })
}

/** Writing is allowed separately, and only asked for when the user exports. */
export async function allowWriting(root: string) {
  const handle = open.get(root.split('/')[2] ?? '')
  if (!handle) throw 'This browser cannot write to sticks. Use Chrome or Edge on a computer.'
  if (await handle.requestPermission({ mode: 'readwrite' }) !== 'granted') throw 'Nothing was exported, because the browser was not allowed to write to the stick.'
}

// Sticks from earlier visits -----------------------------------------------------

function store<T>(mode: IDBTransactionMode, f: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  return new Promise((ok, no) => {
    const o = indexedDB.open('sticks', 1)
    o.onupgradeneeded = () => o.result.createObjectStore('sticks')
    o.onerror = () => no(o.error)
    o.onsuccess = () => {
      const r = f(o.result.transaction('sticks', mode).objectStore('sticks'))
      r.onsuccess = () => ok(r.result)
      r.onerror = () => no(r.error)
      r.transaction!.oncomplete = () => o.result.close()
    }
  })
}
const remember = (name: string, handle: Handle) => store('readwrite', (s) => s.put(handle, name))

export async function earlier(): Promise<string[]> {
  if (!canWrite) return []
  return (await store('readonly', (s) => s.getAllKeys()).catch(() => [])).map(String)
}
export async function forget(name: string) { await store('readwrite', (s) => s.delete(name)) }

export async function reopen(name: string): Promise<string | null> {
  const handle = await store('readonly', (s) => s.get(name)) as Handle | undefined
  if (!handle) return null
  if (await handle.requestPermission({ mode: 'read' }) !== 'granted') return null
  try {
    for await (const _ of handle.values()) break
  } catch {
    throw `“${name}” is not plugged in.`
  }
  return use(name, handle)
}

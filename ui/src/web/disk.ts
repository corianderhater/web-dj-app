/// <reference lib="webworker" />
/** All files of the app. Its threads ask through their ports and sleep until the answer is
 *  there, so that the app can use files as anywhere else.
 *
 *  `/data` and `/tmp` are the browser's private storage; `/sticks/<name>` are folders that the
 *  user has opened. A browser replaces a file only when writing has finished. That suits how
 *  this app writes to sticks, with `name.part` or `name.tmp` renamed to `name` at the end: the
 *  data goes to a hidden copy of `name`, which takes its place at the rename. */
import { FileFolder, type AnyFile, type AnyFolder } from './files'
import { Errno, type DiskCall, type DiskSetup } from './shared'

declare const self: DedicatedWorkerGlobalScope

const enum Kind { dir = 3, file = 4 }
const AHEAD = 1 << 18
const GATHER = 1 << 20

class Fail extends Error {
  constructor(readonly errno: Errno) { super(`errno ${errno}`) }
}

interface Shared { handle: FileSystemSyncAccessHandle; uses: number }
interface Writing {
  target: string; folder: AnyFolder; name: string; out: FileSystemWritableFileStream
  /** The file was not there before. */
  fresh: boolean; size: number; parts: Uint8Array<ArrayBuffer>[]; held: number; partsAt: number
}
interface Open {
  path: string; pos: number; append: boolean
  own?: Shared
  file?: File; ahead?: Uint8Array; aheadAt?: number
  writing?: Writing
  names?: [string, Kind][]
}

let memory: WebAssembly.Memory
const root = navigator.storage.getDirectory()
const mounts = new Map<string, AnyFolder>()
const open = new Map<number, Open>()
/** Private files that are open; a browser lets each be opened only once. */
const own = new Map<string, Shared | Promise<Shared>>()
/** Written and closed, but not renamed yet. */
const finished = new Map<string, Writing>()
const folders = new Map<string, AnyFolder>()
let nextFd = 4
const reader = new FileReaderSync()
const isPrivate = (path: string) => /^\/(data|tmp)(\/|$)/.test(path)
const text = new TextEncoder()

function split(path: string): [folder: string, name: string] {
  const i = path.lastIndexOf('/')
  return [path.slice(0, i) || '/', path.slice(i + 1)]
}
function clean(path: string) {
  const out: string[] = []
  for (const p of path.split('/')) {
    if (p === '..') out.pop()
    else if (p && p !== '.') out.push(p)
  }
  return '/' + out.join('/')
}

async function folder(path: string, create = false): Promise<AnyFolder> {
  const known = folders.get(path)
  if (known) return known
  const [up, name] = split(path)
  let found: AnyFolder
  if (path === '/data' || path === '/tmp') found = await (await root).getDirectoryHandle(name, { create: true })
  else if (up === '/sticks') {
    const m = mounts.get(name)
    if (!m) throw new Fail(Errno.noent)
    return m
  } else if (up === '/') throw new Fail(Errno.noent)
  else found = await (await folder(up)).getDirectoryHandle(name, { create })
  folders.set(path, found)
  return found
}
function forget(path: string) {
  for (const p of folders.keys()) if (p === path || p.startsWith(path + '/')) folders.delete(p)
}
async function fileAt(path: string, create = false): Promise<AnyFile> {
  const [up, name] = split(path)
  if (up === '/' || up === '/sticks') throw new Fail(await isFolder(path) ? Errno.isdir : Errno.noent)
  return (await folder(up)).getFileHandle(name, { create })
}
async function isFolder(path: string) {
  if (path === '/' || path === '/sticks') return true
  try { await folder(path); return true } catch { return false }
}
async function exists(path: string) {
  try { await fileAt(path); return true } catch { return isFolder(path) }
}

async function openOwn(path: string, create: boolean): Promise<Shared> {
  const known = own.get(path)
  if (known) {
    const s = await known
    s.uses++
    return s
  }
  const p = fileAt(path, create).then(async (f) => ({ handle: await (f as FileSystemFileHandle).createSyncAccessHandle(), uses: 1 }))
  own.set(path, p)
  try {
    const s = await p
    own.set(path, s)
    return s
  } catch (e) {
    own.delete(path)
    throw e
  }
}

function stat(kind: Kind, size: number, modified: number) { return [kind, size, modified] }

async function statPath(path: string) {
  const w = finished.get(path) ?? [...open.values()].find((o) => o.writing && o.path === path)?.writing
  if (w) return stat(Kind.file, w.size, Date.now())
  const s = own.get(path)
  if (s && !(s instanceof Promise)) return stat(Kind.file, s.handle.getSize(), Date.now())
  if (path === '/' || path === '/sticks' || folders.has(path)) {
    // A stick may have been pulled out since.
    if (path.startsWith('/sticks/')) await alive(await folder(path))
    return stat(Kind.dir, 0, 0)
  }
  let handle: AnyFile
  try {
    handle = await fileAt(path)
  } catch (e) {
    if (errno(e) !== Errno.noent && await isFolder(path)) return stat(Kind.dir, 0, 0)
    throw e
  }
  if (unborn(path)) throw new Fail(Errno.noent)
  const f = await handle.getFile()
  return stat(Kind.file, f.size, f.lastModified)
}
/** A file that a browser has made empty, to be filled at the rename. */
const unborn = (path: string) =>
  [...finished.values(), ...[...open.values()].flatMap((o) => o.writing ?? [])].some((w) => w.fresh && w.target === path)

async function alive(f: AnyFolder) {
  for await (const _ of f.values()) break
}

async function list(path: string): Promise<[string, Kind][]> {
  if (path === '/') return [['data', Kind.dir], ['tmp', Kind.dir], ['sticks', Kind.dir]]
  if (path === '/sticks') {
    const there: [string, Kind][] = []
    for (const [name, f] of mounts) {
      try {
        await alive(f)
        there.push([name, Kind.dir])
      } catch { forget(`/sticks/${name}`) }
    }
    return there
  }
  const out: [string, Kind][] = []
  for await (const e of (await folder(path)).values()) {
    // Chrome shows the hidden copies of files that are being written.
    if (!e.name.endsWith('.crswap')) out.push([e.name, e.kind === 'directory' ? Kind.dir : Kind.file])
  }
  return out
}

async function startWriting(path: string, keep: boolean): Promise<Writing> {
  const target = path.replace(/\.(part|tmp)$/, '')
  const [up, name] = split(target)
  const f = await folder(up)
  const fresh = !(await exists(target))
  const handle = await f.getFileHandle(name, { create: true })
  const out = await handle.createWritable({ keepExistingData: keep })
  const size = keep ? (await handle.getFile()).size : 0
  return { target, folder: f, name, out, fresh, size, parts: [], held: 0, partsAt: 0 }
}
async function flush(w: Writing) {
  if (!w.held) return
  const { parts, partsAt } = w
  ;[w.parts, w.held] = [[], 0]
  await w.out.write({ type: 'write', position: partsAt, data: new Blob(parts) })
}
async function finish(w: Writing) {
  await flush(w)
  await w.out.close()
}
async function discard(w: Writing) {
  await w.out.abort().catch(() => {})
  if (w.fresh) await w.folder.removeEntry(w.name).catch(() => {})
}

function get(fd: number): Open {
  const o = open.get(fd)
  if (!o) throw new Fail(Errno.badf)
  return o
}
const view = (at: number, size: number) => new Uint8Array(memory.buffer, at, size)

/** The bytes at `at`, as many as are at hand. Small reads are served from a larger one. */
function readFile(o: Open, at: number, into: Uint8Array): number {
  const size = o.file!.size
  if (at >= size) return 0
  const have = o.ahead && at >= o.aheadAt! && at < o.aheadAt! + o.ahead.length
  if (!have) {
    const n = Math.max(into.length, AHEAD)
    o.ahead = new Uint8Array(reader.readAsArrayBuffer(o.file!.slice(at, Math.min(size, at + n))))
    o.aheadAt = at
  }
  const from = at - o.aheadAt!
  const part = o.ahead!.subarray(from, from + into.length)
  into.set(part)
  return part.length
}

async function run(c: DiskCall): Promise<number[]> {
  switch (c.op) {
    case 'open': {
      const path = clean(c.path)
      const dir = await isFolder(path)
      if (c.directory || dir) {
        if (!dir) throw new Fail(await exists(path) ? Errno.notdir : Errno.noent)
        if (c.write || c.create) throw new Fail(Errno.isdir)
        open.set(nextFd, { path, pos: 0, append: false, names: await list(path) })
        return [nextFd++]
      }
      if (c.exclusive && await exists(path)) throw new Fail(Errno.exist)
      const o: Open = { path, pos: 0, append: c.append }
      if (isPrivate(path)) {
        o.own = await openOwn(path, c.create)
        if (c.truncate) o.own.handle.truncate(0)
      } else if (c.write) {
        if (!c.create && !(await exists(path))) throw new Fail(Errno.noent)
        o.writing = await startWriting(path, !c.truncate && await exists(path))
      } else {
        o.file = await (await fileAt(path)).getFile()
      }
      open.set(nextFd, o)
      return [nextFd++]
    }
    case 'close': {
      const o = get(c.fd)
      open.delete(c.fd)
      if (o.own && !--o.own.uses) {
        own.delete(o.path)
        o.own.handle.close()
      }
      if (o.writing) {
        const w = o.writing
        if (w.target === o.path) await finish(w)
        else {
          await flush(w)
          finished.set(o.path, w)
        }
      }
      return []
    }
    case 'read': {
      const o = get(c.fd)
      let at = c.at ?? o.pos
      let total = 0
      for (const [to, size] of c.iovs) {
        let n = 0
        if (o.own) n = o.own.handle.read(view(to, size), { at })
        else if (o.file) {
          // To the end of the part, unless the file ends first.
          for (let got = 1; got && n < size; n += got) got = readFile(o, at + n, view(to + n, size - n))
        } else throw new Fail(o.names ? Errno.isdir : Errno.notsup)
        at += n
        total += n
        if (n < size) break
      }
      if (c.at === null) o.pos = at
      return [total]
    }
    case 'write': {
      const o = get(c.fd)
      const size = o.own?.handle.getSize() ?? o.writing?.size
      if (size === undefined) throw new Fail(Errno.badf)
      let at = o.append ? size : c.at ?? o.pos
      let total = 0
      for (const [from, n] of c.iovs) {
        if (o.own) {
          if (o.own.handle.write(view(from, n), { at }) < n) throw new Fail(Errno.nospc)
        } else {
          const w = o.writing!
          if (w.held && at !== w.partsAt + w.held) await flush(w)
          if (!w.held) w.partsAt = at
          w.parts.push(view(from, n).slice() as Uint8Array<ArrayBuffer>)
          w.held += n
          w.size = Math.max(w.size, at + n)
          if (w.held >= GATHER) await flush(w)
        }
        at += n
        total += n
      }
      if (c.at === null) o.pos = at
      return [total]
    }
    case 'seek': {
      const o = get(c.fd)
      const size = o.own?.handle.getSize() ?? o.writing?.size ?? o.file?.size ?? 0
      const to = c.by + (c.from === 0 ? 0 : c.from === 1 ? o.pos : size)
      if (to < 0) throw new Fail(Errno.inval)
      o.pos = to
      return [to]
    }
    case 'size': {
      const o = get(c.fd)
      if (o.own) o.own.handle.truncate(c.size)
      else if (o.writing) {
        await flush(o.writing)
        await o.writing.out.truncate(c.size)
        o.writing.size = c.size
      } else throw new Fail(Errno.badf)
      return []
    }
    case 'sync': {
      const o = get(c.fd)
      o.own?.handle.flush()
      if (o.writing) await flush(o.writing)
      return []
    }
    case 'fdstat': {
      const o = get(c.fd)
      if (o.names) return stat(Kind.dir, 0, 0)
      if (o.file) return stat(Kind.file, o.file.size, o.file.lastModified)
      return stat(Kind.file, o.own?.handle.getSize() ?? o.writing!.size, Date.now())
    }
    case 'stat': return statPath(clean(c.path))
    case 'list': {
      const names = get(c.fd).names
      if (!names) throw new Fail(Errno.notdir)
      const out = new Uint8Array(c.size)
      let used = 0
      for (let i = c.cookie; i < names.length && used < c.size; i++) {
        const [name, kind] = names[i]!
        const bytes = text.encode(name)
        const entry = new Uint8Array(24 + bytes.length)
        const d = new DataView(entry.buffer)
        d.setBigUint64(0, BigInt(i + 1), true)
        // Any number but 0, which would make the C library look for the real one.
        d.setBigUint64(8, BigInt(i + 1), true)
        d.setUint32(16, bytes.length, true)
        d.setUint8(20, kind)
        entry.set(bytes, 24)
        // A cut entry tells the reader to ask again from there.
        const part = entry.subarray(0, c.size - used)
        out.set(part, used)
        used += part.length
      }
      view(c.at, used).set(out.subarray(0, used))
      return [used]
    }
    case 'mkdir': {
      const path = clean(c.path)
      if (await exists(path)) throw new Fail(Errno.exist)
      await folder(path, true)
      return []
    }
    case 'rmdir': {
      const path = clean(c.path)
      const [up, name] = split(path)
      await folder(path)
      await (await folder(up)).removeEntry(name)
      forget(path)
      return []
    }
    case 'unlink': {
      const path = clean(c.path)
      const w = finished.get(path)
      if (w) {
        finished.delete(path)
        await discard(w)
        return []
      }
      await fileAt(path)
      const [up, name] = split(path)
      await (await folder(up)).removeEntry(name)
      return []
    }
    case 'rename': {
      const [from, to] = [clean(c.path), clean(c.to)]
      const w = finished.get(from)
      if (w) {
        if (w.target !== to) throw new Fail(Errno.notsup)
        finished.delete(from)
        await finish(w)
        return []
      }
      if (!isPrivate(from) || !isPrivate(to)) throw new Fail(Errno.notsup)
      const file = await fileAt(from) as FileSystemFileHandle & { move(to: FileSystemDirectoryHandle, name: string): Promise<void> }
      const [up, name] = split(to)
      const into = await folder(up) as FileSystemDirectoryHandle
      await into.removeEntry(name).catch(() => {})
      await file.move(into, name)
      return []
    }
  }
}

function errno(e: unknown): Errno {
  if (e instanceof Fail) return e.errno
  switch (e instanceof DOMException ? e.name : '') {
    case 'NotFoundError': return Errno.noent
    case 'TypeMismatchError': return Errno.notdir
    case 'NotAllowedError': case 'NoModificationAllowedError': return Errno.access
    case 'InvalidModificationError': return Errno.notempty
    case 'QuotaExceededError': return Errno.nospc
    case 'SecurityError': return Errno.access
  }
  // Names that this system does not allow.
  if (e instanceof TypeError) return Errno.inval
  return Errno.io
}

self.onmessage = ({ data }: MessageEvent<DiskSetup>) => {
  if ('memory' in data) memory = data.memory
  else if ('mount' in data) {
    forget(`/sticks/${data.mount}`)
    mounts.set(data.mount, Array.isArray(data.handle) ? FileFolder.of(data.handle) : data.handle)
    postMessage({ mounted: data.mount })
  } else {
    const waiting = new Int32Array(data.reply, 0, 1)
    const result = new Float64Array(data.reply)
    data.thread.onmessage = async ({ data: call }: MessageEvent<DiskCall>) => {
      let code = Errno.ok
      try {
        const r = await run(call)
        r.forEach((v, i) => (result[i + 2] = v))
      } catch (e) {
        code = errno(e)
        if (code === Errno.io) console.warn('disk', call, e)
      }
      result[1] = code
      Atomics.store(waiting, 0, 1)
      Atomics.notify(waiting, 0)
    }
  }
}

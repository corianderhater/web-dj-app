/// <reference lib="webworker" />
/** One thread of the app, with the system calls it needs (WASI preview 1). */
import { Errno, type DiskCall, type FromThread, type Iovs, type ThreadMessage, type ThreadSetup } from './shared'

declare const self: DedicatedWorkerGlobalScope

let setup: ThreadSetup
let app: WebAssembly.Instance
const enc = new TextEncoder()
const dec = new TextDecoder()
const say = (m: FromThread, transfer: Transferable[] = []) => self.postMessage(m, transfer)

// The memory can grow in any thread, so it is looked at anew each time.
const bytes = (at: number, size: number) => new Uint8Array(setup.memory.buffer, at, size)
const data = () => new DataView(setup.memory.buffer)
/** Shared memory cannot be decoded in place. */
const string = (at: number, size: number) => dec.decode(bytes(at, size).slice())

let diskWait: Int32Array
let diskResult: Float64Array
function disk(call: DiskCall): Errno {
  Atomics.store(diskWait, 0, 0)
  setup.disk.postMessage(call)
  Atomics.wait(diskWait, 0, 0)
  return diskResult[1]!
}
const got = (i: number) => diskResult[i + 2]!

function iovs(at: number, count: number): Iovs {
  const d = data()
  return Array.from({ length: count }, (_, i) => [d.getUint32(at + i * 8, true), d.getUint32(at + i * 8 + 4, true)])
}

const ROOT = 3
/** Folders that are open, for paths relative to them. */
const dirs = new Map<number, string>([[ROOT, '/']])
const join = (fd: number, at: number, size: number) => {
  const p = string(at, size)
  return p.startsWith('/') ? p : `${dirs.get(fd) ?? ''}/${p}`
}

const now = (clock: number) => BigInt(Math.round((clock === 0 ? Date.now() : performance.timeOrigin + performance.now()) * 1e6))
const never = new Int32Array(new SharedArrayBuffer(4))

function filestat(at: number) {
  const d = data()
  bytes(at, 64).fill(0)
  d.setBigUint64(at + 8, 1n, true)
  d.setUint8(at + 16, got(0))
  d.setBigUint64(at + 24, 1n, true)
  d.setBigUint64(at + 32, BigInt(got(1)), true)
  for (const o of [40, 48, 56]) d.setBigUint64(at + o, BigInt(Math.round(got(2))) * 1000000n, true)
}

let line = ''
function print(list: Iovs) {
  let n = 0
  for (const [at, size] of list) {
    line += string(at, size)
    n += size
  }
  const lines = line.split('\n')
  line = lines.pop()!
  for (const l of lines) say({ log: l })
  return n
}

function transfer(op: 'read' | 'write', fd: number, at: number, count: number, offset: bigint | null, done: number) {
  const list = iovs(at, count)
  if (fd < ROOT) {
    data().setUint32(done, op === 'write' ? print(list) : 0, true)
    return Errno.ok
  }
  const e = disk({ op, fd, iovs: list, at: offset === null ? null : Number(offset) })
  if (!e) data().setUint32(done, got(0), true)
  return e
}

function environment() { return [`UTC_OFFSET=${setup.utcOffset}`].map((v) => enc.encode(v + '\0')) }
function strings(list: Uint8Array[], pointers: number, at: number) {
  for (const s of list) {
    data().setUint32(pointers, at, true)
    bytes(at, s.length).set(s)
    pointers += 4
    at += s.length
  }
  return Errno.ok
}
function sizes(list: Uint8Array[], count: number, total: number) {
  data().setUint32(count, list.length, true)
  data().setUint32(total, list.reduce((n, s) => n + s.length, 0), true)
  return Errno.ok
}

const OPEN = { create: 1, directory: 2, exclusive: 4, truncate: 8 }
const RIGHT_WRITE = 64n

const wasi: Record<string, (...a: never[]) => unknown> = {
  args_sizes_get: (count: number, total: number) => sizes([], count, total),
  args_get: () => Errno.ok,
  environ_sizes_get: (count: number, total: number) => sizes(environment(), count, total),
  environ_get: (pointers: number, at: number) => strings(environment(), pointers, at),
  clock_res_get: (_: number, at: number) => (data().setBigUint64(at, 1000n, true), Errno.ok),
  clock_time_get: (clock: number, _: bigint, at: number) => (data().setBigUint64(at, now(clock), true), Errno.ok),
  random_get(at: number, size: number) {
    const r = new Uint8Array(size)
    for (let i = 0; i < size; i += 65536) crypto.getRandomValues(r.subarray(i, i + 65536))
    bytes(at, size).set(r)
    return Errno.ok
  },
  sched_yield: () => Errno.ok,
  proc_exit(code: number) { throw new Error(`the app ended with code ${code}`) },
  /** Only used for sleeping. */
  poll_oneoff(subscriptions: number, events: number, count: number, done: number) {
    const d = data()
    let first = 0
    let wait = Infinity
    for (let i = 0; i < count; i++) {
      const s = subscriptions + i * 48
      if (d.getUint8(s + 8) !== 0) return Errno.notsup
      let ns = d.getBigUint64(s + 24, true)
      if (d.getUint16(s + 40, true) & 1) ns -= now(d.getUint32(s + 16, true))
      if (Number(ns) / 1e6 < wait) [first, wait] = [s, Number(ns) / 1e6]
    }
    if (wait > 0) Atomics.wait(never, 0, 0, wait)
    bytes(events, 32).fill(0)
    d.setBigUint64(events, d.getBigUint64(first, true), true)
    d.setUint32(done, 1, true)
    return Errno.ok
  },
  fd_prestat_get(fd: number, at: number) {
    if (fd !== ROOT) return Errno.badf
    data().setUint8(at, 0)
    data().setUint32(at + 4, 1, true)
    return Errno.ok
  },
  fd_prestat_dir_name: (_: number, at: number, size: number) => (bytes(at, size).set(enc.encode('/').subarray(0, size)), Errno.ok),
  fd_fdstat_get(fd: number, at: number) {
    if (fd > ROOT) {
      const e = disk({ op: 'fdstat', fd })
      if (e) return e
    }
    bytes(at, 24).fill(0)
    data().setUint8(at, fd < ROOT ? 2 : fd === ROOT ? 3 : got(0))
    data().setBigUint64(at + 8, ~0n & 0x1fffffffn, true)
    data().setBigUint64(at + 16, ~0n & 0x1fffffffn, true)
    return Errno.ok
  },
  fd_fdstat_set_flags: () => Errno.ok,
  fd_filestat_get(fd: number, at: number) {
    const e = fd === ROOT ? disk({ op: 'stat', path: '/' }) : disk({ op: 'fdstat', fd })
    if (!e) filestat(at)
    return e
  },
  fd_filestat_set_size: (fd: number, size: bigint) => disk({ op: 'size', fd, size: Number(size) }),
  fd_filestat_set_times: () => Errno.ok,
  fd_allocate: () => Errno.notsup,
  fd_advise: () => Errno.ok,
  fd_read: (fd: number, at: number, n: number, done: number) => transfer('read', fd, at, n, null, done),
  fd_pread: (fd: number, at: number, n: number, offset: bigint, done: number) => transfer('read', fd, at, n, offset, done),
  fd_write: (fd: number, at: number, n: number, done: number) => transfer('write', fd, at, n, null, done),
  fd_pwrite: (fd: number, at: number, n: number, offset: bigint, done: number) => transfer('write', fd, at, n, offset, done),
  fd_seek(fd: number, by: bigint, from: number, to: number) {
    const e = disk({ op: 'seek', fd, by: Number(by), from })
    if (!e) data().setBigUint64(to, BigInt(got(0)), true)
    return e
  },
  fd_tell(fd: number, to: number) {
    const e = disk({ op: 'seek', fd, by: 0, from: 1 })
    if (!e) data().setBigUint64(to, BigInt(got(0)), true)
    return e
  },
  fd_sync: (fd: number) => disk({ op: 'sync', fd }),
  fd_datasync: (fd: number) => disk({ op: 'sync', fd }),
  fd_close(fd: number) {
    dirs.delete(fd)
    return disk({ op: 'close', fd })
  },
  fd_renumber: () => Errno.notsup,
  fd_readdir(fd: number, at: number, size: number, cookie: bigint, used: number) {
    const e = disk({ op: 'list', fd, at, size, cookie: Number(cookie) })
    if (!e) data().setUint32(used, got(0), true)
    return e
  },
  path_open(dir: number, _: number, at: number, size: number, how: number, rights: bigint, __: bigint, flags: number, fd: number) {
    const path = join(dir, at, size)
    const e = disk({
      op: 'open', path, create: !!(how & OPEN.create), directory: !!(how & OPEN.directory), exclusive: !!(how & OPEN.exclusive),
      truncate: !!(how & OPEN.truncate), write: !!(rights & RIGHT_WRITE) && !(how & OPEN.directory), append: !!(flags & 1),
    })
    if (e) return e
    if (how & OPEN.directory) dirs.set(got(0), path)
    data().setUint32(fd, got(0), true)
    return Errno.ok
  },
  path_filestat_get(dir: number, _: number, at: number, size: number, to: number) {
    const e = disk({ op: 'stat', path: join(dir, at, size) })
    if (!e) filestat(to)
    return e
  },
  path_filestat_set_times: () => Errno.ok,
  path_create_directory: (dir: number, at: number, size: number) => disk({ op: 'mkdir', path: join(dir, at, size) }),
  path_remove_directory: (dir: number, at: number, size: number) => disk({ op: 'rmdir', path: join(dir, at, size) }),
  path_unlink_file: (dir: number, at: number, size: number) => disk({ op: 'unlink', path: join(dir, at, size) }),
  path_rename: (dir: number, at: number, size: number, dir2: number, at2: number, size2: number) =>
    disk({ op: 'rename', path: join(dir, at, size), to: join(dir2, at2, size2) }),
  // There are no links in what browsers show, so nothing is one.
  path_readlink: () => Errno.inval,
}

// What the app asks the page. See crates/web-host.

let answerWait: Int32Array
let answered: Uint8Array = new Uint8Array()
let mailbox: Int32Array
let letters: Uint8Array

const host = {
  call(at: number, size: number) {
    Atomics.store(answerWait, 0, 0)
    say({ call: bytes(at, size).slice() })
    Atomics.wait(answerWait, 0, 0)
    answered = new Uint8Array(setup.answer, 8, answerWait[1]!)
    return answered.length
  },
  answer(to: number) { bytes(to, answered.length).set(answered) },
  post(at: number, size: number) { say({ json: string(at, size) }) },
  post_bytes(id: number, at: number, size: number) {
    const b = bytes(at, size).slice().buffer as ArrayBuffer
    say({ id, bytes: b }, [b])
  },
  /** The page writes at [1], this thread reads at [0]. Both only ever go up. */
  next(ms: number) {
    let read = mailbox[0]!
    while (Atomics.load(mailbox, 1) === read) {
      if (Atomics.wait(mailbox, 1, read, ms < 0 ? Infinity : ms) === 'timed-out') return 0
    }
    const take = (n: number) => {
      const out = new Uint8Array(n)
      for (let i = 0; i < n; ) {
        const from = (read >>> 0) % letters.length
        const part = letters.subarray(from, Math.min(letters.length, from + n - i))
        out.set(part, i)
        i += part.length
        read = (read + part.length) | 0
      }
      return out
    }
    const size = new DataView(take(4).buffer).getUint32(0, true)
    answered = take(size)
    Atomics.store(mailbox, 0, read)
    return size
  },
}

function crashed(e: unknown) {
  console.error(e)
  say({ crashed: e instanceof Error ? e.message : String(e) })
}

self.onmessage = async ({ data: m }: MessageEvent<ThreadMessage>) => {
  try {
    if ('module' in m) {
      setup = m
      diskWait = new Int32Array(m.diskReply, 0, 1)
      diskResult = new Float64Array(m.diskReply)
      answerWait = new Int32Array(m.answer, 0, 2)
      mailbox = new Int32Array(m.mailbox, 0, 2)
      letters = new Uint8Array(m.mailbox, 8)
      const imports: WebAssembly.Imports = { env: { memory: m.memory }, host, wasi: { 'thread-spawn': spawn }, wasi_snapshot_preview1: {} }
      for (const i of WebAssembly.Module.imports(m.module)) {
        if (i.module !== 'wasi_snapshot_preview1') continue
        imports.wasi_snapshot_preview1![i.name] = wasi[i.name] ?? (() => Errno.nosys)
      }
      app = await WebAssembly.instantiate(m.module, imports)
      if (m.first) (app.exports._start as () => void)()
      else say({ idle: true })
    } else {
      ;(app.exports.wasi_thread_start as (tid: number, arg: number) => void)(m.tid, m.arg)
      say({ idle: true })
    }
  } catch (e) {
    crashed(e)
  }
}

function spawn(arg: number) {
  const tid = Atomics.add(new Int32Array(setup.tids), 0, 1)
  say({ spawn: { tid, arg } })
  return tid
}


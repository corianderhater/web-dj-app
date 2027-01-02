/** What the page, the app's threads and the disk thread have in common. */

export const enum Errno { ok = 0, access = 2, badf = 8, exist = 20, inval = 28, io = 29, isdir = 31, noent = 44, nospc = 51, nosys = 52, notdir = 54, notempty = 55, notsup = 58, rofs = 69 }

/** A waiting thread sleeps on the first number. The disk thread puts the outcome in the others. */
export const DISK_REPLY = 8
/** Room for the page's answer to a thread: its length, then JSON. */
export const ANSWER = 1 << 16
/** Messages from the page to the app. */
export const MAILBOX = 1 << 22

export type Iovs = [at: number, size: number][]

export type DiskCall =
  | { op: 'open'; path: string; create: boolean; exclusive: boolean; truncate: boolean; directory: boolean; write: boolean; append: boolean }
  | { op: 'close'; fd: number }
  | { op: 'read' | 'write'; fd: number; iovs: Iovs; at: number | null }
  | { op: 'seek'; fd: number; by: number; from: number }
  | { op: 'size'; fd: number; size: number }
  | { op: 'sync'; fd: number }
  | { op: 'fdstat'; fd: number }
  | { op: 'stat'; path: string }
  | { op: 'list'; fd: number; at: number; size: number; cookie: number }
  | { op: 'mkdir' | 'rmdir' | 'unlink'; path: string }
  | { op: 'rename'; path: string; to: string }

/** From the page to the disk thread. */
export type DiskSetup =
  | { memory: WebAssembly.Memory }
  | { thread: MessagePort; reply: SharedArrayBuffer }
  | { mount: string; handle: FileSystemDirectoryHandle | File[] }

export interface ThreadSetup {
  module: WebAssembly.Module; memory: WebAssembly.Memory; disk: MessagePort; diskReply: SharedArrayBuffer
  tids: SharedArrayBuffer; mailbox: SharedArrayBuffer; answer: SharedArrayBuffer; first: boolean; utcOffset: number
}
export type ThreadMessage = ThreadSetup | { tid: number; arg: number }

export type FromThread =
  | { spawn: { tid: number; arg: number } }
  | { idle: true }
  | { call: Uint8Array }
  | { json: string }
  | { id: number; bytes: ArrayBuffer }
  | { crashed: string }
  | { log: string }

export interface AudioSetup {
  module: WebAssembly.Module; memory: WebAssembly.Memory; role: 'main' | 'cue'; tls: number; stackEnd: number; latency: number
}

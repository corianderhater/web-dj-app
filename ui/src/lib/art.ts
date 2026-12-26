import { invoke } from '@tauri-apps/api/core'

const SIZE = 144
const KEEP = 1500
/** Small copies of covers as data URLs; '' for tracks without one. Oldest first. */
const known = new Map<number, string>()
const asked = new Map<number, Promise<string>>()
let running = 0
const queue: (() => void)[] = []

export const coverNow = (id: number) => known.get(id)

export function cover(id: number): Promise<string> {
  const have = known.get(id)
  if (have !== undefined) return Promise.resolve(have)
  let p = asked.get(id)
  if (!p) {
    p = turn(() => fetchCover(id)).then((src) => {
      asked.delete(id)
      known.set(id, src)
      if (known.size > KEEP) known.delete(known.keys().next().value!)
      return src
    })
    asked.set(id, p)
  }
  return p
}

/** A few at a time, so that a slow stick is not asked for a whole screen at once. */
async function turn<T>(f: () => Promise<T>): Promise<T> {
  if (running >= 4) await new Promise<void>((go) => queue.push(go))
  running++
  try {
    return await f()
  } finally {
    running--
    // What was asked for last is what is on screen now.
    queue.pop()?.()
  }
}

async function fetchCover(id: number): Promise<string> {
  try {
    const bytes = await invoke<ArrayBuffer>('artwork', { id })
    if (!bytes.byteLength) return ''
    const img = await createImageBitmap(new Blob([bytes]))
    const side = Math.min(img.width, img.height)
    const c = document.createElement('canvas')
    c.width = c.height = SIZE
    const g = c.getContext('2d')!
    g.imageSmoothingQuality = 'high'
    g.drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, SIZE, SIZE)
    img.close()
    return c.toDataURL('image/jpeg', 0.82)
  } catch {
    // A damaged picture is the same as none.
    return ''
  }
}

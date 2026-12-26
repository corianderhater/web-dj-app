import type { Meter, PlaylistFolder, PlaylistInfo } from './types'

export function clock(s: number, tenths = false): string {
  if (!Number.isFinite(s)) return '–'
  const sign = s < 0 ? '-' : ''
  const t = Math.abs(s)
  const m = Math.floor(t / 60)
  const rest = Math.floor(t % 60).toString().padStart(2, '0')
  return `${sign}${m}:${rest}${tenths ? '.' + Math.floor((t * 10) % 10) : ''}`
}

export function long(s: number): string {
  const h = Math.floor(s / 3600)
  const m = Math.floor(s / 60) % 60
  const p = (n: number) => Math.floor(n).toString().padStart(2, '0')
  return h ? `${h}:${p(m)}:${p(s % 60)}` : `${p(m)}:${p(s % 60)}`
}

export function bytes(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`
  return `${Math.round(n / 1e6)} MB`
}

export const meterName = (m: Meter) => `${m.beats}/${m.unit}`
export const sameMeter = (a: Meter, b: Meter) => meterName(a) === meterName(b) && a.grouping.join() === b.grouping.join()

const TAG_COLORS = ['#4fc2ff', '#ff9e42', '#3de099', '#ff7aa8', '#b794ff', '#ffd23f', '#5fe0d8', '#ff8a70']
export const tagColor = (id: number) => TAG_COLORS[id % TAG_COLORS.length]!

/** A playlist's name with the folders it is in, for places that do not show the tree. */
export function fullName(l: PlaylistInfo, folders: PlaylistFolder[]) {
  let name = l.name
  for (let f = folders.find((x) => x.id === l.folder); f; f = folders.find((x) => x.id === f!.parent)) name = `${f.name} / ${name}`
  return name
}

/** The last part of a path, for folders and files. */
export const base = (p: string) => p.split(/[\\/]/).filter(Boolean).pop() ?? p

export const amount = (n: number) => FRACTIONS.find(([v]) => Math.abs(v - n) < 1e-6)?.[1] ?? String(n)
export const FRACTIONS: [number, string][] = [[1 / 8, '1/8'], [1 / 6, '1/6'], [1 / 4, '1/4'], [1 / 3, '1/3'], [1 / 2, '1/2'], [3 / 4, '3/4']]

import type { Hit, Meter, PlaylistFolder, PlaylistInfo, Ratio } from './types'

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

/** A shared file's format with what is known about its quality. */
export function sound(h: Hit): string {
  if (h.quality !== 'lossless') return `${h.format} ${h.bitrate ?? '?'}`
  const detail = [h.bit_depth, h.sample_rate && h.sample_rate / 1000].filter(Boolean).join('/')
  return `${h.format} ${detail}`
}

export const meterName = (m: Meter) => `${m.beats}/${m.unit}`
export const sameMeter = (a: Meter, b: Meter) => meterName(a) === meterName(b) && a.grouping.join() === b.grouping.join()

const gcd = (a: number, b: number): number => (b ? gcd(b, a % b) : a)
/** Beats of the master after which the bars of both tracks start together again: 12 for 4/4 and 3/4. */
export function sharedBeats(lead: Meter, own: Meter, ratio: Ratio): number {
  const [a, b] = [lead.beats * ratio.num, own.beats * ratio.den]
  return (a * b) / gcd(a, b) / ratio.num
}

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

/** Height of a level meter from 0 to 1 for a peak. Shows 30 dB, and stretches the loud part, where music moves. */
export const loudness = (peak: number) => Math.max(0, Math.min(1, 1 + Math.log10(Math.max(peak, 1e-4)) / 1.5)) ** 1.5

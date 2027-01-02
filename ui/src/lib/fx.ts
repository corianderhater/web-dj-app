import type { FxKind } from './types'

interface Effect { name: string; /** What the three knobs do. The engine's side is `FxKind::defaults`. */ knobs: [string, string, string]; /** Follows the beat, so it has a length. */ timed: boolean; about: string }

export const FX: Record<Exclude<FxKind, 'none'>, Effect> = {
  echo: { name: 'Echo', knobs: ['Feedback', 'Tone', 'Spread'], timed: true, about: 'Repeats on the beat. Spread moves them from side to side.' },
  reverb: { name: 'Reverb', knobs: ['Decay', 'Tone', 'Pre-delay'], timed: false, about: 'A room, from small to endless' },
  filter: { name: 'Filter', knobs: ['Depth', 'Resonance', 'Type'], timed: true, about: 'A filter that opens on the beat' },
  flanger: { name: 'Flanger', knobs: ['Feedback', 'Depth', 'Spread'], timed: true, about: 'The jet sound of two tapes' },
  phaser: { name: 'Phaser', knobs: ['Feedback', 'Depth', 'Spread'], timed: true, about: 'Notches that move through the sound' },
  chorus: { name: 'Chorus', knobs: ['Depth', 'Tone', 'Spread'], timed: true, about: 'Three detuned copies, wide and soft' },
  gate: { name: 'Gate', knobs: ['Open', 'Softness', 'Swing'], timed: true, about: 'Chops the sound in time' },
  roll: { name: 'Roll', knobs: ['Fade', 'Tone', 'Length'], timed: true, about: 'Repeats the last beat while the track goes on underneath' },
  drive: { name: 'Drive', knobs: ['Drive', 'Tone', 'Clean bass'], timed: false, about: 'Warm distortion that leaves the bass alone' },
  crush: { name: 'Crush', knobs: ['Bits', 'Tone', 'Rate'], timed: false, about: 'Old samplers: fewer bits, fewer samples' },
}

/** The names of the knobs in actions. */
export const KNOBS = ['param', 'tone', 'mod'] as const

export function knobName(kind: Exclude<FxKind, 'none'>, k: number, value: number) {
  if (kind === 'filter' && k === 2) return value < 1 / 3 ? 'Low-pass' : value < 2 / 3 ? 'Band-pass' : 'High-pass'
  return FX[kind].knobs[k]!
}

import { getCurrentWindow } from '@tauri-apps/api/window'

export const THEMES = [
  { key: 'minimal', name: 'Minimal' },
  { key: 'dark', name: 'Dark' },
  { key: 'notes-light', name: 'Light notes' },
  { key: 'notes-dark', name: 'Dark notes' },
  { key: 'paper', name: 'Paper' },
  { key: 'times', name: 'Times and lime' },
  { key: 'wood-light', name: 'Light wood' },
  { key: 'wood-dark', name: 'Dark wood' },
  { key: 'metal-light', name: 'Light metal' },
  { key: 'metal-dark', name: 'Dark metal' },
  { key: 'water', name: 'Water' },
  { key: 'synth', name: 'Pocket synth' },
  { key: 'turntable', name: 'Vintage turntable' },
] as const
export type ThemeKey = (typeof THEMES)[number]['key']

/** What the canvases need, since they cannot read CSS. Mirrors `Palette` in crates/waveform-view. */
const WAVE = ['bg', 'ruler', 'line', 'shared', 'mid', 'high'] as const
export type WaveColors = Record<(typeof WAVE)[number], string> & Record<'deck' | 'low', string[]>

/** Looks name the colours of four decks. The others get the same ones, turned by these angles to hues in between. */
const TURN = [-85, 40, -115, 35, 35, 62, -135, -30, -20, -18, -20, 20]

const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255) as [number, number, number]

/** Another hue that is as light and as strong, by way of OKLab. Greys stay as they are. */
function turn(hex: string, degrees: number) {
  const [r, g, b] = channels(hex).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)) as [number, number, number]
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
  const L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s
  const A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s
  const B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s
  const [sin, cos] = [Math.sin((degrees * Math.PI) / 180), Math.cos((degrees * Math.PI) / 180)]
  const [x, y] = [A * cos - B * sin, A * sin + B * cos]
  const l2 = (L + 0.3963377774 * x + 0.2158037573 * y) ** 3
  const m2 = (L - 0.1055613458 * x - 0.0638541728 * y) ** 3
  const s2 = (L - 0.0894841775 * x - 1.291485548 * y) ** 3
  const rgb = [4.0767416621 * l2 - 3.3077115913 * m2 + 0.2309699292 * s2, -1.2684380046 * l2 + 2.6097574011 * m2 - 0.3413193965 * s2, -0.0041960863 * l2 - 0.7034186147 * m2 + 1.707614701 * s2]
  return '#' + rgb.map((v) => {
    const c = Math.min(1, Math.max(0, v))
    return Math.round((c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055) * 255).toString(16).padStart(2, '0')
  }).join('')
}

class Theme {
  key = $state<ThemeKey>('minimal')
  wave = $state.raw({} as WaveColors)

  constructor() {
    const saved = localStorage.getItem('look')
    this.set(THEMES.find((t) => t.key === saved)?.key ?? 'minimal')
  }

  set(key: ThemeKey) {
    document.documentElement.dataset.theme = key
    localStorage.setItem('look', key)
    const css = getComputedStyle(document.documentElement)
    // The build shortens #ffffff to #fff.
    const long = (c: string) => c.trim().replace(/^#(.)(.)(.)$/, '#$1$1$2$2$3$3')
    const read = (name: string) => long(css.getPropertyValue(name))
    const four = (name: string) => [1, 2, 3, 4].map((n) => read(`${name}${n}`))
    // A look in greys has one marker colour for all, which stays one.
    const grey = four('--deck').every((c) => new Set(channels(c)).size === 1)
    const all = (first: string[]) => [...first, ...TURN.map((by, i) => (grey ? first[i % 4]! : turn(first[i % 4]!, by)))]
    all(four('--deck')).forEach((c, i) => { if (i > 3) document.documentElement.style.setProperty(`--deck${i + 1}`, c) })
    this.wave = {
      ...(Object.fromEntries(WAVE.map((k) => [k, read(`--wave-${k}`)])) as Record<(typeof WAVE)[number], string>),
      deck: all(four('--wave-deck')), low: all(four('--wave-low')),
    }
    this.key = key
    // Only the title bar, so a failure is not worth a message.
    getCurrentWindow().setTheme(css.colorScheme === 'light' ? 'light' : 'dark').catch(() => {})
  }

  /** Colours as numbers from 0 to 1, for the GPU. */
  palette() {
    return JSON.stringify(Object.fromEntries(Object.entries(this.wave).map(([k, v]) => [k, Array.isArray(v) ? v.map(channels) : channels(v)])))
  }
}

export const theme = new Theme()

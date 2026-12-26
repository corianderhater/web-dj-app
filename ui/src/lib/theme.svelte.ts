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
const WAVE = ['bg', 'ruler', 'line', 'shared', 'deck1', 'deck2', 'low1', 'low2', 'mid', 'high'] as const
export type WaveColors = Record<(typeof WAVE)[number], string>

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
    this.wave = Object.fromEntries(WAVE.map((k) => [k, long(css.getPropertyValue(`--wave-${k}`))])) as WaveColors
    this.key = key
    // Only the title bar, so a failure is not worth a message.
    getCurrentWindow().setTheme(css.colorScheme === 'light' ? 'light' : 'dark').catch(() => {})
  }

  /** Colours as numbers from 0 to 1, for the GPU. */
  palette() {
    return JSON.stringify(Object.fromEntries(Object.entries(this.wave).map(([k, v]) => [k, [1, 3, 5].map((i) => parseInt(v.slice(i, i + 2), 16) / 255)])))
  }
}

export const theme = new Theme()

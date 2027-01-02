// Mirrors crates/session/src/view.rs and the types it uses.

export interface Meter { beats: number; unit: number; grouping: number[] }
export interface GridSection { start: number; bpm: number; meter: Meter; phase: number }
export interface Grid { sections: GridSection[] }
export type CueKind = 'memory' | { hot: number }
export interface Cue { kind: CueKind; time: number; loop_end: number | null; label: string; color: [number, number, number] }

export interface TrackRow {
  id: number; path: string; title: string; artist: string; album: string; genre: string; year: number
  duration: number; bpm: number | null; meter: string | null; key: string | null; camelot: string | null
  analysed: boolean; check_meter: boolean; missing: boolean; source: string | null
  tags: number[]; entry: number | null
  /** Place in the list, counted from 1, whatever the list is sorted by. */
  number: number
}
/** Where to put lines of a list: beside another line, or at a number. */
export type Place = { before: number } | { after: number } | { number: number }
export type View = { kind: 'all' } | { kind: 'folder'; path: string } | { kind: 'device'; key: string } | { kind: 'playlist'; id: number }
export interface Page { total: number; rows: TrackRow[] }
/** A line of a list: track id, and entry id if the list is a playlist. */
export type Item = [number, number | null]
export interface TagInfo { id: number; name: string; tracks: number }
export interface PlaylistInfo { id: number; name: string; device: string | null; tracks: number; folder: number | null }
export interface PlaylistFolder { id: number; name: string; parent: number | null }

export interface Ratio { num: number; den: number }
export type SyncMode = { mode: 'off' } | { mode: 'beat' } | { mode: 'bar' } | { mode: 'ratio'; ratio: Ratio }
export type Length = { unit: 'beats' | 'bars'; count: number }
export type FxKind = 'none' | 'echo' | 'reverb' | 'flanger' | 'gate' | 'filter' | 'phaser' | 'chorus' | 'roll' | 'drive' | 'crush'
export interface FxUnit { kind: FxKind; on: boolean; length: Length; wet: number; params: number[]; defaults: [number, number[]] }
export type Side = 'a' | 'thru' | 'b'
/** Decks are counted from 0 here and from 1 on screen and in actions. */
/** All decks there can be. `DECKS` in crates/engine has the same number. */
export type DeckId = 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9 | 10 | 11 | 12 | 13 | 14 | 15
export type PerDeck<T> = Record<DeckId, T> & T[]

export interface Controls {
  trim: number; low: number; mid: number; high: number; filter: number; fader: number
  pitch: number; rate: number; pitch_range: number
  keylock: boolean; quantise: boolean; pfl: boolean; sync: SyncMode
  fx: FxUnit[]
}
export interface Loaded {
  row: TrackRow; duration: number; grid: Grid; source: 'analysed' | 'rekordbox' | 'user'
  check_meter: boolean; drifting: boolean; cues: Cue[]; can_undo: boolean; analysing: boolean; columns: number
}
export interface DeckView { loading: boolean; serial: number; controls: Controls; track: Loaded | null }
export interface MixerView { crossfader: number; sides: PerDeck<Side>; master: number; cue_mix: number; cue_level: number }

export type CueOutput = { kind: 'off' } | { kind: 'channels34' } | { kind: 'device'; id: string }
export interface OutputConfig { main: string | null; cue: CueOutput; buffer: number }
export interface OutputView {
  status: { main: string; cue: string | null; sample_rate: number; buffer: number | null } | null
  error: string | null; degraded: boolean
}
export interface Settings {
  output: OutputConfig; main_delay_ms: number; crossfader_cut: boolean; pitch_range: number; auto_gain: boolean
  loop_buttons: number[]; record_dir: string | null; record_format: 'wav' | 'flac'
  min_bpm: number; max_bpm: number; rekordbox_mp3_offset_ms: number; soulseek: SoulseekSettings
}
export interface SoulseekSettings {
  username: string; saved: boolean; folder: string | null; by_day: boolean; day_prefix: string; convert: 'mp3' | 'aiff' | null; share: string[]; port: number; at_start: boolean; server: string
}
export interface Hit {
  user: string; path: string; name: string; folder: string; size: number; format: string
  quality: 'lossless' | 'high' | 'low' | 'unknown'; bitrate: number | null; sample_rate: number | null; bit_depth: number | null
  seconds: number | null; free_slot: boolean; speed: number; blocked: boolean
}
export interface Download {
  id: number; user: string; path: string; name: string; size: number; received: number; speed: number; place: number | null
  state: 'waiting' | 'queued' | 'loading' | 'converting' | 'saving' | 'done' | 'failed'; error: string | null; note: string | null; track: number | null
}
export interface Soulseek { state: 'off' | 'connecting' | 'on' | 'waiting'; error: string | null; downloads: Download[]; ffmpeg: Ffmpeg }
export type Ffmpeg = { state: 'unknown' | 'missing' | 'ready' } | { state: 'loading'; percent: number }
export interface AudioDevice { id: string; name: string; channels: number; sample_rate: number; is_default: boolean }
export interface Device { id: string; root: string; name: string; file_system: string; free: number; total: number; removable: boolean; has_library: boolean }
export interface Recording { paused: boolean; file: string | null; bytes: number; free: number | null; tracks: number }
export interface MixTrack {
  id: number; start: number; title: string; artist: string; album: string; genre: string; year: number
  duration: number; bpm: number | null; meter: string | null; key: string | null; camelot: string | null; path: string
}
/** What was played in a recording. */
export interface Mix { title: string; dir: string; seconds: number; tracks: MixTrack[] }
export interface MidiPort { name: string; mapping: string | null; bindings: number }

export interface DeckState {
  position: number; rate: number; pulse: number; cue: number; playing: boolean
  loop_start: number; loop_end: number; loop_active: boolean; level: number; gain: number; ratio: Ratio
}
/** While a deck is the master, the clock shows that deck's tempo and beat. */
export interface Clock { bpm: number; beat: number; beats: number; leads: boolean }
export interface Frame { decks: PerDeck<DeckState>; leader: number | null; next_leader: number | null; clock: Clock; master: [number, number]; load: number; latency_ms: number; recorded: number | null }

export interface Snapshot {
  decks: PerDeck<DeckView>; mixer: MixerView; settings: Settings; output: OutputView; devices: Device[]
  recording: Recording | null; mix: Mix | null; midi: MidiPort[]; folders: string[]; waiting: number; default_record_dir: string
  default_download_dir: string; soulseek: Soulseek
}
export interface Report { tracks: number; copied: number; already_there: number; playlists: number; notes: string[]; problems: string[] }

export type Event =
  | ({ type: 'frame' } & Frame)
  | { type: 'deck'; deck: number; view: DeckView }
  | { type: 'mixer'; mixer: MixerView }
  | { type: 'library' }
  | { type: 'analysis'; waiting: number }
  | { type: 'devices'; devices: Device[] }
  | { type: 'output'; output: OutputView }
  | { type: 'settings'; settings: Settings }
  | { type: 'recording'; recording: Recording | null }
  | { type: 'recorded'; files: string[] }
  | { type: 'mix'; mix: Mix }
  | { type: 'midi'; ports: MidiPort[] }
  | { type: 'learned'; action: string; control: string }
  | { type: 'browse'; steps: number }
  | { type: 'export'; done: number; total: number; current: string }
  | { type: 'export_done'; report: Report | null; error: string | null }
  | { type: 'notice'; text: string; error: boolean }
  | { type: 'soulseek'; view: Soulseek }
  | { type: 'soulseek_hits'; query: string; hits: Hit[]; searching: boolean }

export type GridEdit =
  | { op: 'meter'; meter: Meter; from_here: boolean }
  | { op: 'downbeat' } | { op: 'undo' } | { op: 'reset' }
  | { op: 'shift'; seconds: number } | { op: 'scale'; factor: number } | { op: 'bpm'; bpm: number }

# Offline DJ

A DJ player with 2 to 16 decks for Windows and macOS that treats 5/4, 7/8 and other odd meters
like any other. It works without internet. The only part that uses the network is
Soulseek, and only after you connect or ask for FFmpeg, which converts downloads.

- Two modes: Preview, for browsing with covers and one simple player, and Performance,
  with the decks and the mixer. The decks of each side are tabs, as in a browser: + adds
  one, up to eight on each side, and E or I goes on to the next.
- Plays MP3, M4A/AAC, FLAC, WAV, AIFF and OGG from folders and Rekordbox USB sticks.
- Finds tempo, meter, downbeat, key and loudness in the background. Results follow the
  file when it is moved or renamed.
- Loops, jumps and effects in beats or bars of any length. Beat, bar and ratio sync
  (3:2, 4:3), and a ruler that shows when the bars of both tracks next meet.
- *Sync* starts the bars together and shows how often they meet: every 12 beats for 3/4
  with 4/4. Choose *Beat* next to it to line up only the beats.
- *Master* on a deck makes the synced decks follow it, until it stops. Then a deck that is
  still playing takes over at the tempo it has.
- A clock in the middle of the top bar shows the tempo and beat of the master deck. Press
  *Master* on it, or type a BPM, and the synced decks follow the clock instead.
- Two effects in a row on every deck: echo, reverb, filter, flanger, phaser, chorus, gate,
  roll, drive and crush, each with an amount and three knobs of its own.
- Every deck can be on either side of the crossfader or beside it.
- Wrong tempo found? Click the BPM on a deck, in the preview player or in a list and type
  the right one.
- Key lock, EQ, filter, hot cues, headphone cue on a second device or channels 3/4.
- Records the mix to WAV or FLAC with a track list (`.cue` and `.txt`).
  When a recording stops, its playlist opens. Choose the columns and export it to Excel
  (`.xlsx`), CSV or text. *Last mix* opens it again later.
- MIDI learn, mapping files, and import of Mixxx `.midi.xml` mappings.
- Loads a track by dragging it from any list onto a deck or its tab.
- Playlists by drag and drop: from folders, sticks and other playlists, many tracks at
  once, and reordering inside a playlist. Playlists can be sorted into folders, which are
  kept when they are exported to a stick.
- Music folders open into their subfolders, as on the disk.
- Every list has its own order, shown in the *#* column: all tracks, folders, tags, sticks
  and playlists. Drag tracks, or click a number and type another. Sort by any column and
  click *#* to come back. On sticks this changes only what the app shows.
- Tags for tracks. Filter any list by one or more tags. They stay in the app and are not
  exported.
- Exports playlists to USB sticks for CDJs.
- Searches [Soulseek](https://www.slsknet.org) and downloads into the library, best
  quality first.

This is version 0.1. See [what has not been tested yet](#not-tested-yet) before
playing in front of people.

## Build

You need [Rust](https://rustup.rs), [Node](https://nodejs.org) 22 or newer,
[wasm-pack](https://github.com/rustwasm/wasm-pack) 0.13 or newer and a C++ compiler:
Visual Studio Build Tools on Windows, Xcode Command Line Tools on macOS. Rust picks the
right version from `rust-toolchain.toml` by itself. On Windows it has to be the MSVC
one; if `rustup show` says `gnu`, run this once in the project folder:

    rustup override set 1.101.0-x86_64-pc-windows-msvc

Then:

    npm install
    npm run dev      # run with live reload of the UI
    npm run build    # installer in target/release/bundle

For ASIO on Windows, install the ASIO SDK, set `CPAL_ASIO_DIR` and build with
`npm run build -- --features asio`.

## iPhone and iPad

A first version for trying out, without the App Store. It needs no Mac:

1. On GitHub, open *Actions*, choose *iOS app* and press *Run workflow*. When it is done,
   download `offline-dj-ios` at the bottom of its page and unzip it.
2. Connect the phone by USB and install the `.ipa` with [Sideloadly](https://sideloadly.io)
   and an Apple ID. With a free Apple ID it has to be renewed every 7 days.
3. On the phone, trust the Apple ID in *Settings > General > VPN & Device Management*, and
   turn on *Settings > Privacy & Security > Developer Mode*.

Music goes into *Offline DJ > Music* in the Files app; downloads from Soulseek are put there
too. To take playlists to a USB stick, choose *Export playlists to a folder* and copy that
folder from *Offline DJ > Exports* to a cloud drive. On a computer, copy what is in it to
the top level of an empty stick. Tap a chosen track again for its menu.

There is no layout for phones yet, and no headphone cue on a second device.

## In a browser

The same program also runs as a web page, with nothing to install: people open the page,
choose their USB stick and mix. It is at
[pischingersound.com/tools/dj](https://pischingersound.com/tools/dj/).

`apps/web` compiles the Rust code to WebAssembly with threads, and `ui/src/web` gives it
what a computer would: a disk, sound devices, MIDI and threads. The interface is the same.
Music stays on the visitor's computer.

| | Chrome and Edge on a computer | Firefox and Safari |
|---|---|---|
| Playing, effects, key lock, recording | yes | not tested |
| Second sound device for headphones | yes | depends on the browser |
| Controllers | yes | Firefox may; Safari has none |
| Export to a stick | yes | no |

There is no Soulseek, no ASIO and no FFmpeg. The library and recordings are kept in the
browser until its data is cleared, so download recordings you want to keep. Tracks are held
unpacked in memory, about 115 MB for five minutes. For a paid night, use the desktop app.

To build it, unpack [wasi-sdk](https://github.com/WebAssembly/wasi-sdk/releases) 35 into
`~/.wasi-sdk/35`, or set `WASI_SDK_PATH` to where it is. Then:

    npm run build:web    # into ui/dist-web; add `-- --fast` while working on it
    npm run serve:web    # try it at http://localhost:5190
    npm run site:web     # copy it into the website in ../primordial-web

The page has to be served with `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp`; browsers allow shared memory only then.

## Test

    cargo test --workspace
    npm run check

`bench` measures the analysis on your own music:

    cargo run --release -p bench -- <folder>
    cargo run --release -p bench -- <folder> --rekordbox E:\
    cargo run --release -p bench -- <folder> --save labels.csv
    cargo run --release -p bench -- <folder> --labels labels.csv

`--save` writes what the analysis found; correct that file by ear and use it as labels.
It has one line per file: `file name,meter,bpm,first downbeat in seconds`.
The last two columns are optional. BPM counts the lower number of the meter, so 7/8
with 116 quarter notes a minute is 232.

## Soulseek

Choose Soulseek in the library and connect. A new name creates an account. An account
works in one program at a time.

- Lossless files and those with 320 kbps or more are shown first. This is what the other
  user's program says; a FLAC made from an MP3 looks like any other.
- *Folder…* next to a file lists all the music in its folder. Everything is checked;
  uncheck what you do not want and download the rest.
- *Convert lossless to* turns FLAC, WAV and ALAC downloads into MP3 (320 kbps) or AIFF, with
  tags and cover. Only the converted file is kept. MP3s and other compressed files stay as
  they are. This needs [FFmpeg](https://ffmpeg.org): the app uses the one on your computer,
  or downloads it once (about 100 MB) when you press *Get FFmpeg*. If a file cannot be
  converted, the original is kept. Not on iPhone and iPad.
- Nothing is shared unless you add folders. Anyone on Soulseek can download what is in
  them. Its [rules](https://www.slsknet.org/news/node/681) allow sharing and downloading
  only what you have the right to.
- Downloads go to `Soulseek` in the music folder, with a `dig session YYYY MM DD` folder
  for each day. Both can be changed in the settings.
- The password is kept in the system's password store, not in the library.

To try it without the internet, run a network with one other user on this computer and
set `soulseek.server` in the settings to the address it prints:

    cargo run -p soulseek --example practice -- <folder to share>

This logs in to the real network, with `SOULSEEK_USER` and `SOULSEEK_PASSWORD` set, and
downloads one file:

    cargo run --release -p soulseek --example try -- "<search>" <folder>

The app logs in with a client number meant for experiments. Before it is given to others
it needs [its own](https://github.com/michel/soulseek-rs/issues/12).

## Where things are

| Folder | What |
|---|---|
| `crates/core-model` | Beatgrids with meter changes, keys, cues, waveforms |
| `crates/decode` | Audio files to samples, tags |
| `crates/analysis` | Tempo, meter, downbeat, key, loudness, waveform |
| `crates/engine` | Decks, mixer, effects, sound devices, recording |
| `crates/library` | SQLite library, folder scan and watch, playlists |
| `crates/rekordbox`, `crates/cdj-export` | Reading and writing USB sticks |
| `crates/soulseek` | Searching and downloading on Soulseek |
| `crates/midi` | Controllers, MIDI learn, Mixxx import |
| `crates/session` | The app's state; turns named actions into engine commands |
| `crates/waveform-view` | GPU waveforms, compiled to WebAssembly |
| `ui`, `apps/local` | Svelte interface and the desktop app around it |
| `apps/web`, `ui/src/web`, `crates/web-host` | The browser version |

The app keeps its library in the system's app data folder (`org.offlinedj.desktop`).
Set `OFFLINE_DJ_DATA` to use another folder, for example to try things out. On sticks
it only adds a hidden `.offline-dj` folder, except when you export.

## Checking a Rekordbox stick

This reads both libraries and all analysis files on a stick, writes nothing, and lists
what does not add up:

    cargo run --release -p rekordbox --example check_stick -- E:\

Tried on a real stick with 809 tracks and 139 playlists: both libraries agree, and every
beat matches. For many MP3s Rekordbox counts time from an earlier point than we do, by up
to 51 ms. `crates/decode/src/mp3.rs` works this out per file, for reading and for export.

## Not tested yet

- **CDJs and XDJs.** Exports are read back and compared, but have not been in a player
  or in Rekordbox. Use a spare stick first. Seeking in VBR MP3s may be imprecise on
  players, and artwork is not exported.
- **Real music in odd meters.** The analysis was compared with another beat tracker
  ([Beat This!](https://github.com/CPJKU/beat_this)) on one collection of club music,
  nearly all 4/4. On the 31 tracks that were not used for tuning and where the other
  tracker was sure, tempo and meter agreed every time (9 at half or double speed) and
  the downbeat on 24. Odd meters were only measured on generated tracks.
- **The real Soulseek network.** Searching, downloading, sharing and lost connections were
  only tried with a small server and a second user on one computer.
- **MIDI hardware, two sound devices at once, and macOS.**
- **The browser version with a real stick, on a Mac, and in Firefox and Safari.** It was
  tried in Chrome on Windows with a generated stick, a simulated controller and simulated
  headphones.

Mixxx mappings that use JavaScript are only converted in part; the app lists what is
missing.

## Licence

GPL-3.0-only, see [LICENSE](LICENSE). Copied third-party code is listed in
[THIRD_PARTY.md](THIRD_PARTY.md).

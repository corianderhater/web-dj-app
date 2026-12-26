# Offline DJ

A two-deck DJ player for Windows and macOS that treats 5/4, 7/8 and other odd meters
like any other. It works without internet. The only part that uses the network is
Soulseek, and only after you connect.

- Two modes: Preview, for browsing with covers and one simple player, and Performance,
  with two decks and the mixer.
- Plays MP3, M4A/AAC, FLAC, WAV, AIFF and OGG from folders and Rekordbox USB sticks.
- Finds tempo, meter, downbeat, key and loudness in the background. Results follow the
  file when it is moved or renamed.
- Loops, jumps and effects in beats or bars of any length. Beat, bar and ratio sync
  (3:2, 4:3), and a ruler that shows when the bars of both tracks next meet.
- Key lock, EQ, filter, hot cues, headphone cue on a second device or channels 3/4.
- Records the mix to WAV or FLAC with a track list (`.cue` and `.txt`).
  When a recording stops, its playlist opens. Choose the columns and export it to Excel
  (`.xlsx`), CSV or text. *Last mix* opens it again later.
- MIDI learn, mapping files, and import of Mixxx `.midi.xml` mappings.
- Playlists by drag and drop: from folders, sticks and other playlists, many tracks at
  once, and reordering inside a playlist. Playlists can be sorted into folders, which are
  kept when they are exported to a stick.
- Music folders open into their subfolders, as on the disk.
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

Mixxx mappings that use JavaScript are only converted in part; the app lists what is
missing.

## Licence

GPL-3.0-only, see [LICENSE](LICENSE). Copied third-party code is listed in
[THIRD_PARTY.md](THIRD_PARTY.md).

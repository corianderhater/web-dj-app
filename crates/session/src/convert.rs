//! Converting downloads to another format with FFmpeg. FFmpeg is a program of its own: the
//! one on this computer is used, or else one that is downloaded when the user asks for it.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// What downloads can be converted to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    /// 320 kbps.
    Mp3,
    /// 16 bit, or 24 if the original has more than 16.
    Aiff,
}

impl AudioFormat {
    #[cfg(not(any(target_os = "ios", target_os = "wasi")))]
    fn extension(self) -> &'static str {
        match self {
            Self::Mp3 => "mp3",
            Self::Aiff => "aiff",
        }
    }

    /// Only lossless files are converted. Others would get worse, or only larger.
    pub(crate) fn wanted(self, file: &Path) -> bool {
        match demuxer(file) {
            Some("aiff") => self != Self::Aiff,
            // ALAC. No AAC file comes near this.
            Some("mov") => decode::read_meta(file).0.bitrate >= 600,
            other => other.is_some(),
        }
    }
}

/// FFmpeg's name for the format of a file that may be lossless. FFmpeg is told what to
/// expect, because strangers send these files and some formats can point to other files.
fn demuxer(file: &Path) -> Option<&'static str> {
    match file.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "flac" => Some("flac"),
        "wav" | "wave" => Some("wav"),
        "aif" | "aiff" | "aifc" => Some("aiff"),
        "m4a" | "mp4" => Some("mov"),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase", tag = "state", content = "percent")]
pub enum Ffmpeg {
    /// Not looked for yet.
    #[default]
    Unknown,
    Missing,
    Loading(u8),
    Ready,
}

#[cfg(not(any(target_os = "ios", target_os = "wasi")))]
pub(crate) use program::{convert, find, install};

#[cfg(not(any(target_os = "ios", target_os = "wasi")))]
mod program {
    use super::{AudioFormat, demuxer};
    use anyhow::{Context, Result, bail, ensure};
    use ffmpeg_sidecar::command::FfmpegCommand;
    use ffmpeg_sidecar::download::{self, FfmpegDownloadProgressEvent as Progress};
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    fn command(program: &Path) -> FfmpegCommand {
        #[allow(unused_mut)]
        let mut c = FfmpegCommand::new_with_path(program);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No window, and below normal priority, so that the decks come first.
            c.as_inner_mut().creation_flags(0x0800_0000 | 0x0000_4000);
        }
        c
    }

    fn works(program: &Path) -> bool {
        command(program).arg("-version").as_inner_mut().output().is_ok_and(|o| o.status.success())
    }

    /// The downloaded FFmpeg in `dir`, or the one that is installed on this computer.
    pub(crate) fn find(dir: &Path) -> Option<PathBuf> {
        let own = dir.join(format!("ffmpeg{}", std::env::consts::EXE_SUFFIX));
        [own, "ffmpeg".into()].into_iter().find(|p| works(p))
    }

    /// Downloads FFmpeg into `dir`. `progress` gets percents.
    pub(crate) fn install(dir: &Path, progress: impl Fn(u8)) -> Result<()> {
        // What a download that was broken off has left.
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir)?;
        let done = (|| {
            let archive = download::download_ffmpeg_package_with_progress(download::ffmpeg_download_url()?, dir, |e| {
                if let Progress::Downloading { total_bytes: total @ 1.., downloaded_bytes } = e {
                    progress((downloaded_bytes * 100 / total).min(100) as u8);
                }
            })?;
            download::unpack_ffmpeg_without_extras(&archive, dir)?;
            ensure!(find(dir).is_some(), "The downloaded FFmpeg does not start");
            Ok(())
        })();
        if done.is_err() {
            let _ = std::fs::remove_dir_all(dir);
        }
        done
    }

    /// Writes `file` in another format beside it, with its tags and cover.
    pub(crate) fn convert(program: &Path, file: &Path, format: AudioFormat) -> Result<PathBuf> {
        let from = demuxer(file).context("This format cannot be converted")?;
        let to = file.with_extension(format.extension());
        ensure!(to != file, "The file has this format already");
        let before = decode::read_meta(file).0;
        let url = |p: &Path| {
            let mut s = OsString::from("file:");
            s.push(p);
            s
        };
        let mut c = command(program);
        c.args(["-loglevel", "error", "-nostdin", "-y", "-protocol_whitelist", "file"]);
        c.format(from).input(url(file));
        c.args(["-map", "0:a:0", "-map_metadata", "-1", "-map_chapters", "-1", "-ac", "2"]);
        match format {
            AudioFormat::Mp3 => c.codec_audio("libmp3lame").args(["-b:a", "320k", "-f", "mp3"]),
            AudioFormat::Aiff => c.codec_audio(if before.bit_depth > 16 { "pcm_s24be" } else { "pcm_s16be" }).args(["-f", "aiff"]),
        };
        let out = c.output(url(&to)).as_inner_mut().output().context("FFmpeg did not start")?;
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            bail!("{}", said.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("FFmpeg failed"));
        }
        // FFmpeg also ends well when it had to give up in the middle of a file.
        let after = decode::read_meta(&to).0.duration;
        ensure!((after - before.duration).abs() < 1.0, "only {after:.0} of {:.0} seconds were converted", before.duration);
        decode::copy_tags(file, &to).context("The tags could not be copied")?;
        Ok(to)
    }
}

#[cfg(all(test, not(target_os = "ios")))]
mod tests {
    use super::*;

    #[test]
    fn only_lossless_files() {
        let wanted = |f: AudioFormat, name: &str| f.wanted(Path::new(name));
        for name in ["a.flac", "a.FLAC", "a.wav"] {
            assert!(wanted(AudioFormat::Mp3, name) && wanted(AudioFormat::Aiff, name), "{name}");
        }
        assert!(wanted(AudioFormat::Mp3, "a.aif") && !wanted(AudioFormat::Aiff, "a.aif"));
        for name in ["a.mp3", "a.ogg", "a.m4a", "a"] {
            assert!(!wanted(AudioFormat::Mp3, name) && !wanted(AudioFormat::Aiff, name), "{name}");
        }
    }

    /// Run with `--ignored`. Downloads FFmpeg into `target` the first time.
    #[test]
    #[ignore]
    fn sound_tags_and_cover_survive() {
        let own = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ffmpeg");
        if !own.exists() {
            install(&own, |_| ()).unwrap();
        }
        let program = find(&own).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let flac = dir.path().join("Żółw 100% & co.flac");
        let cover = dir.path().join("red.png");
        let drawn = std::process::Command::new(&program)
            .args(["-v", "error", "-f", "lavfi", "-i", "color=red:s=64x64:d=1", "-frames:v", "1"])
            .arg(&cover)
            .status()
            .unwrap();
        assert!(drawn.success());
        let made = std::process::Command::new(&program)
            .args(["-v", "error", "-f", "lavfi", "-i", "sine=440:r=96000:d=5", "-i"])
            .arg(&cover)
            .args(["-map", "0", "-map", "1", "-c:v", "copy", "-disposition:v", "attached_pic"])
            .args(["-c:a", "flac", "-sample_fmt", "s32", "-ac", "2"])
            .args(["-metadata", "title=Tytuł", "-metadata", "artist=Ktoś", "-metadata", "comment=note", "-metadata", "date=1999"])
            .args(["-metadata", "INITIALKEY=Am", "-metadata", "BPM=174.02"])
            .arg(&flac)
            .status()
            .unwrap();
        assert!(made.success());
        let (from, key) = decode::read_meta(&flac);
        assert!((from.duration - 5.0).abs() < 0.01, "{from:?}");
        assert!(key.is_some() && from.bit_depth == 24, "{from:?}");
        for (format, bitrate, rate) in [(AudioFormat::Mp3, 320, 48000), (AudioFormat::Aiff, 4608, 96000)] {
            let to = convert(&program, &flac, format).unwrap();
            let (m, k) = decode::read_meta(&to);
            assert_eq!((&m.title, &m.artist, &m.comment, m.year, k), (&from.title, &from.artist, &from.comment, 1999, key));
            assert!(m.sample_rate == rate && m.bitrate.abs_diff(bitrate) < 5, "{m:?}");
            assert_eq!(decode::artwork(&to), decode::artwork(&flac));
            assert!(decode::artwork(&to).is_some());
            let ext = to.extension().unwrap().to_str().unwrap().to_owned();
            let bytes = std::fs::read(&to).unwrap();
            assert!(bytes.windows(4).any(|w| w == b"TBPM"));
            let frames = decode::decode_bytes(bytes, Some(&ext), |_, _| true).unwrap();
            assert!((frames as f64 / f64::from(rate) - 5.0).abs() < 0.1, "{frames}");
        }
    }
}

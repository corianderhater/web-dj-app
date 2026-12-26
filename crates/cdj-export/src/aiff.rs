use anyhow::{Result, ensure};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

/// Decodes `source` and writes it as 16-bit stereo AIFF.
pub fn convert(source: &Path, dest: &Path) -> Result<()> {
    let bytes = std::fs::read(source)?;
    let ext = source.extension().and_then(|e| e.to_str()).map(str::to_owned);
    let mut w = BufWriter::new(std::fs::File::create(dest)?);
    w.write_all(&[0; 54])?;
    let mut rate = 0;
    let mut failed = None;
    // Triangular dither hides the rounding to 16 bits.
    let mut seed = 0x9E37_79B9u32;
    let mut dither = move || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 65536.0
    };
    let frames = decode::decode_bytes(bytes, ext.as_deref(), |info, s| {
        rate = info.sample_rate;
        for &x in s {
            let v = (x * 32767.0 + dither() - dither()).round().clamp(-32768.0, 32767.0) as i16;
            if let Err(e) = w.write_all(&v.to_be_bytes()) {
                failed = Some(e);
                return false;
            }
        }
        true
    })?;
    if let Some(e) = failed {
        return Err(e.into());
    }
    let data = frames * 4;
    ensure!(data < u32::MAX as u64 - 64, "too long for AIFF");
    let mut h = Vec::with_capacity(54);
    h.extend(b"FORM");
    h.extend((data as u32 + 46).to_be_bytes());
    h.extend(b"AIFFCOMM");
    h.extend(18u32.to_be_bytes());
    h.extend(2u16.to_be_bytes());
    h.extend((frames as u32).to_be_bytes());
    h.extend(16u16.to_be_bytes());
    h.extend(extended(rate));
    h.extend(b"SSND");
    h.extend((data as u32 + 8).to_be_bytes());
    h.extend([0; 8]);
    w.seek(SeekFrom::Start(0))?;
    w.write_all(&h)?;
    w.flush()?;
    Ok(())
}

/// AIFF stores the sample rate as an 80-bit float.
fn extended(rate: u32) -> [u8; 10] {
    let shift = rate.max(1).leading_zeros();
    let mut out = [0; 10];
    out[..2].copy_from_slice(&(16383 + 31 - shift as u16).to_be_bytes());
    out[2..6].copy_from_slice(&(rate << shift).to_be_bytes());
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn sample_rate_encoding() {
        assert_eq!(super::extended(44100), [0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
    }
}

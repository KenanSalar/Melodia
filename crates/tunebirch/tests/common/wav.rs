//! The canonical 44-byte PCM WAV, written by hand since the workspace carries no WAV encoder.

use std::path::Path;

use tunebirch_audio::player::source::audio::Shape;

/// `data` is already interleaved, `bits`-wide little-endian PCM.
pub fn write_wav(path: &Path, shape: Shape, bits: u8, data: &[u8]) -> std::io::Result<()> {
    let channels = shape.channels.get();
    let rate = shape.rate.get();
    let block_align = channels * u16::from(bits / 8);
    let data_len = u32::try_from(data.len()).map_err(std::io::Error::other)?;
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * u32::from(block_align)).to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&u16::from(bits).to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(data);
    std::fs::write(path, wav)
}

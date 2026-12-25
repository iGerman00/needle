//! Streaming decode. Audio is folded into the running measurements packet by
//! packet, so a full song never sits in memory at its native rate.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::audio::{AudioBufferRef, SampleBuffer};
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::{MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;

use crate::tags::{self, Tags};
use crate::Error;

/// File extensions the engine can open.
pub const EXTENSIONS: &[&str] = &[
    "wav", "wave", "aif", "aiff", "aifc", "flac", "mp3", "ogg", "oga", "m4a", "aac", "mp4", "caf",
    "mka",
];

pub fn is_supported(path: &Path) -> bool {
    // macOS resource forks ("._name.wav") carry an audio extension but no audio.
    if path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("._")) {
        return false;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// A WAV whose header is corrected as it is read; other files pass through.
/// The audio in these is intact, only the wrapping is unusual:
/// - recorders that crash leave zeros where the RIFF and data sizes belong,
/// - some exporters pad the PCM format chunk to 20 bytes,
/// - some packs hold Ogg or MP3 data inside a WAV.
struct Repaired<R> {
    file: R,
    /// Bytes of the file hidden from the reader.
    skip: u64,
    len: u64,
    at: u64,
    fixes: Vec<(u64, [u8; 4])>,
}

impl<R: Read + Seek> Repaired<R> {
    fn new(mut file: R, len: u64) -> std::io::Result<Self> {
        let mut fixes = Vec::new();
        let mut skip = 0;
        let mut head = [0u8; 36];
        let got = file.read(&mut head)?;
        if got >= 12 && head.starts_with(b"RIFF") && &head[8..12] == b"WAVE" {
            let size = |n: u64| (n.min(u32::MAX as u64 - 8) as u32).to_le_bytes();
            let word = |i: usize| [head[i], head[i + 1], head[i + 2], head[i + 3]];
            let (mut codec, mut padding) = (0, 0);
            if got == 36 && &head[12..16] == b"fmt " {
                let n = u32::from_le_bytes(word(16)) as u64;
                codec = u16::from_le_bytes([head[20], head[21]]);
                if codec == 1 && (17..=64).contains(&n) && n != 18 && n != 40 {
                    padding = n + (n & 1) - 16;
                }
            }
            let mut at = 12;
            for _ in 0..64 {
                let mut chunk = [0u8; 12];
                if file.seek(SeekFrom::Start(at)).is_err() || file.read_exact(&mut chunk).is_err() {
                    break;
                }
                let n = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as u64;
                if &chunk[..4] == b"data" {
                    if chunk[8..] == *b"OggS" || codec == 0x55 {
                        skip = at + 8;
                    } else if n == 0 && len > at + 8 {
                        fixes.push((at + 4 - padding, size(len - at - 8)));
                    }
                    break;
                }
                at += 8 + n + (n & 1);
            }
            if skip == 0 && padding > 0 {
                // Start late by the padding and lay a plain header over what follows.
                skip = padding;
                fixes.extend((0..36).step_by(4).map(|i| (i as u64, word(i))));
                fixes.push((16, 16u32.to_le_bytes()));
                fixes.push((4, size(len - padding - 8)));
            } else if skip == 0 && head[4..8] == [0; 4] {
                fixes.push((4, size(len - 8)));
            }
        }
        file.seek(SeekFrom::Start(skip))?;
        Ok(Self { file, skip, len: len - skip, at: 0, fixes })
    }
}

impl<R: Read> Read for Repaired<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.file.read(buf)?;
        for (place, bytes) in &self.fixes {
            for (i, b) in bytes.iter().enumerate() {
                if let Some(j) = (place + i as u64).checked_sub(self.at).filter(|j| *j < n as u64) {
                    buf[j as usize] = *b;
                }
            }
        }
        self.at += n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Repaired<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let to = match to {
            SeekFrom::Start(n) => SeekFrom::Start(n.saturating_add(self.skip)),
            other => other,
        };
        self.at = self.file.seek(to)?.saturating_sub(self.skip);
        Ok(self.at)
    }
}

impl<R: Read + Seek + Send + Sync> MediaSource for Repaired<R> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[derive(Debug, Clone, Default)]
pub struct StreamInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    pub truncated: bool,
    /// Only what the decoder passes along; [`tags::read`] knows more.
    pub tags: Tags,
}

fn read_tags(rev: &MetadataRevision, out: &mut Tags) {
    for tag in rev.tags() {
        let Some(value) = tags::clean(&tag.value.to_string()) else { continue };
        match tag.std_key {
            Some(StandardTagKey::Bpm) => out.bpm = tags::tempo(&value),
            Some(StandardTagKey::TrackTitle) => out.title = Some(value),
            Some(StandardTagKey::Artist) => out.artist = Some(value),
            Some(StandardTagKey::Album) => out.album = Some(value),
            Some(StandardTagKey::Genre) => out.genre = Some(value),
            Some(StandardTagKey::Comment) => out.comment = Some(value),
            _ if tag.key.eq_ignore_ascii_case("TKEY") || tag.key.eq_ignore_ascii_case("INITIALKEY") => out.key = tags::key(&value),
            _ => {}
        }
    }
}

/// Decode `path`, handing interleaved blocks to `sink(samples, channels, rate)`.
/// Stops after `max_seconds` or when `sink` returns false.
pub fn decode<F>(path: &Path, max_seconds: f64, sink: F) -> Result<StreamInfo, Error>
where
    F: FnMut(&[f32], usize, u32) -> bool,
{
    decode_from(File::open(path)?, path, max_seconds, sink)
}

/// The same for a file that is already open or in memory. `path` is only its name.
pub fn decode_from<R, F>(mut file: R, path: &Path, max_seconds: f64, mut sink: F) -> Result<StreamInfo, Error>
where
    R: Read + Seek + Send + Sync + 'static,
    F: FnMut(&[f32], usize, u32) -> bool,
{
    let len = file.seek(SeekFrom::End(0))?;
    file.seek(SeekFrom::Start(0))?;
    if len == 0 {
        return Err(Error::Empty);
    }
    // The extension is only a hint; plenty of packs ship MP3 data named .wav.
    let mut magic = [0u8; 12];
    let got = file.read(&mut magic).unwrap_or(0);
    file.seek(SeekFrom::Start(0))?;
    let mut hint = Hint::new();
    let sniffed = match &magic[..got] {
        m if m.starts_with(b"RIFF") => Some("wav"),
        m if m.starts_with(b"FORM") => Some("aiff"),
        m if m.starts_with(b"fLaC") => Some("flac"),
        m if m.starts_with(b"OggS") => Some("ogg"),
        m if m.starts_with(b"ID3") => Some("mp3"),
        _ => None,
    };
    if let Some(ext) = sniffed.or(path.extension().and_then(|e| e.to_str())) {
        hint.with_extension(ext);
    }

    let stream = MediaSourceStream::new(Box::new(Repaired::new(file, len)?), Default::default());
    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions { enable_gapless: true, ..Default::default() },
            &MetadataOptions::default(),
        )
        .map_err(|e| Error::Decode(e.to_string()))?;

    let mut info = StreamInfo::default();
    if let Some(meta) = probed.metadata.get()
        && let Some(rev) = meta.current()
    {
        read_tags(rev, &mut info.tags);
    }
    let mut format = probed.format;
    if let Some(rev) = format.metadata().current() {
        read_tags(rev, &mut info.tags);
    }

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| Error::Decode("no audio track".into()))?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| Error::Decode(e.to_string()))?;

    let mut buf: Option<SampleBuffer<f32>> = None;
    let mut bad_packets = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            // Truncated files are common in the wild: keep what was decoded.
            Err(SymError::IoError(_)) | Err(SymError::ResetRequired) => break,
            Err(e) if info.frames == 0 => return Err(Error::Decode(e.to_string())),
            Err(_) => break,
        };
        if packet.track_id() != id {
            continue;
        }
        let decoded: AudioBufferRef = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) if bad_packets < 64 => {
                bad_packets += 1;
                continue;
            }
            Err(_) => break,
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count();
        if decoded.frames() == 0 || channels == 0 || spec.rate == 0 {
            continue;
        }
        if info.sample_rate == 0 {
            info.sample_rate = spec.rate;
            info.channels = channels as u16;
        } else if info.sample_rate != spec.rate || info.channels as usize != channels {
            break;
        }
        let need = decoded.capacity() * channels;
        if buf.as_ref().is_none_or(|b| b.capacity() < need) {
            buf = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
        }
        let b = buf.as_mut().expect("allocated above");
        b.copy_interleaved_ref(decoded);
        info.frames += (b.samples().len() / channels) as u64;
        if !sink(b.samples(), channels, spec.rate) {
            break;
        }
        if info.frames as f64 > max_seconds * spec.rate as f64 {
            info.truncated = true;
            break;
        }
    }
    if info.frames == 0 {
        return Err(Error::Empty);
    }
    Ok(info)
}

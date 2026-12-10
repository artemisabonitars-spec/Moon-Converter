use crate::error::{MoonError, MoonResult};
use crate::types::{CoverArt, TrackMetadata};
use base64::Engine;
use hound::{SampleFormat, WavSpec, WavWriter};
use std::fs::File;
use std::io::Cursor;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, StandardTagKey, Visual};
use symphonia::core::probe::Hint;

/// Metadatos y propiedades técnicas de un archivo PCM inspeccionado.
#[derive(Debug, Clone)]
pub struct PcmInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub total_frames: u64,
    pub duration_ms: f64,
    pub metadata: TrackMetadata,
}

/// Audio PCM decodificado en punto flotante de 64 bits (planos por canal: `samples[ch][frame]`).
pub struct DecodedPcm {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<Vec<f64>>,
}

/// Inspecciona cabeceras, duración y metadatos de cualquier archivo PCM soportado por Symphonia
/// sin decodificar todo el audio.
pub fn probe_pcm(path: &Path) -> MoonResult<PcmInfo> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| MoonError::PcmDecode(format!("No se pudo abrir el contenedor: {e}")))?;

    let mut metadata = TrackMetadata::default();
    if let Some(meta_rev) = probed.metadata.get().and_then(|m| m.current().cloned()) {
        extract_symphonia_metadata(&meta_rev, &mut metadata);
    }
    if let Some(meta_rev) = probed.format.metadata().current().cloned() {
        extract_symphonia_metadata(&meta_rev, &mut metadata);
    }

    let track = probed
        .format
        .default_track()
        .ok_or_else(|| MoonError::PcmDecode("No se encontró ninguna pista de audio".into()))?;

    let params = &track.codec_params;
    let sample_rate = params
        .sample_rate
        .ok_or_else(|| MoonError::PcmDecode("Frecuencia de muestreo desconocida".into()))?;
    let channels = params
        .channels
        .map(|c| c.count() as u16)
        .unwrap_or(2);
    let bits_per_sample = params
        .bits_per_sample
        .or(params.bits_per_coded_sample)
        .unwrap_or(16) as u16;
    let total_frames = params.n_frames.unwrap_or(0);
    let duration_ms = if sample_rate > 0 {
        (total_frames as f64 * 1000.0) / sample_rate as f64
    } else {
        0.0
    };

    Ok(PcmInfo {
        sample_rate,
        channels,
        bits_per_sample,
        total_frames,
        duration_ms,
        metadata,
    })
}

/// Decodifica un archivo PCM completo a `f64` plano (`[-1.0 .. 1.0]`).
pub fn decode_pcm_all(path: &Path) -> MoonResult<DecodedPcm> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let mut probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| MoonError::PcmDecode(e.to_string()))?;

    let track = probed
        .format
        .default_track()
        .ok_or_else(|| MoonError::PcmDecode("No hay pista de audio en el archivo".into()))?;
    let track_id = track.id;
    let sample_rate = track
        .codec_params
        .sample_rate
        .ok_or_else(|| MoonError::PcmDecode("Frecuencia de muestreo desconocida".into()))?;
    let channels = track
        .codec_params
        .channels
        .map(|c| c.count())
        .unwrap_or(2);
    let est_frames = track.codec_params.n_frames.unwrap_or(0) as usize;

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| MoonError::PcmDecode(e.to_string()))?;

    let mut samples: Vec<Vec<f64>> = (0..channels)
        .map(|_| Vec::with_capacity(est_frames))
        .collect();
    let mut sample_buf: Option<SampleBuffer<f64>> = None;

    loop {
        let packet = match probed.format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(ref e))
                if e.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(e) => return Err(MoonError::PcmDecode(e.to_string())),
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(MoonError::PcmDecode(e.to_string())),
        };

        let spec = *decoded.spec();
        let ch_count = spec.channels.count();
        if samples.len() != ch_count {
            samples = vec![Vec::new(); ch_count];
        }

        let buf = sample_buf.get_or_insert_with(|| {
            SampleBuffer::<f64>::new(decoded.capacity() as u64, spec)
        });
        buf.copy_interleaved_ref(decoded);
        let interleaved = buf.samples();
        let frames = interleaved.len() / ch_count;

        for f in 0..frames {
            let base = f * ch_count;
            for c in 0..ch_count {
                samples[c].push(interleaved[base + c]);
            }
        }
    }

    Ok(DecodedPcm {
        sample_rate,
        channels: samples.len() as u16,
        samples,
    })
}

/// Escribe audio PCM `f64` plano en un archivo WAV de 16, 24 o 32 bits (float).
pub fn write_wav_file(
    path: &Path,
    samples: &[Vec<f64>],
    sample_rate: u32,
    bit_depth: u16,
) -> MoonResult<()> {
    let channels = samples.len() as u16;
    let frames = samples.first().map(|c| c.len()).unwrap_or(0);

    let (bits, fmt) = match bit_depth {
        16 => (16, SampleFormat::Int),
        24 => (24, SampleFormat::Int),
        _ => (32, SampleFormat::Float),
    };

    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample: bits,
        sample_format: fmt,
    };

    let mut writer = WavWriter::create(path, spec)
        .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;

    match (bits, fmt) {
        (16, SampleFormat::Int) => {
            for i in 0..frames {
                for ch in samples {
                    let s = (ch[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
                    writer
                        .write_sample(s)
                        .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
                }
            }
        }
        (24, SampleFormat::Int) => {
            for i in 0..frames {
                for ch in samples {
                    let s = (ch[i].clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                    writer
                        .write_sample(s)
                        .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
                }
            }
        }
        _ => {
            for i in 0..frames {
                for ch in samples {
                    writer
                        .write_sample(ch[i] as f32)
                        .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
                }
            }
        }
    }

    writer
        .finalize()
        .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
    Ok(())
}

/// Codifica un pequeño fragmento PCM en memoria como WAV 16-bit (base64) para preescucha instantánea en la UI.
pub fn encode_preview_wav_base64(samples: &[Vec<f64>], sample_rate: u32) -> MoonResult<String> {
    let channels = samples.len().min(2) as u16;
    let frames = samples.first().map(|c| c.len()).unwrap_or(0);
    let spec = WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::<u8>::new());
    {
        let mut writer = WavWriter::new(&mut cursor, spec)
            .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
        for i in 0..frames {
            for ch in samples.iter().take(channels as usize) {
                let s = (ch[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
                writer
                    .write_sample(s)
                    .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
            }
        }
        writer
            .finalize()
            .map_err(|e| MoonError::Io(std::io::Error::other(e.to_string())))?;
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(cursor.into_inner()))
}

fn extract_symphonia_metadata(
    rev: &symphonia::core::meta::MetadataRevision,
    meta: &mut TrackMetadata,
) {
    for tag in rev.tags() {
        let val = tag.value.to_string();
        if val.trim().is_empty() {
            continue;
        }
        match tag.std_key {
            Some(StandardTagKey::TrackTitle) if meta.title.is_empty() => meta.title = val,
            Some(StandardTagKey::Artist) if meta.artist.is_empty() => meta.artist = val,
            Some(StandardTagKey::Album) if meta.album.is_empty() => meta.album = val,
            Some(StandardTagKey::AlbumArtist) if meta.album_artist.is_empty() => {
                meta.album_artist = val
            }
            Some(StandardTagKey::TrackNumber) if meta.track_number.is_none() => {
                meta.track_number = parse_slash_num(&val).0;
                if meta.total_tracks.is_none() {
                    meta.total_tracks = parse_slash_num(&val).1;
                }
            }
            Some(StandardTagKey::TrackTotal) if meta.total_tracks.is_none() => {
                meta.total_tracks = val.trim().parse().ok();
            }
            Some(StandardTagKey::DiscNumber) if meta.disc_number.is_none() => {
                meta.disc_number = parse_slash_num(&val).0;
                if meta.total_discs.is_none() {
                    meta.total_discs = parse_slash_num(&val).1;
                }
            }
            Some(StandardTagKey::DiscTotal) if meta.total_discs.is_none() => {
                meta.total_discs = val.trim().parse().ok();
            }
            Some(StandardTagKey::Date) if meta.year.is_none() => {
                meta.year = val.trim().get(0..4).and_then(|s| s.parse().ok());
            }
            Some(StandardTagKey::Genre) if meta.genre.is_empty() => meta.genre = val,
            Some(StandardTagKey::Composer) if meta.composer.is_empty() => meta.composer = val,
            Some(StandardTagKey::Comment) if meta.comment.is_empty() => meta.comment = val,
            _ => {}
        }
    }

    if meta.cover.is_none() {
        if let Some(vis) = rev.visuals().first() {
            meta.cover = Some(visual_to_cover(vis));
        }
    }
}

fn parse_slash_num(s: &str) -> (Option<u32>, Option<u32>) {
    let mut parts = s.trim().split('/');
    let a = parts.next().and_then(|p| p.trim().parse().ok());
    let b = parts.next().and_then(|p| p.trim().parse().ok());
    (a, b)
}

fn visual_to_cover(vis: &Visual) -> CoverArt {
    CoverArt {
        mime_type: if vis.media_type.is_empty() {
            "image/jpeg".to_string()
        } else {
            vis.media_type.clone()
        },
        data_base64: base64::engine::general_purpose::STANDARD.encode(&vis.data),
    }
}

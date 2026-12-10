use crate::dsd::BYTE_POPCOUNT_SIGNED;
use crate::dsd::dff::DffReader;
use crate::dsd::dsf::DsfReader;
use crate::dsd::ms_to_dsd_byte_offset;
use crate::dsp::dsd_to_pcm::dsd_planar_msb_to_pcm;
use crate::error::MoonResult;
use crate::pcm::{decode_pcm_all, encode_preview_wav_base64};
use crate::sacd::SacdIsoReader;
use crate::types::{AudioFormat, TrackSourceInfo, WaveformData};
use std::collections::VecDeque;

/// Resultado de detección automática de silencios al inicio y final de una pista.
#[derive(Debug, Clone, Copy)]
pub struct SilenceDetection {
    /// Punto de inicio recomendado (ms), ya aplicando `pre_roll_ms`.
    pub start_ms: f64,
    /// Punto de fin recomendado (ms) donde comienza el silencio final.
    pub end_ms: f64,
}

/// Detecta el silencio inicial y final sobre muestras PCM `f64` planas usando envolvente RMS por bloques de 5 ms.
pub fn detect_silence_pcm(
    samples: &[Vec<f64>],
    sample_rate: u32,
    threshold_db: f64,
    pre_roll_ms: f64,
) -> SilenceDetection {
    let frames = samples.first().map(|c| c.len()).unwrap_or(0);
    if frames == 0 || sample_rate == 0 {
        return SilenceDetection {
            start_ms: 0.0,
            end_ms: 0.0,
        };
    }

    let total_ms = (frames as f64 * 1000.0) / sample_rate as f64;
    let threshold_lin = 10.0_f64.powf(threshold_db / 20.0);
    let block_frames = ((sample_rate as f64 * 0.005).round() as usize).max(16);
    let num_blocks = frames.div_ceil(block_frames);

    let mut first_active_block: Option<usize> = None;
    let mut last_active_block: Option<usize> = None;

    for b in 0..num_blocks {
        let start = b * block_frames;
        let end = (start + block_frames).min(frames);
        let len = (end - start) as f64;
        let mut max_rms = 0.0_f64;

        for ch in samples {
            let mut sum_sq = 0.0_f64;
            for &s in &ch[start..end] {
                sum_sq += s * s;
            }
            let rms = (sum_sq / len).sqrt();
            if rms > max_rms {
                max_rms = rms;
            }
        }

        if max_rms >= threshold_lin {
            if first_active_block.is_none() {
                first_active_block = Some(b);
            }
            last_active_block = Some(b);
        }
    }

    let raw_start_ms = first_active_block
        .map(|b| (b * block_frames) as f64 * 1000.0 / sample_rate as f64)
        .unwrap_or(0.0);
    let start_ms = (raw_start_ms - pre_roll_ms).max(0.0);

    let end_ms = last_active_block
        .map(|b| (((b + 1) * block_frames).min(frames) as f64 * 1000.0 / sample_rate as f64 + pre_roll_ms).min(total_ms))
        .unwrap_or(total_ms);

    SilenceDetection { start_ms, end_ms }
}

/// Convierte bytes DSD de un canal (en orden MSB o LSB; el popcount es invariante al orden de bits!)
/// en una envolvente de baja frecuencia filtrada mediante un filtro CIC-2 (media móvil triangular)
/// que suprime el ruido ultrasónico DSD > 25 kHz y devuelve `(picos, rms_db)` por bloque.
pub fn compute_dsd_envelope_bins(
    channels: &[Vec<u8>],
    sample_rate: u32,
    bins: usize,
) -> (Vec<f32>, Vec<f32>) {
    let total_bytes = channels.first().map(|c| c.len()).unwrap_or(0);
    if total_bytes == 0 || bins == 0 || sample_rate == 0 {
        return (vec![0.0; bins], vec![-120.0; bins]);
    }

    // Ventana de promediado CIC (~45 µs): primer nulo en ~22 kHz para rechazar ruido ultrasónico DSD
    let win = ((sample_rate as usize) / 176_400).clamp(8, 128);
    let scale = 1.0 / (8.0 * (win as f64) * (win as f64));
    // En DSD el nivel 0 dB SACD es 0.5 de índice de modulación (+6 dB compensación visual)
    let sacd_gain = 2.0;

    let mut peaks = vec![0.0_f32; bins];
    let mut rms_sq_max = vec![0.0_f64; bins];

    for ch in channels {
        let mut q1: VecDeque<i32> = VecDeque::with_capacity(win + 1);
        let mut q2: VecDeque<i32> = VecDeque::with_capacity(win + 1);
        let mut sum1: i32 = 0;
        let mut sum2: i32 = 0;
        let mut dc_est: f64 = 0.0;

        let mut bin_sum_sq = vec![0.0_f64; bins];
        let mut bin_counts = vec![0usize; bins];

        for (i, &byte) in ch.iter().enumerate() {
            let v = BYTE_POPCOUNT_SIGNED[byte as usize] as i32;
            sum1 += v;
            q1.push_back(v);
            if q1.len() > win {
                sum1 -= q1.pop_front().unwrap();
            }

            sum2 += sum1;
            q2.push_back(sum1);
            if q2.len() > win {
                sum2 -= q2.pop_front().unwrap();
            }

            // Ignorar transitorio inicial de llenado del filtro
            if i < win * 2 {
                continue;
            }

            let raw = (sum2 as f64) * scale * sacd_gain;
            // Bloqueo DC muy lento para no confundir offset DC con señal
            dc_est = dc_est * 0.9995 + raw * 0.0005;
            let amp = raw - dc_est;

            let bin_idx = ((i as u128 * bins as u128) / total_bytes as u128) as usize;
            let bin_idx = bin_idx.min(bins - 1);

            let abs_a = amp.abs();
            if (abs_a as f32) > peaks[bin_idx] {
                peaks[bin_idx] = (abs_a as f32).min(1.0);
            }
            bin_sum_sq[bin_idx] += amp * amp;
            bin_counts[bin_idx] += 1;
        }

        for b in 0..bins {
            if bin_counts[b] > 0 {
                let mean_sq = bin_sum_sq[b] / bin_counts[b] as f64;
                if mean_sq > rms_sq_max[b] {
                    rms_sq_max[b] = mean_sq;
                }
            }
        }
    }

    let rms_db: Vec<f32> = rms_sq_max
        .into_iter()
        .map(|msq| {
            let rms = msq.sqrt();
            if rms <= 1e-6 {
                -120.0_f32
            } else {
                (20.0 * rms.log10()).clamp(-120.0, 0.0) as f32
            }
        })
        .collect();

    (peaks, rms_db)
}

/// Detecta silencio inicial/final sobre bins RMS ya calculados para una ventana de tiempo.
pub fn detect_silence_from_rms_bins(
    rms_db: &[f32],
    window_start_ms: f64,
    window_end_ms: f64,
    threshold_db: f64,
    pre_roll_ms: f64,
) -> SilenceDetection {
    if rms_db.is_empty() || window_end_ms <= window_start_ms {
        return SilenceDetection {
            start_ms: window_start_ms,
            end_ms: window_end_ms,
        };
    }

    let n = rms_db.len();
    let bin_ms = (window_end_ms - window_start_ms) / n as f64;
    let thresh = threshold_db as f32;

    let first = rms_db.iter().position(|&db| db >= thresh);
    let last = rms_db.iter().rposition(|&db| db >= thresh);

    let start_ms = first
        .map(|i| (window_start_ms + i as f64 * bin_ms - pre_roll_ms).max(window_start_ms))
        .unwrap_or(window_start_ms);

    let end_ms = last
        .map(|i| (window_start_ms + (i + 1) as f64 * bin_ms + pre_roll_ms).min(window_end_ms))
        .unwrap_or(window_end_ms);

    SilenceDetection { start_ms, end_ms }
}

/// Analiza una ventana de tiempo de cualquier pista soportada (PCM, DSF, DFF o pista SACD ISO)
/// y devuelve su forma de onda para el editor interactivo + puntos automáticos de recorte.
pub fn analyze_track_waveform(
    source: &TrackSourceInfo,
    window_start_ms: f64,
    window_end_ms: Option<f64>,
    bins: usize,
    threshold_db: f64,
    pre_roll_ms: f64,
) -> MoonResult<WaveformData> {
    let bins = bins.clamp(64, 2048);
    let total_ms = source.duration_ms.max(1.0);
    let w_start = window_start_ms.clamp(0.0, total_ms);
    let w_end = window_end_ms
        .unwrap_or(total_ms)
        .clamp(w_start + 10.0, total_ms.max(w_start + 10.0));

    match source.format {
        AudioFormat::Dsf => {
            let mut reader = DsfReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let start_byte = ms_to_dsd_byte_offset(w_start, sr);
            let end_byte = ms_to_dsd_byte_offset(w_end, sr).min(reader.header.bytes_per_channel());
            let count = end_byte.saturating_sub(start_byte) as usize;
            // Para ventanas largas (ej. pista completa de 5 min), muestreamos por tramos si supera 24 MB/canal
            let (peaks, rms_db) = if count <= 24 * 1024 * 1024 {
                let planar = reader.read_planar_msb(start_byte, count)?;
                compute_dsd_envelope_bins(&planar, sr, bins)
            } else {
                sample_dsf_strided(&mut reader, start_byte, end_byte, sr, bins)?
            };
            let det = detect_silence_from_rms_bins(&rms_db, w_start, w_end, threshold_db, pre_roll_ms);
            Ok(WaveformData {
                total_duration_ms: total_ms,
                window_start_ms: w_start,
                window_end_ms: w_end,
                peaks,
                rms_db,
                auto_start_ms: det.start_ms,
                auto_end_ms: det.end_ms,
            })
        }
        AudioFormat::Dff => {
            let mut reader = DffReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let start_byte = ms_to_dsd_byte_offset(w_start, sr);
            let end_byte = ms_to_dsd_byte_offset(w_end, sr).min(reader.header.bytes_per_channel());
            let count = end_byte.saturating_sub(start_byte) as usize;
            let (peaks, rms_db) = if count <= 24 * 1024 * 1024 {
                let planar = reader.read_planar_msb(start_byte, count)?;
                compute_dsd_envelope_bins(&planar, sr, bins)
            } else {
                sample_dff_strided(&mut reader, start_byte, end_byte, sr, bins)?
            };
            let det = detect_silence_from_rms_bins(&rms_db, w_start, w_end, threshold_db, pre_roll_ms);
            Ok(WaveformData {
                total_duration_ms: total_ms,
                window_start_ms: w_start,
                window_end_ms: w_end,
                peaks,
                rms_db,
                auto_start_ms: det.start_ms,
                auto_end_ms: det.end_ms,
            })
        }
        AudioFormat::SacdIso => {
            let mut iso = SacdIsoReader::open(&source.path)?;
            let area = source.sacd_area.unwrap_or(crate::types::SacdAreaKind::Stereo);
            let track_num = source.sacd_track_index.unwrap_or(1);
            let track = iso.find_track(area, track_num)?;
            let sr = track.sample_rate;
            let ch = track.channels as usize;
            let start_byte = ms_to_dsd_byte_offset(w_start, sr);
            let end_byte = ms_to_dsd_byte_offset(w_end, sr);

            let mut planar = vec![Vec::<u8>::new(); ch];
            let mut cursor_per_ch = 0u64;
            let max_collect = (24 * 1024 * 1024usize).min(end_byte.saturating_sub(start_byte) as usize);

            let _ = iso.stream_track_dsd_msb(&track, |interleaved, _| {
                let frames = interleaved.len() / ch;
                let chunk_start = cursor_per_ch;
                let chunk_end = cursor_per_ch + frames as u64;
                cursor_per_ch = chunk_end;

                if chunk_end <= start_byte {
                    return Ok(());
                }
                if chunk_start >= end_byte || planar[0].len() >= max_collect {
                    return Err(crate::error::MoonError::Cancelled);
                }

                let lo = start_byte.max(chunk_start) - chunk_start;
                let hi = end_byte.min(chunk_end) - chunk_start;
                for i in (lo as usize)..(hi as usize) {
                    if planar[0].len() >= max_collect {
                        break;
                    }
                    let base = i * ch;
                    for c in 0..ch {
                        planar[c].push(interleaved[base + c]);
                    }
                }
                Ok(())
            });

            let (peaks, rms_db) = compute_dsd_envelope_bins(&planar, sr, bins);
            let det = detect_silence_from_rms_bins(&rms_db, w_start, w_end, threshold_db, pre_roll_ms);
            Ok(WaveformData {
                total_duration_ms: total_ms,
                window_start_ms: w_start,
                window_end_ms: w_end,
                peaks,
                rms_db,
                auto_start_ms: det.start_ms,
                auto_end_ms: det.end_ms,
            })
        }
        _ => {
            // PCM (WAV, FLAC, AIFF, ALAC, MP3, OGG)
            let decoded = decode_pcm_all(&source.path)?;
            let sr = decoded.sample_rate;
            let total_frames = decoded.samples.first().map(|c| c.len()).unwrap_or(0);
            let real_total_ms = if sr > 0 {
                (total_frames as f64 * 1000.0) / sr as f64
            } else {
                total_ms
            };
            let w_s = w_start.clamp(0.0, real_total_ms);
            let w_e = window_end_ms
                .unwrap_or(real_total_ms)
                .clamp(w_s + 10.0, real_total_ms.max(w_s + 10.0));

            let f_start = ((w_s / 1000.0) * sr as f64).round() as usize;
            let f_end = (((w_e / 1000.0) * sr as f64).round() as usize).min(total_frames);
            let span = f_end.saturating_sub(f_start).max(1);

            let mut peaks = vec![0.0_f32; bins];
            let mut rms_db = vec![-120.0_f32; bins];

            for b in 0..bins {
                let s0 = f_start + (b * span) / bins;
                let s1 = (f_start + ((b + 1) * span) / bins).max(s0 + 1).min(f_end);
                if s0 >= f_end {
                    break;
                }
                let count = (s1 - s0) as f64;
                let mut peak = 0.0_f64;
                let mut max_rms = 0.0_f64;
                for ch in &decoded.samples {
                    let mut sum_sq = 0.0;
                    for &v in &ch[s0..s1] {
                        let a = v.abs();
                        if a > peak {
                            peak = a;
                        }
                        sum_sq += v * v;
                    }
                    let rms = (sum_sq / count).sqrt();
                    if rms > max_rms {
                        max_rms = rms;
                    }
                }
                peaks[b] = peak.min(1.0) as f32;
                rms_db[b] = if max_rms <= 1e-6 {
                    -120.0
                } else {
                    (20.0 * max_rms.log10()).clamp(-120.0, 0.0) as f32
                };
            }

            let det = detect_silence_from_rms_bins(&rms_db, w_s, w_e, threshold_db, pre_roll_ms);
            Ok(WaveformData {
                total_duration_ms: real_total_ms,
                window_start_ms: w_s,
                window_end_ms: w_e,
                peaks,
                rms_db,
                auto_start_ms: det.start_ms,
                auto_end_ms: det.end_ms,
            })
        }
    }
}

/// Genera un clip WAV (44.1 kHz, 16-bit, base64) desde `start_ms` durante `duration_ms`
/// para que el usuario escuche el punto exacto de recorte en cualquier formato (DSF, DFF, SACD ISO o PCM).
pub fn generate_audio_preview_base64(
    source: &TrackSourceInfo,
    start_ms: f64,
    duration_ms: f64,
) -> MoonResult<String> {
    let dur = duration_ms.clamp(500.0, 12_000.0);

    match source.format {
        AudioFormat::Dsf => {
            let mut reader = DsfReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let start_byte = ms_to_dsd_byte_offset(start_ms, sr);
            let len_bytes = ms_to_dsd_byte_offset(dur, sr) as usize;
            let planar = reader.read_planar_msb(start_byte, len_bytes)?;
            let stereo: Vec<Vec<u8>> = planar.into_iter().take(2).collect();
            let pcm = dsd_planar_msb_to_pcm(&stereo, sr, 44_100, 6.0);
            encode_preview_wav_base64(&pcm, 44_100)
        }
        AudioFormat::Dff => {
            let mut reader = DffReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let start_byte = ms_to_dsd_byte_offset(start_ms, sr);
            let len_bytes = ms_to_dsd_byte_offset(dur, sr) as usize;
            let planar = reader.read_planar_msb(start_byte, len_bytes)?;
            let stereo: Vec<Vec<u8>> = planar.into_iter().take(2).collect();
            let pcm = dsd_planar_msb_to_pcm(&stereo, sr, 44_100, 6.0);
            encode_preview_wav_base64(&pcm, 44_100)
        }
        AudioFormat::SacdIso => {
            let mut iso = SacdIsoReader::open(&source.path)?;
            let area = source.sacd_area.unwrap_or(crate::types::SacdAreaKind::Stereo);
            let track_num = source.sacd_track_index.unwrap_or(1);
            let track = iso.find_track(area, track_num)?;
            let sr = track.sample_rate;
            let ch = track.channels as usize;
            let out_ch = ch.min(2);
            let start_byte = ms_to_dsd_byte_offset(start_ms, sr);
            let end_byte = start_byte + ms_to_dsd_byte_offset(dur, sr);

            let mut planar = vec![Vec::<u8>::new(); out_ch];
            let mut cursor_per_ch = 0u64;
            let _ = iso.stream_track_dsd_msb(&track, |interleaved, _| {
                let frames = interleaved.len() / ch;
                let chunk_start = cursor_per_ch;
                let chunk_end = cursor_per_ch + frames as u64;
                cursor_per_ch = chunk_end;

                if chunk_end <= start_byte {
                    return Ok(());
                }
                if chunk_start >= end_byte {
                    return Err(crate::error::MoonError::Cancelled);
                }
                let lo = start_byte.max(chunk_start) - chunk_start;
                let hi = end_byte.min(chunk_end) - chunk_start;
                for i in (lo as usize)..(hi as usize) {
                    let base = i * ch;
                    for c in 0..out_ch {
                        planar[c].push(interleaved[base + c]);
                    }
                }
                Ok(())
            });

            let pcm = dsd_planar_msb_to_pcm(&planar, sr, 44_100, 6.0);
            encode_preview_wav_base64(&pcm, 44_100)
        }
        _ => {
            let decoded = decode_pcm_all(&source.path)?;
            let sr = decoded.sample_rate;
            let f_start = ((start_ms / 1000.0) * sr as f64).round() as usize;
            let f_len = ((dur / 1000.0) * sr as f64).round() as usize;
            let total = decoded.samples.first().map(|c| c.len()).unwrap_or(0);
            let f_start = f_start.min(total);
            let f_end = (f_start + f_len).min(total);
            let sliced: Vec<Vec<f64>> = decoded
                .samples
                .into_iter()
                .take(2)
                .map(|ch| ch[f_start..f_end].to_vec())
                .collect();
            encode_preview_wav_base64(&sliced, sr)
        }
    }
}

/// Muestreo rápido por bloques equiespaciados para archivos DSF muy largos (> 60 s).
fn sample_dsf_strided(
    reader: &mut DsfReader,
    start_byte: u64,
    end_byte: u64,
    sr: u32,
    bins: usize,
) -> MoonResult<(Vec<f32>, Vec<f32>)> {
    let span = end_byte.saturating_sub(start_byte).max(1);
    let sample_chunk = ((sr as usize) / 200).clamp(2048, 32768); // ~5 ms por bin
    let mut peaks = vec![0.0_f32; bins];
    let mut rms_db = vec![-120.0_f32; bins];

    for b in 0..bins {
        let pos = start_byte + (span * b as u64) / bins as u64;
        let len = (end_byte.saturating_sub(pos) as usize).min(sample_chunk);
        if len == 0 {
            continue;
        }
        let planar = reader.read_planar_msb(pos, len)?;
        let (p, r) = compute_dsd_envelope_bins(&planar, sr, 1);
        peaks[b] = p[0];
        rms_db[b] = r[0];
    }
    Ok((peaks, rms_db))
}

/// Muestreo rápido por bloques equiespaciados para archivos DFF muy largos (> 60 s).
fn sample_dff_strided(
    reader: &mut DffReader,
    start_byte: u64,
    end_byte: u64,
    sr: u32,
    bins: usize,
) -> MoonResult<(Vec<f32>, Vec<f32>)> {
    let span = end_byte.saturating_sub(start_byte).max(1);
    let sample_chunk = ((sr as usize) / 200).clamp(2048, 32768);
    let mut peaks = vec![0.0_f32; bins];
    let mut rms_db = vec![-120.0_f32; bins];

    for b in 0..bins {
        let pos = start_byte + (span * b as u64) / bins as u64;
        let len = (end_byte.saturating_sub(pos) as usize).min(sample_chunk);
        if len == 0 {
            continue;
        }
        let planar = reader.read_planar_msb(pos, len)?;
        let (p, r) = compute_dsd_envelope_bins(&planar, sr, 1);
        peaks[b] = p[0];
        rms_db[b] = r[0];
    }
    Ok((peaks, rms_db))
}

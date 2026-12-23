use crate::dsd::dff::{DffReader, DffWriter};
use crate::dsd::dsf::{DsfReader, DsfWriter};
use crate::dsd::ms_to_dsd_byte_offset;
use crate::dsp::dsd_to_pcm::dsd_planar_msb_to_pcm;
use crate::dsp::pcm_to_dsd_planar_msb;
use crate::error::{MoonError, MoonResult};
use crate::pcm::{decode_pcm_all, probe_pcm, write_wav_file};
use crate::sacd::SacdIsoReader;
use crate::silence::{analyze_track_waveform, detect_silence_pcm};
use crate::types::{
    AudioFormat, ConversionConfig, DsdRate, OutputFormat, ProgressEvent, SacdAreaKind,
    TrackMetadata, TrackSourceInfo, TrimConfig, TrimMode,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Inspecciona una ruta (archivo DSF, DFF, PCM o imagen SACD ISO) y devuelve todas las pistas descubiertas.
/// Para un SACD ISO devuelve todas las pistas de las áreas Estéreo y Multicanal con sus metadatos SACDText.
pub fn inspect_path(path: &Path) -> MoonResult<Vec<TrackSourceInfo>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let format = AudioFormat::from_extension(ext).ok_or_else(|| {
        MoonError::UnsupportedFormat(format!("Extensión no soportada: .{ext}"))
    })?;

    let file_size_bytes = std::fs::metadata(path)?.len();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Sin título")
        .to_string();

    match format {
        AudioFormat::Dsf => {
            let reader = DsfReader::open(path)?;
            let h = &reader.header;
            let mut metadata = reader.metadata.clone();
            if metadata.title.is_empty() {
                metadata.title = stem;
            }
            let badge = format!("DSF · {}", DsdRate::label_for_hz(h.sample_rate));
            let mut info = TrackSourceInfo {
                id: format!("dsf:{}", path.display()),
                path: path.to_path_buf(),
                format,
                sacd_area: None,
                sacd_track_index: None,
                is_dst_compressed: false,
                channels: h.channels,
                sample_rate: h.sample_rate,
                bits_per_sample: 1,
                duration_ms: h.duration_ms(),
                file_size_bytes,
                format_badge: badge,
                metadata,
                detected_leading_silence_ms: None,
                detected_trailing_end_ms: None,
            };
            // Detección rápida del silencio inicial en los primeros 15 s
            if let Ok(wf) = analyze_track_waveform(&info, 0.0, Some(15_000.0_f64.min(info.duration_ms)), 300, -60.0, 40.0) {
                info.detected_leading_silence_ms = Some(wf.auto_start_ms);
            }
            Ok(vec![info])
        }
        AudioFormat::Dff => {
            let reader = DffReader::open(path)?;
            let h = &reader.header;
            let mut metadata = reader.metadata.clone();
            if metadata.title.is_empty() {
                metadata.title = stem;
            }
            let dst_tag = if h.is_dst { " DST" } else { "" };
            let badge = format!("DFF{dst_tag} · {}", DsdRate::label_for_hz(h.sample_rate));
            let mut info = TrackSourceInfo {
                id: format!("dff:{}", path.display()),
                path: path.to_path_buf(),
                format,
                sacd_area: None,
                sacd_track_index: None,
                is_dst_compressed: h.is_dst,
                channels: h.channels,
                sample_rate: h.sample_rate,
                bits_per_sample: 1,
                duration_ms: h.duration_ms(),
                file_size_bytes,
                format_badge: badge,
                metadata,
                detected_leading_silence_ms: None,
                detected_trailing_end_ms: None,
            };
            if !h.is_dst {
                if let Ok(wf) = analyze_track_waveform(&info, 0.0, Some(15_000.0_f64.min(info.duration_ms)), 300, -60.0, 40.0) {
                    info.detected_leading_silence_ms = Some(wf.auto_start_ms);
                }
            }
            Ok(vec![info])
        }
        AudioFormat::SacdIso => {
            let iso = SacdIsoReader::open(path)?;
            let mut tracks_out = Vec::new();
            for area in &iso.info.areas {
                let area_label = match area.kind {
                    SacdAreaKind::Stereo => "2.0",
                    SacdAreaKind::Multichannel => "MCH",
                };
                let dst_tag = if area.is_dst { " DST" } else { "" };
                for tr in &area.tracks {
                    let badge = format!("SACD {area_label}{dst_tag} · DSD64");
                    let id = format!(
                        "iso:{}:{:?}:{}",
                        path.display(),
                        area.kind,
                        tr.track_number
                    );
                    tracks_out.push(TrackSourceInfo {
                        id,
                        path: path.to_path_buf(),
                        format: AudioFormat::SacdIso,
                        sacd_area: Some(area.kind),
                        sacd_track_index: Some(tr.track_number),
                        is_dst_compressed: tr.is_dst,
                        channels: tr.channels,
                        sample_rate: tr.sample_rate,
                        bits_per_sample: 1,
                        duration_ms: tr.duration_ms,
                        file_size_bytes: (tr.length_lsn as u64) * 2048,
                        format_badge: badge,
                        metadata: tr.metadata.clone(),
                        detected_leading_silence_ms: None,
                        detected_trailing_end_ms: None,
                    });
                }
            }
            Ok(tracks_out)
        }
        _ => {
            let info_pcm = probe_pcm(path)?;
            let mut metadata = info_pcm.metadata;
            if metadata.title.is_empty() {
                metadata.title = stem;
            }
            let badge = format!(
                "{} · {} bit / {}",
                format.label(),
                info_pcm.bits_per_sample,
                DsdRate::label_for_hz(info_pcm.sample_rate)
            );
            Ok(vec![TrackSourceInfo {
                id: format!("pcm:{}", path.display()),
                path: path.to_path_buf(),
                format,
                sacd_area: None,
                sacd_track_index: None,
                is_dst_compressed: false,
                channels: info_pcm.channels,
                sample_rate: info_pcm.sample_rate,
                bits_per_sample: info_pcm.bits_per_sample,
                duration_ms: info_pcm.duration_ms,
                file_size_bytes,
                format_badge: badge,
                metadata,
                detected_leading_silence_ms: None,
                detected_trailing_end_ms: None,
            }])
        }
    }
}

/// Calcula la ruta de salida limpia para una pista según su configuración y metadatos.
pub fn resolve_output_path(
    source: &TrackSourceInfo,
    metadata: &TrackMetadata,
    config: &ConversionConfig,
) -> MoonResult<PathBuf> {
    let base_dir = match &config.output_dir {
        Some(dir) => dir.clone(),
        None => source
            .path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf(),
    };

    let target_dir = if config.create_album_subfolder && source.format == AudioFormat::SacdIso {
        let album_folder = if !metadata.album.trim().is_empty() {
            sanitize_filename(metadata.album.trim())
        } else {
            source
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(sanitize_filename)
                .unwrap_or_else(|| "SACD".to_string())
        };
        let suffix = match source.sacd_area {
            Some(SacdAreaKind::Multichannel) => format!("{album_folder} (Multicanal)"),
            _ => album_folder,
        };
        base_dir.join(suffix)
    } else {
        base_dir
    };

    std::fs::create_dir_all(&target_dir)?;

    let ext = match config.output_format {
        OutputFormat::Dsf => "dsf",
        OutputFormat::Dff => "dff",
        OutputFormat::Wav => "wav",
    };

    let file_stem = if source.format == AudioFormat::SacdIso {
        let num = metadata
            .track_number
            .or(source.sacd_track_index.map(|i| i as u32))
            .unwrap_or(1);
        let title = if !metadata.title.trim().is_empty() {
            sanitize_filename(metadata.title.trim())
        } else {
            format!("Pista {num:02}")
        };
        format!("{num:02} - {title}")
    } else if !metadata.title.trim().is_empty() && source.path.file_stem().is_none() {
        sanitize_filename(metadata.title.trim())
    } else {
        source
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(sanitize_filename)
            .unwrap_or_else(|| "output".to_string())
    };

    let mut candidate = target_dir.join(format!("{file_stem}.{ext}"));
    // Evitar sobrescribir accidentalmente el archivo fuente original
    if candidate == source.path {
        candidate = target_dir.join(format!("{file_stem}_moon.{ext}"));
    }
    Ok(candidate)
}

/// Ejecuta la conversión completa de una pista (DFF->DSF, DSF->DFF, SACD ISO->DSD, PCM->DSD, o ->WAV),
/// aplicando recorte de silencios (automático o manual) e incrustando los metadatos editados.
/// Nunca reemplaza un archivo: si el nombre está ocupado escribe `nombre (2).ext`. Si falla o se
/// cancela, no deja el archivo a medias.
pub fn convert_track<F>(
    source: &TrackSourceInfo,
    metadata: &TrackMetadata,
    trim: &TrimConfig,
    config: &ConversionConfig,
    cancel: &AtomicBool,
    on_progress: F,
) -> MoonResult<PathBuf>
where
    F: FnMut(ProgressEvent),
{
    if cancel.load(Ordering::Relaxed) {
        return Err(MoonError::Cancelled);
    }
    let output_path = claim_output_path(&resolve_output_path(source, metadata, config)?)?;
    let result = convert_track_to(
        source,
        &output_path,
        metadata,
        trim,
        config,
        cancel,
        on_progress,
    );
    if result.is_err() {
        let _ = std::fs::remove_file(&output_path);
    }
    result.map(|()| output_path)
}

/// Reserva la ruta, o la primera libre con ` (2)`, ` (3)`…, creando el archivo vacío. Crearlo es
/// atómico: dos pistas del mismo lote, que van en paralelo, no pueden quedarse con el mismo nombre.
fn claim_output_path(wanted: &Path) -> MoonResult<PathBuf> {
    let stem = wanted.file_stem().unwrap_or_default().to_string_lossy();
    let ext = wanted.extension().unwrap_or_default().to_string_lossy();
    let mut path = wanted.to_path_buf();
    let mut n = 1u32;
    loop {
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                n += 1;
                path = wanted.with_file_name(format!("{stem} ({n}).{ext}"));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn convert_track_to<F>(
    source: &TrackSourceInfo,
    output_path: &Path,
    metadata: &TrackMetadata,
    trim: &TrimConfig,
    config: &ConversionConfig,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> MoonResult<()>
where
    F: FnMut(ProgressEvent),
{
    let emit = |cb: &mut F, stage: &str, progress: f64, done: bool, out: Option<PathBuf>| {
        cb(ProgressEvent {
            track_id: source.id.clone(),
            stage: stage.to_string(),
            progress: progress.clamp(0.0, 1.0),
            done,
            output_path: out,
            error: None,
        });
    };

    // Resolver puntos de recorte (inicio y fin en ms)
    let (trim_start_ms, trim_end_ms) = resolve_trim_bounds(source, trim)?;

    let target_dsd_hz = config
        .dsd_rate
        .sample_rate_hz()
        .unwrap_or(if source.format.is_dsd() {
            source.sample_rate
        } else {
            2_822_400 // DSD64 por defecto si se convierte PCM con `Direct`
        });

    let same_dsd_rate = source.format.is_dsd() && target_dsd_hz == source.sample_rate;

    match (source.format, config.output_format) {
        // 1. Camino ultra-rápido y 100% lossless: DFF -> DSF / DFF (misma frecuencia DSD)
        (AudioFormat::Dff, OutputFormat::Dsf | OutputFormat::Dff) if same_dsd_rate => {
            emit(&mut on_progress, "Convirtiendo DFF sin pérdida…", 0.05, false, None);
            convert_dff_lossless(
                source,
                output_path,
                metadata,
                config.output_format,
                trim_start_ms,
                trim_end_ms,
                cancel,
                |p| emit(&mut on_progress, "Convirtiendo DFF sin pérdida…", p, false, None),
            )?;
        }

        // 2. Camino ultra-rápido y 100% lossless: DSF -> DSF / DFF (misma frecuencia DSD)
        (AudioFormat::Dsf, OutputFormat::Dsf | OutputFormat::Dff) if same_dsd_rate => {
            emit(&mut on_progress, "Procesando DSF sin pérdida…", 0.05, false, None);
            convert_dsf_lossless(
                source,
                output_path,
                metadata,
                config.output_format,
                trim_start_ms,
                trim_end_ms,
                cancel,
                |p| emit(&mut on_progress, "Procesando DSF sin pérdida…", p, false, None),
            )?;
        }

        // 3. Camino nativo ultra-rápido: SACD ISO -> DSF / DFF (misma frecuencia DSD64)
        (AudioFormat::SacdIso, OutputFormat::Dsf | OutputFormat::Dff) if same_dsd_rate => {
            emit(&mut on_progress, "Extrayendo pista SACD ISO…", 0.05, false, None);
            extract_sacd_lossless(
                source,
                output_path,
                metadata,
                config.output_format,
                trim_start_ms,
                trim_end_ms,
                cancel,
                |p| emit(&mut on_progress, "Extrayendo pista SACD ISO…", p, false, None),
            )?;
        }

        // 4. Fuente DSD con cambio de frecuencia DSD o salida WAV -> decimar a PCM 64 bits y re-modular/escribir
        (AudioFormat::Dsf | AudioFormat::Dff | AudioFormat::SacdIso, out_fmt) => {
            emit(&mut on_progress, "Leyendo flujo DSD…", 0.1, false, None);
            let (planar_dsd, dsd_sr) =
                load_dsd_trimmed_planar_msb(source, trim_start_ms, trim_end_ms, cancel)?;
            if cancel.load(Ordering::Relaxed) {
                return Err(MoonError::Cancelled);
            }
            let intermediate_pcm_rate = match out_fmt {
                OutputFormat::Wav => config.pcm_sample_rate,
                _ => 176_400,
            };
            emit(&mut on_progress, "Decimando DSD en 64 bits…", 0.4, false, None);
            let pcm_gain = 6.0;
            let pcm = dsd_planar_msb_to_pcm(&planar_dsd, dsd_sr, intermediate_pcm_rate, pcm_gain);

            if out_fmt == OutputFormat::Wav {
                emit(&mut on_progress, "Escribiendo WAV…", 0.85, false, None);
                write_wav_file(output_path, &pcm, intermediate_pcm_rate, config.pcm_bit_depth)?;
            } else {
                emit(&mut on_progress, "Modulando Sigma-Delta DSD…", 0.65, false, None);
                let out_dsd = pcm_to_dsd_planar_msb(
                    &pcm,
                    intermediate_pcm_rate,
                    target_dsd_hz,
                    config.filter_phase,
                    config.modulator,
                    config.gain_db,
                    config.dc_blocker,
                )?;
                emit(&mut on_progress, "Escribiendo archivo DSD…", 0.9, false, None);
                write_dsd_output(output_path, out_fmt, &out_dsd, target_dsd_hz, metadata)?;
            }
        }

        // 5. Fuente PCM (WAV, FLAC, AIFF, ALAC, MP3, OGG) -> DSD (DSF/DFF) o WAV
        (_, out_fmt) => {
            emit(&mut on_progress, "Decodificando audio PCM…", 0.1, false, None);
            let mut decoded = decode_pcm_all(&source.path)?;
            if cancel.load(Ordering::Relaxed) {
                return Err(MoonError::Cancelled);
            }

            // Aplicar recorte exacto sobre muestras PCM (incluye detección automática exacta sobre el PCM real)
            let (s_ms, e_ms) = if trim.enabled && trim.mode == TrimMode::Auto {
                let det = detect_silence_pcm(
                    &decoded.samples,
                    decoded.sample_rate,
                    trim.threshold_db,
                    trim.pre_roll_ms,
                );
                (
                    det.start_ms,
                    if trim.trim_end { Some(det.end_ms) } else { None },
                )
            } else {
                (trim_start_ms, trim_end_ms)
            };

            apply_pcm_trim(&mut decoded.samples, decoded.sample_rate, s_ms, e_ms, trim.fade_in_ms);

            if out_fmt == OutputFormat::Wav {
                emit(&mut on_progress, "Escribiendo WAV…", 0.75, false, None);
                let pcm_out = if config.pcm_sample_rate != decoded.sample_rate {
                    decoded
                        .samples
                        .iter()
                        .map(|ch| {
                            crate::dsp::resampler::resample_sinc_kaiser(
                                ch,
                                decoded.sample_rate,
                                config.pcm_sample_rate,
                                config.filter_phase,
                            )
                        })
                        .collect()
                } else {
                    decoded.samples
                };
                write_wav_file(output_path, &pcm_out, config.pcm_sample_rate, config.pcm_bit_depth)?;
            } else {
                emit(
                    &mut on_progress,
                    &format!(
                        "Sobremuestreando y modulando a {}…",
                        DsdRate::label_for_hz(target_dsd_hz)
                    ),
                    0.35,
                    false,
                    None,
                );
                let dsd_planar = pcm_to_dsd_planar_msb(
                    &decoded.samples,
                    decoded.sample_rate,
                    target_dsd_hz,
                    config.filter_phase,
                    config.modulator,
                    config.gain_db,
                    config.dc_blocker,
                )?;
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                emit(&mut on_progress, "Escribiendo contenedor DSD y metadatos…", 0.88, false, None);
                write_dsd_output(output_path, out_fmt, &dsd_planar, target_dsd_hz, metadata)?;
            }
        }
    }

    emit(&mut on_progress, "Completado", 1.0, true, Some(output_path.to_path_buf()));
    Ok(())
}

fn resolve_trim_bounds(
    source: &TrackSourceInfo,
    trim: &TrimConfig,
) -> MoonResult<(f64, Option<f64>)> {
    if !trim.enabled {
        return Ok((0.0, None));
    }
    match trim.mode {
        TrimMode::Manual => Ok((trim.start_ms.max(0.0), trim.end_ms)),
        TrimMode::Auto => {
            if !source.format.is_dsd() {
                // Para PCM se calcula de forma exacta sobre las muestras completas decodificadas
                return Ok((0.0, None));
            }
            // Analizar los primeros 20 s para encontrar el inicio real de la música con precisión
            let scan_end = 20_000.0_f64.min(source.duration_ms.max(100.0));
            let wf_start = analyze_track_waveform(
                source,
                0.0,
                Some(scan_end),
                400,
                trim.threshold_db,
                trim.pre_roll_ms,
            )?;
            let end_ms = if trim.trim_end {
                let tail_start = (source.duration_ms - 20_000.0).max(0.0);
                let wf_end = analyze_track_waveform(
                    source,
                    tail_start,
                    Some(source.duration_ms),
                    400,
                    trim.threshold_db,
                    trim.pre_roll_ms,
                )?;
                Some(wf_end.auto_end_ms)
            } else {
                None
            };
            Ok((wf_start.auto_start_ms, end_ms))
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn convert_dff_lossless<F>(
    source: &TrackSourceInfo,
    output_path: &Path,
    metadata: &TrackMetadata,
    out_fmt: OutputFormat,
    trim_start_ms: f64,
    trim_end_ms: Option<f64>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> MoonResult<()>
where
    F: FnMut(f64),
{
    let mut reader = DffReader::open(&source.path)?;
    let sr = reader.header.sample_rate;
    let ch = reader.header.channels;
    let total_bytes = reader.header.bytes_per_channel();

    let start_byte = ms_to_dsd_byte_offset(trim_start_ms, sr).min(total_bytes);
    let end_byte = trim_end_ms
        .map(|ms| ms_to_dsd_byte_offset(ms, sr).min(total_bytes))
        .unwrap_or(total_bytes)
        .max(start_byte);

    let span = end_byte.saturating_sub(start_byte).max(1);
    let chunk_per_ch = 256 * 1024usize;
    let mut pos = start_byte;

    match out_fmt {
        OutputFormat::Dsf => {
            let mut writer = DsfWriter::create(output_path, ch, sr)?;
            while pos < end_byte {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let take = ((end_byte - pos) as usize).min(chunk_per_ch);
                let interleaved = reader.read_interleaved_msb(pos, take)?;
                if interleaved.is_empty() {
                    break;
                }
                writer.write_interleaved_msb(&interleaved)?;
                pos += (interleaved.len() / ch as usize) as u64;
                on_progress(0.05 + 0.90 * ((pos - start_byte) as f64 / span as f64));
            }
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Dff => {
            let mut writer = DffWriter::create(output_path, ch, sr)?;
            while pos < end_byte {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let take = ((end_byte - pos) as usize).min(chunk_per_ch);
                let interleaved = reader.read_interleaved_msb(pos, take)?;
                if interleaved.is_empty() {
                    break;
                }
                writer.write_interleaved_msb(&interleaved)?;
                pos += (interleaved.len() / ch as usize) as u64;
                on_progress(0.05 + 0.90 * ((pos - start_byte) as f64 / span as f64));
            }
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Wav => unreachable!(),
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn convert_dsf_lossless<F>(
    source: &TrackSourceInfo,
    output_path: &Path,
    metadata: &TrackMetadata,
    out_fmt: OutputFormat,
    trim_start_ms: f64,
    trim_end_ms: Option<f64>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> MoonResult<()>
where
    F: FnMut(f64),
{
    let mut reader = DsfReader::open(&source.path)?;
    let sr = reader.header.sample_rate;
    let ch = reader.header.channels;
    let total_bytes = reader.header.bytes_per_channel();

    let start_byte = ms_to_dsd_byte_offset(trim_start_ms, sr).min(total_bytes);
    let end_byte = trim_end_ms
        .map(|ms| ms_to_dsd_byte_offset(ms, sr).min(total_bytes))
        .unwrap_or(total_bytes)
        .max(start_byte);

    let span = end_byte.saturating_sub(start_byte).max(1);
    let chunk_per_ch = 256 * 1024usize;
    let mut pos = start_byte;

    match out_fmt {
        OutputFormat::Dsf => {
            let mut writer = DsfWriter::create(output_path, ch, sr)?;
            while pos < end_byte {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let take = ((end_byte - pos) as usize).min(chunk_per_ch);
                let planar = reader.read_planar_msb(pos, take)?;
                let got = planar[0].len();
                if got == 0 {
                    break;
                }
                let refs: Vec<&[u8]> = planar.iter().map(|v| v.as_slice()).collect();
                writer.write_planar_msb(&refs)?;
                pos += got as u64;
                on_progress(0.05 + 0.90 * ((pos - start_byte) as f64 / span as f64));
            }
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Dff => {
            let mut writer = DffWriter::create(output_path, ch, sr)?;
            while pos < end_byte {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let take = ((end_byte - pos) as usize).min(chunk_per_ch);
                let planar = reader.read_planar_msb(pos, take)?;
                let got = planar[0].len();
                if got == 0 {
                    break;
                }
                let refs: Vec<&[u8]> = planar.iter().map(|v| v.as_slice()).collect();
                writer.write_planar_msb(&refs)?;
                pos += got as u64;
                on_progress(0.05 + 0.90 * ((pos - start_byte) as f64 / span as f64));
            }
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Wav => unreachable!(),
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn extract_sacd_lossless<F>(
    source: &TrackSourceInfo,
    output_path: &Path,
    metadata: &TrackMetadata,
    out_fmt: OutputFormat,
    trim_start_ms: f64,
    trim_end_ms: Option<f64>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> MoonResult<()>
where
    F: FnMut(f64),
{
    let mut iso = SacdIsoReader::open(&source.path)?;
    let area = source.sacd_area.unwrap_or(SacdAreaKind::Stereo);
    let track_num = source.sacd_track_index.unwrap_or(1);
    let track = iso.find_track(area, track_num)?;
    let ch = track.channels as usize;
    let sr = track.sample_rate;

    let start_byte = ms_to_dsd_byte_offset(trim_start_ms, sr);
    let end_byte = trim_end_ms.map(|ms| ms_to_dsd_byte_offset(ms, sr));
    let mut cursor_per_ch = 0u64;

    match out_fmt {
        OutputFormat::Dsf => {
            let mut writer = DsfWriter::create(output_path, track.channels, sr)?;
            iso.stream_track_dsd_msb(&track, |interleaved, prog| {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let frames = interleaved.len() / ch;
                let chunk_start = cursor_per_ch;
                let chunk_end = cursor_per_ch + frames as u64;
                cursor_per_ch = chunk_end;

                if chunk_end <= start_byte {
                    on_progress(0.05 + 0.90 * prog);
                    return Ok(());
                }
                let eff_end = end_byte.unwrap_or(u64::MAX);
                if chunk_start >= eff_end {
                    return Ok(());
                }
                let lo = (start_byte.max(chunk_start) - chunk_start) as usize;
                let hi = (eff_end.min(chunk_end) - chunk_start) as usize;
                if hi > lo {
                    writer.write_interleaved_msb(&interleaved[lo * ch..hi * ch])?;
                }
                on_progress(0.05 + 0.90 * prog);
                Ok(())
            })?;
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Dff => {
            let mut writer = DffWriter::create(output_path, track.channels, sr)?;
            iso.stream_track_dsd_msb(&track, |interleaved, prog| {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let frames = interleaved.len() / ch;
                let chunk_start = cursor_per_ch;
                let chunk_end = cursor_per_ch + frames as u64;
                cursor_per_ch = chunk_end;

                if chunk_end <= start_byte {
                    on_progress(0.05 + 0.90 * prog);
                    return Ok(());
                }
                let eff_end = end_byte.unwrap_or(u64::MAX);
                if chunk_start >= eff_end {
                    return Ok(());
                }
                let lo = (start_byte.max(chunk_start) - chunk_start) as usize;
                let hi = (eff_end.min(chunk_end) - chunk_start) as usize;
                if hi > lo {
                    writer.write_interleaved_msb(&interleaved[lo * ch..hi * ch])?;
                }
                on_progress(0.05 + 0.90 * prog);
                Ok(())
            })?;
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Wav => unreachable!(),
    }

    Ok(())
}

fn load_dsd_trimmed_planar_msb(
    source: &TrackSourceInfo,
    trim_start_ms: f64,
    trim_end_ms: Option<f64>,
    cancel: &AtomicBool,
) -> MoonResult<(Vec<Vec<u8>>, u32)> {
    match source.format {
        AudioFormat::Dsf => {
            let mut reader = DsfReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let total = reader.header.bytes_per_channel();
            let s = ms_to_dsd_byte_offset(trim_start_ms, sr).min(total);
            let e = trim_end_ms
                .map(|ms| ms_to_dsd_byte_offset(ms, sr).min(total))
                .unwrap_or(total)
                .max(s);
            let planar = reader.read_planar_msb(s, (e - s) as usize)?;
            Ok((planar, sr))
        }
        AudioFormat::Dff => {
            let mut reader = DffReader::open(&source.path)?;
            let sr = reader.header.sample_rate;
            let total = reader.header.bytes_per_channel();
            let s = ms_to_dsd_byte_offset(trim_start_ms, sr).min(total);
            let e = trim_end_ms
                .map(|ms| ms_to_dsd_byte_offset(ms, sr).min(total))
                .unwrap_or(total)
                .max(s);
            let planar = reader.read_planar_msb(s, (e - s) as usize)?;
            Ok((planar, sr))
        }
        AudioFormat::SacdIso => {
            let mut iso = SacdIsoReader::open(&source.path)?;
            let area = source.sacd_area.unwrap_or(SacdAreaKind::Stereo);
            let track_num = source.sacd_track_index.unwrap_or(1);
            let track = iso.find_track(area, track_num)?;
            let ch = track.channels as usize;
            let sr = track.sample_rate;
            let s = ms_to_dsd_byte_offset(trim_start_ms, sr);
            let e = trim_end_ms.map(|ms| ms_to_dsd_byte_offset(ms, sr));
            let mut planar = vec![Vec::<u8>::new(); ch];
            let mut cursor = 0u64;
            iso.stream_track_dsd_msb(&track, |interleaved, _| {
                if cancel.load(Ordering::Relaxed) {
                    return Err(MoonError::Cancelled);
                }
                let frames = interleaved.len() / ch;
                let c_start = cursor;
                let c_end = cursor + frames as u64;
                cursor = c_end;
                let eff_e = e.unwrap_or(u64::MAX);
                if c_end <= s || c_start >= eff_e {
                    return Ok(());
                }
                let lo = (s.max(c_start) - c_start) as usize;
                let hi = (eff_e.min(c_end) - c_start) as usize;
                for i in lo..hi {
                    let base = i * ch;
                    for c in 0..ch {
                        planar[c].push(interleaved[base + c]);
                    }
                }
                Ok(())
            })?;
            Ok((planar, sr))
        }
        _ => Err(MoonError::InvalidParam("No es una fuente DSD".into())),
    }
}

fn write_dsd_output(
    path: &Path,
    out_fmt: OutputFormat,
    planar_msb: &[Vec<u8>],
    sample_rate: u32,
    metadata: &TrackMetadata,
) -> MoonResult<()> {
    let ch = planar_msb.len() as u16;
    let refs: Vec<&[u8]> = planar_msb.iter().map(|v| v.as_slice()).collect();
    match out_fmt {
        OutputFormat::Dsf => {
            let mut writer = DsfWriter::create(path, ch, sample_rate)?;
            writer.write_planar_msb(&refs)?;
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Dff => {
            let mut writer = DffWriter::create(path, ch, sample_rate)?;
            writer.write_planar_msb(&refs)?;
            writer.finish(Some(metadata))?;
        }
        OutputFormat::Wav => unreachable!(),
    }
    Ok(())
}

fn apply_pcm_trim(
    samples: &mut [Vec<f64>],
    sample_rate: u32,
    start_ms: f64,
    end_ms: Option<f64>,
    fade_in_ms: f64,
) {
    let total = samples.first().map(|c| c.len()).unwrap_or(0);
    if total == 0 || sample_rate == 0 {
        return;
    }
    let start_f = ((start_ms / 1000.0) * sample_rate as f64)
        .round()
        .max(0.0) as usize;
    let start_f = start_f.min(total);
    let end_f = end_ms
        .map(|ms| (((ms / 1000.0) * sample_rate as f64).round().max(0.0) as usize).min(total))
        .unwrap_or(total)
        .max(start_f);

    if start_f > 0 || end_f < total {
        for ch in samples.iter_mut() {
            *ch = ch[start_f..end_f].to_vec();
        }
    }

    // Aplicar micro fade-in (curva coseno suave) cuando se recortó el inicio para evitar clics audibles
    if start_f > 0 && fade_in_ms > 0.0 {
        let fade_frames = ((fade_in_ms / 1000.0) * sample_rate as f64).round() as usize;
        for ch in samples.iter_mut() {
            let n = fade_frames.min(ch.len());
            for (i, sample) in ch.iter_mut().take(n).enumerate() {
                let t = i as f64 / n.max(1) as f64;
                let env = 0.5 * (1.0 - (std::f64::consts::PI * t).cos());
                *sample *= env;
            }
        }
    }
}

/// Limpia caracteres prohibidos en nombres de archivo de Windows/macOS/Linux.
pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        "track".to_string()
    } else {
        trimmed.to_string()
    }
}

use moon_core::{
    ConversionConfig, CoverArt, ProgressEvent, TrackMetadata, TrackSourceInfo, TrimConfig,
    WaveformData, analyze_track_waveform, convert_track, generate_audio_preview_base64,
    inspect_path, load_cover_from_path, update_dsf_metadata_in_place,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, State};

/// Estado compartido para cancelación segura de conversiones en curso.
struct ConverterState {
    cancel_flag: Arc<AtomicBool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConversionJob {
    pub source: TrackSourceInfo,
    pub metadata: TrackMetadata,
    pub trim: TrimConfig,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConversionOutcome {
    pub track_id: String,
    pub output_path: Option<PathBuf>,
    pub error: Option<String>,
}

#[tauri::command]
async fn inspect_files(paths: Vec<String>) -> Result<Vec<TrackSourceInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut results = Vec::new();
        for p in paths {
            let path = PathBuf::from(&p);
            match inspect_path(&path) {
                Ok(mut tracks) => results.append(&mut tracks),
                Err(e) => {
                    return Err(format!("Error al leer {}: {e}", path.display()));
                }
            }
        }
        Ok(results)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn analyze_waveform(
    source: TrackSourceInfo,
    window_start_ms: f64,
    window_end_ms: Option<f64>,
    bins: usize,
    threshold_db: f64,
    pre_roll_ms: f64,
) -> Result<WaveformData, String> {
    tauri::async_runtime::spawn_blocking(move || {
        analyze_track_waveform(
            &source,
            window_start_ms,
            window_end_ms,
            bins,
            threshold_db,
            pre_roll_ms,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn preview_audio(
    source: TrackSourceInfo,
    start_ms: f64,
    duration_ms: f64,
) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        generate_audio_preview_base64(&source, start_ms, duration_ms).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn load_cover_image(path: String) -> Result<CoverArt, String> {
    tauri::async_runtime::spawn_blocking(move || {
        load_cover_from_path(&PathBuf::from(path)).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn save_dsf_metadata(path: String, metadata: TrackMetadata) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        update_dsf_metadata_in_place(&PathBuf::from(path), &metadata).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_conversion(state: State<'_, ConverterState>) {
    state.cancel_flag.store(true, Ordering::Relaxed);
}

#[tauri::command]
async fn start_batch_conversion(
    app: AppHandle,
    state: State<'_, ConverterState>,
    jobs: Vec<ConversionJob>,
    config: ConversionConfig,
) -> Result<Vec<ConversionOutcome>, String> {
    let cancel = Arc::clone(&state.cancel_flag);
    cancel.store(false, Ordering::Relaxed);

    tauri::async_runtime::spawn_blocking(move || {
        // Procesamos en paralelo con rayon para aprovechar todos los núcleos en lotes grandes;
        // si hay pistas del mismo SACD ISO, cada hilo abre su propio File descriptor de solo lectura.
        let outcomes: Vec<ConversionOutcome> = jobs
            .into_par_iter()
            .map(|job| {
                let track_id = job.source.id.clone();
                let app_handle = app.clone();
                let res = convert_track(
                    &job.source,
                    &job.metadata,
                    &job.trim,
                    &config,
                    &cancel,
                    |ev| {
                        let _ = app_handle.emit("conversion-progress", ev);
                    },
                );

                match res {
                    Ok(out_path) => ConversionOutcome {
                        track_id,
                        output_path: Some(out_path),
                        error: None,
                    },
                    Err(e) => {
                        let err_msg = e.to_string();
                        let _ = app.emit(
                            "conversion-progress",
                            ProgressEvent {
                                track_id: track_id.clone(),
                                stage: "Error".to_string(),
                                progress: 0.0,
                                done: true,
                                output_path: None,
                                error: Some(err_msg.clone()),
                            },
                        );
                        ConversionOutcome {
                            track_id,
                            output_path: None,
                            error: Some(err_msg),
                        }
                    }
                }
            })
            .collect();

        Ok(outcomes)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(ConverterState {
            cancel_flag: Arc::new(AtomicBool::new(false)),
        })
        .invoke_handler(tauri::generate_handler![
            inspect_files,
            analyze_waveform,
            preview_audio,
            load_cover_image,
            save_dsf_metadata,
            start_batch_conversion,
            cancel_conversion,
        ])
        .run(tauri::generate_context!())
        .expect("Error al iniciar Moon Converter");
}

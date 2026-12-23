use moon_core::{
    ConversionConfig, CoverArt, ProgressEvent, TrackMetadata, TrackSourceInfo, TrimConfig,
    WaveformData, analyze_track_waveform, convert_track, generate_audio_preview_base64,
    inspect_path, load_cover_from_path, update_dsf_metadata_in_place,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

/// Estado compartido para cancelación segura de conversiones en curso.
struct ConverterState {
    cancel_flag: Arc<AtomicBool>,
}

/// Archivos recibidos al abrir el programa (p. ej. desde Moon Player) que la interfaz aún no recogió.
struct OpenedFiles(Mutex<Vec<String>>);

/// Los archivos que hay entre los argumentos; `args` empieza por el propio programa.
/// Las rutas relativas parten de la carpeta desde la que se lanzó (`cwd`).
fn files_in_args(args: impl IntoIterator<Item = String>, cwd: &Path) -> Vec<String> {
    args.into_iter()
        .skip(1)
        .map(|arg| cwd.join(arg))
        .filter(|path| path.is_file())
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// Entrega una sola vez los archivos recibidos al abrir el programa.
#[tauri::command]
fn take_opened_files(opened: State<'_, OpenedFiles>) -> Vec<String> {
    std::mem::take(&mut *opened.0.lock().unwrap_or_else(|e| e.into_inner()))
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
    // `args_os`: un argumento que no sea Unicode no debe impedir que el programa abra.
    let args = std::env::args_os().map(|a| a.to_string_lossy().into_owned());
    let opened = files_in_args(args, &std::env::current_dir().unwrap_or_default());

    tauri::Builder::default()
        // Va primero: si ya hay una ventana abierta, le pasa los archivos y no abre otra.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            let files = files_in_args(args, Path::new(&cwd));
            if let Ok(mut pending) = app.state::<OpenedFiles>().0.lock() {
                pending.extend(files);
            }
            let _ = app.emit("files-opened", ());
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(ConverterState {
            cancel_flag: Arc::new(AtomicBool::new(false)),
        })
        .manage(OpenedFiles(Mutex::new(opened)))
        .invoke_handler(tauri::generate_handler![
            take_opened_files,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_files_are_taken_from_the_arguments() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let absolute = dir.join("tauri.conf.json").to_string_lossy().into_owned();
        let args = [
            "moon-converter",
            "Cargo.toml",
            "--opcion",
            "no-existe.dsf",
            "src",
            &absolute,
        ];
        assert_eq!(
            files_in_args(args.map(String::from), dir),
            [
                dir.join("Cargo.toml").to_string_lossy().into_owned(),
                absolute
            ]
        );
    }
}

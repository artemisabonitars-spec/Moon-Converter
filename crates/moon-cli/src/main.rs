use clap::{Parser, Subcommand, ValueEnum};
use moon_core::{
    ConversionConfig, DsdRate, FilterPhase, ModulatorType, OutputFormat, TrimConfig, TrimMode,
    analyze_track_waveform, convert_track, inspect_path,
};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[derive(Parser)]
#[command(
    name = "moon-converter",
    version,
    about = "Moon Converter — Convertidor de audio de alta fidelidad (DFF, DSF, PCM a DSD y SACD ISO)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Inspecciona archivos de audio o imágenes SACD ISO y muestra pistas, formato y metadatos.
    Inspect {
        /// Ruta al archivo (.dsf, .dff, .iso, .wav, .flac, .aiff, etc.)
        input: PathBuf,
    },
    /// Convierte un archivo o extrae un SACD ISO a DSF, DFF o WAV.
    Convert {
        /// Archivo de entrada
        input: PathBuf,
        /// Carpeta de salida (opcional; por defecto junto al original)
        #[arg(short, long)]
        output_dir: Option<PathBuf>,
        /// Formato de salida
        #[arg(short, long, value_enum, default_value = "dsf")]
        format: CliOutputFormat,
        /// Frecuencia DSD objetivo
        #[arg(short = 'r', long, value_enum, default_value = "direct")]
        dsd_rate: CliDsdRate,
        /// Fase del filtro de sobremuestreo (linear | minimum)
        #[arg(long, value_enum, default_value = "linear")]
        phase: CliFilterPhase,
        /// Modulador Sigma-Delta (clans5 | crfb7 | fast3)
        #[arg(long, value_enum, default_value = "clans5")]
        modulator: CliModulator,
        /// Nivel 0 dB SACD en dB (estándar: -6.0)
        #[arg(long, default_value_t = -6.0)]
        gain_db: f64,
        /// Recortar silencio inicial automáticamente
        #[arg(long)]
        trim_silence: bool,
        /// Umbral de silencio en dBFS (ej. -60)
        #[arg(long, default_value_t = -60.0)]
        threshold_db: f64,
        /// Recorte manual de inicio en milisegundos
        #[arg(long)]
        start_ms: Option<f64>,
    },
    /// Detecta automáticamente el silencio inicial de un archivo.
    DetectSilence {
        input: PathBuf,
        #[arg(long, default_value_t = -60.0)]
        threshold_db: f64,
        #[arg(long, default_value_t = 40.0)]
        pre_roll_ms: f64,
    },
}

#[derive(Clone, ValueEnum)]
enum CliOutputFormat {
    Dsf,
    Dff,
    Wav,
}

#[derive(Clone, ValueEnum)]
enum CliDsdRate {
    Direct,
    Dsd64,
    Dsd128,
    Dsd256,
    Dsd512,
}

#[derive(Clone, ValueEnum)]
enum CliFilterPhase {
    Linear,
    Minimum,
}

#[derive(Clone, ValueEnum)]
enum CliModulator {
    Clans5,
    Crfb7,
    Fast3,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    match cli.command {
        Commands::Inspect { input } => {
            let tracks = inspect_path(&input)?;
            println!("{}", serde_json::to_string_pretty(&tracks)?);
        }
        Commands::DetectSilence {
            input,
            threshold_db,
            pre_roll_ms,
        } => {
            let tracks = inspect_path(&input)?;
            for tr in tracks {
                let wf = analyze_track_waveform(
                    &tr,
                    0.0,
                    Some(20_000.0_f64.min(tr.duration_ms)),
                    400,
                    threshold_db,
                    pre_roll_ms,
                )?;
                println!(
                    "{} -> silencio inicial detectado: {:.1} ms (umbral {:.1} dBFS)",
                    tr.metadata.title, wf.auto_start_ms, threshold_db
                );
            }
        }
        Commands::Convert {
            input,
            output_dir,
            format,
            dsd_rate,
            phase,
            modulator,
            gain_db,
            trim_silence,
            threshold_db,
            start_ms,
        } => {
            let tracks = inspect_path(&input)?;
            let config = ConversionConfig {
                output_format: match format {
                    CliOutputFormat::Dsf => OutputFormat::Dsf,
                    CliOutputFormat::Dff => OutputFormat::Dff,
                    CliOutputFormat::Wav => OutputFormat::Wav,
                },
                dsd_rate: match dsd_rate {
                    CliDsdRate::Direct => DsdRate::Direct,
                    CliDsdRate::Dsd64 => DsdRate::Dsd64,
                    CliDsdRate::Dsd128 => DsdRate::Dsd128,
                    CliDsdRate::Dsd256 => DsdRate::Dsd256,
                    CliDsdRate::Dsd512 => DsdRate::Dsd512,
                },
                filter_phase: match phase {
                    CliFilterPhase::Linear => FilterPhase::Linear,
                    CliFilterPhase::Minimum => FilterPhase::Minimum,
                },
                modulator: match modulator {
                    CliModulator::Clans5 => ModulatorType::Clans5th,
                    CliModulator::Crfb7 => ModulatorType::Crfb7th,
                    CliModulator::Fast3 => ModulatorType::Fast3rd,
                },
                gain_db,
                output_dir,
                ..ConversionConfig::default()
            };

            let trim = if let Some(ms) = start_ms {
                TrimConfig {
                    enabled: true,
                    mode: TrimMode::Manual,
                    start_ms: ms,
                    ..TrimConfig::default()
                }
            } else if trim_silence {
                TrimConfig {
                    enabled: true,
                    mode: TrimMode::Auto,
                    threshold_db,
                    ..TrimConfig::default()
                }
            } else {
                TrimConfig::default()
            };

            let cancel = AtomicBool::new(false);
            for tr in tracks {
                println!("Procesando: {} ({})", tr.metadata.title, tr.format_badge);
                let out = convert_track(&tr, &tr.metadata, &trim, &config, &cancel, |ev| {
                    if ev.done {
                        println!(
                            "  ✓ Guardado en: {}",
                            ev.output_path
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default()
                        );
                    }
                })?;
                let _ = out;
            }
        }
    }

    Ok(())
}

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Formatos de contenedor/audio soportados como entrada o salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Dsf,
    Dff,
    SacdIso,
    Wav,
    Flac,
    Aiff,
    Alac,
    Mp3,
    Ogg,
}

impl AudioFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.to_ascii_lowercase().as_str() {
            "dsf" => Some(Self::Dsf),
            "dff" => Some(Self::Dff),
            "iso" => Some(Self::SacdIso),
            "wav" | "wave" => Some(Self::Wav),
            "flac" => Some(Self::Flac),
            "aif" | "aiff" => Some(Self::Aiff),
            "m4a" | "alac" => Some(Self::Alac),
            "mp3" => Some(Self::Mp3),
            "ogg" | "oga" => Some(Self::Ogg),
            _ => None,
        }
    }

    pub fn is_dsd(&self) -> bool {
        matches!(self, Self::Dsf | Self::Dff | Self::SacdIso)
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Self::Dsf => "dsf",
            Self::Dff => "dff",
            Self::SacdIso => "iso",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Aiff => "aiff",
            Self::Alac => "m4a",
            Self::Mp3 => "mp3",
            Self::Ogg => "ogg",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Dsf => "DSF",
            Self::Dff => "DFF",
            Self::SacdIso => "SACD ISO",
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Aiff => "AIFF",
            Self::Alac => "ALAC",
            Self::Mp3 => "MP3",
            Self::Ogg => "OGG",
        }
    }
}

/// Frecuencia de muestreo DSD objetivo (múltiplos de 44.1 kHz).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DsdRate {
    /// Mantener frecuencia original si la fuente ya es DSD (sin remuestreo, 100% lossless).
    Direct,
    /// DSD64 — 2.8224 MHz (64 × 44.1 kHz)
    Dsd64,
    /// DSD128 — 5.6448 MHz (128 × 44.1 kHz)
    Dsd128,
    /// DSD256 — 11.2896 MHz (256 × 44.1 kHz)
    Dsd256,
    /// DSD512 — 22.5792 MHz (512 × 44.1 kHz)
    Dsd512,
}

impl DsdRate {
    pub fn sample_rate_hz(&self) -> Option<u32> {
        match self {
            Self::Direct => None,
            Self::Dsd64 => Some(2_822_400),
            Self::Dsd128 => Some(5_644_800),
            Self::Dsd256 => Some(11_289_600),
            Self::Dsd512 => Some(22_579_200),
        }
    }

    pub fn from_sample_rate(hz: u32) -> Option<Self> {
        match hz {
            2_822_400 | 3_072_000 => Some(Self::Dsd64),
            5_644_800 | 6_144_000 => Some(Self::Dsd128),
            11_289_600 | 12_288_000 => Some(Self::Dsd256),
            22_579_200 | 24_576_000 => Some(Self::Dsd512),
            _ => None,
        }
    }

    pub fn label_for_hz(hz: u32) -> String {
        match hz {
            2_822_400 => "DSD64".to_string(),
            5_644_800 => "DSD128".to_string(),
            11_289_600 => "DSD256".to_string(),
            22_579_200 => "DSD512".to_string(),
            45_158_400 => "DSD1024".to_string(),
            r if r >= 1_000_000 => format!("{:.2} MHz", r as f64 / 1_000_000.0),
            r => format!("{:.1} kHz", r as f64 / 1_000.0),
        }
    }
}

/// Tipo de filtro de interpolación en 64 bits (inspirado en arquitecturas audiófilas de doble precisión).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum FilterPhase {
    /// Fase lineal (sin distorsión de fase, respuesta simétrica).
    #[default]
    Linear,
    /// Fase mínima (sin pre-ringing, respuesta rápida a transitorios).
    Minimum,
}


/// Topología del modulador Sigma-Delta (PCM -> DSD).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ModulatorType {
    /// 5.º orden CLANS/CRFB: estándar audiófilo de máxima estabilidad y SNR > 120 dB en banda audible.
    #[default]
    Clans5th,
    /// 7.º orden CRFB de alta resolución: menor piso de ruido en banda audible (ideal para DSD128/256).
    Crfb7th,
    /// 3.º orden rápido: ultra-estable y muy veloz.
    Fast3rd,
}


/// Formato de salida seleccionable por el usuario.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum OutputFormat {
    #[default]
    Dsf,
    Dff,
    Wav,
}


/// Área dentro de una imagen SACD ISO.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SacdAreaKind {
    Stereo,
    Multichannel,
}

/// Portada incrustada en metadatos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverArt {
    pub mime_type: String,
    /// Base64 sin prefijo `data:` para transferencia ligera por IPC.
    pub data_base64: String,
}

/// Metadatos editables de una pista (compatibles con ID3v2.3/v2.4 para DSF y etiquetas estándar).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub year: Option<i32>,
    pub genre: String,
    pub composer: String,
    pub comment: String,
    pub cover: Option<CoverArt>,
}

/// Configuración de recorte de silencios (automático o manual).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrimConfig {
    /// Recorte activo.
    pub enabled: bool,
    /// Modo de recorte: automático o manual por puntos exactos.
    pub mode: TrimMode,
    /// Umbral de silencio en dBFS para detección automática (ej. -60.0 dB).
    pub threshold_db: f64,
    /// Margen de seguridad (pre-roll) antes del inicio real de la música en milisegundos (evita cortar transitorios).
    pub pre_roll_ms: f64,
    /// También detectar y recortar silencio final en modo automático.
    pub trim_end: bool,
    /// Punto de inicio manual o confirmado en milisegundos.
    pub start_ms: f64,
    /// Punto de fin manual en milisegundos (None = hasta el final de la pista).
    pub end_ms: Option<f64>,
    /// Micro fade-in en ms para salidas PCM (evita clics).
    pub fade_in_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TrimMode {
    Auto,
    Manual,
}

impl Default for TrimConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            mode: TrimMode::Auto,
            threshold_db: -60.0,
            pre_roll_ms: 40.0,
            trim_end: false,
            start_ms: 0.0,
            end_ms: None,
            fade_in_ms: 5.0,
        }
    }
}

/// Parámetros completos de conversión DSP y salida.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionConfig {
    pub output_format: OutputFormat,
    pub dsd_rate: DsdRate,
    pub filter_phase: FilterPhase,
    pub modulator: ModulatorType,
    /// Ganancia / nivel 0 dB SACD en dB (estándar SACD = -6.0 dB para 50% de índice de modulación).
    pub gain_db: f64,
    /// Filtro paso-alto suave (DC blocker) antes de la modulación SDM.
    pub dc_blocker: bool,
    /// Frecuencia PCM objetivo si `output_format == OutputFormat::Wav` (ej. 88200, 176400, 44100, 96000).
    pub pcm_sample_rate: u32,
    /// Profundidad de bits PCM si `output_format == OutputFormat::Wav` (16, 24, 32).
    pub pcm_bit_depth: u16,
    /// Carpeta destino. Si es `None`, guarda junto al archivo original.
    pub output_dir: Option<PathBuf>,
    /// Crear subcarpeta con el nombre del álbum (ideal al extraer SACD ISO).
    pub create_album_subfolder: bool,
}

impl Default for ConversionConfig {
    fn default() -> Self {
        Self {
            output_format: OutputFormat::Dsf,
            dsd_rate: DsdRate::Direct,
            filter_phase: FilterPhase::Linear,
            modulator: ModulatorType::Clans5th,
            gain_db: -6.0,
            dc_blocker: true,
            pcm_sample_rate: 88_200,
            pcm_bit_depth: 24,
            output_dir: None,
            create_album_subfolder: true,
        }
    }
}

/// Información de una pista inspeccionada (archivo suelto o pista dentro de un SACD ISO).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackSourceInfo {
    /// Identificador estable para la UI.
    pub id: String,
    pub path: PathBuf,
    pub format: AudioFormat,
    /// Si proviene de un SACD ISO: área y número de pista (1-based).
    pub sacd_area: Option<SacdAreaKind>,
    pub sacd_track_index: Option<usize>,
    /// Si es DST comprimido dentro de un DFF o SACD ISO.
    pub is_dst_compressed: bool,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub duration_ms: f64,
    pub file_size_bytes: u64,
    pub format_badge: String,
    pub metadata: TrackMetadata,
    /// Silencio inicial detectado automáticamente al analizar (en ms).
    pub detected_leading_silence_ms: Option<f64>,
    /// Silencio final detectado automáticamente (inicio del silencio final en ms).
    pub detected_trailing_end_ms: Option<f64>,
}

/// Datos de forma de onda para el editor visual de recorte.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WaveformData {
    /// Duración total de la pista en ms.
    pub total_duration_ms: f64,
    /// Inicio de la ventana graficada en ms.
    pub window_start_ms: f64,
    /// Fin de la ventana graficada en ms.
    pub window_end_ms: f64,
    /// Picos normalizados [0.0..=1.0] por bin (máximo entre canales).
    pub peaks: Vec<f32>,
    /// Niveles RMS en dBFS por bin (para mostrar la línea de umbral visualmente).
    pub rms_db: Vec<f32>,
    /// Silencio inicial detectado con el umbral actual (ms).
    pub auto_start_ms: f64,
    /// Punto final detectado sin silencio final (ms).
    pub auto_end_ms: f64,
}

/// Evento de progreso emitido durante la conversión por lotes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub track_id: String,
    pub stage: String,
    /// Progreso 0.0..=1.0
    pub progress: f64,
    pub done: bool,
    pub output_path: Option<PathBuf>,
    pub error: Option<String>,
}

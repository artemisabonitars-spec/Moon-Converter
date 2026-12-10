//! **Moon Core** — Motor DSP y contenedores de audio de alta fidelidad para Moon Converter.
//!
//! Funcionalidades principales:
//! - Conversión sin pérdida **DFF ↔ DSF** (con soporte DSD crudo y DST comprimido)
//! - Conversión audiófila **PCM → DSD** (DSD64 / DSD128 / DSD256 / DSD512) en 64 bits con filtros
//!   de fase lineal o fase mínima y moduladores Sigma-Delta de 3.º, 5.º (CLANS) y 7.º orden
//! - Extracción nativa de imágenes **SACD ISO** (estéreo y multicanal, DSD y DST) a DSF/DFF
//! - Lectura y escritura de metadatos **ID3v2.3** con portada incrustada
//! - Detección automática y edición manual de silencios con análisis de forma de onda y preescucha

pub mod dsd;
pub mod dsp;
pub mod error;
pub mod metadata;
pub mod pcm;
pub mod pipeline;
pub mod sacd;
pub mod silence;
pub mod types;

pub use dsd::dsf::update_dsf_metadata_in_place;
pub use error::{MoonError, MoonResult};
pub use metadata::load_cover_from_path;
pub use pipeline::{convert_track, inspect_path, resolve_output_path};
pub use silence::{analyze_track_waveform, generate_audio_preview_base64};
pub use types::*;

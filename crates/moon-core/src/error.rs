use thiserror::Error;

/// Errores del motor de conversión de Moon Converter.
#[derive(Debug, Error)]
pub enum MoonError {
    #[error("Error de E/S: {0}")]
    Io(#[from] std::io::Error),

    #[error("Formato no soportado o archivo inválido: {0}")]
    UnsupportedFormat(String),

    #[error("Error de cabecera o estructura de archivo: {0}")]
    InvalidHeader(String),

    #[error("Error al decodificar audio PCM: {0}")]
    PcmDecode(String),

    #[error("Error al decodificar flujo DST: {0}")]
    DstDecode(String),

    #[error("Error en imagen SACD ISO: {0}")]
    SacdIso(String),

    #[error("Error de metadatos ID3v2: {0}")]
    Metadata(String),

    #[error("Parámetro inválido: {0}")]
    InvalidParam(String),

    #[error("Conversión cancelada por el usuario")]
    Cancelled,
}

pub type MoonResult<T> = Result<T, MoonError>;

pub mod dff;
pub mod dsf;
pub mod dst;

/// Byte de silencio estándar DSD (patrón binario `01101001` = equilibrio DC exacto 50/50).
pub const DSD_SILENCE_BYTE: u8 = 0x69;

/// Tamaño estándar de bloque por canal en archivos DSF (4096 bytes).
pub const DSF_BLOCK_SIZE: usize = 4096;

/// Tabla de búsqueda rápida para invertir el orden de bits (MSB-first <-> LSB-first).
/// DFF y SACD ISO almacenan DSD en orden MSB-first; Sony DSF estándar usa LSB-first (`bits_per_sample == 1`).
pub const BIT_REVERSE_LUT: [u8; 256] = {
    let mut table = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        table[i] = (i as u8).reverse_bits();
        i += 1;
    }
    table
};

/// Invierte el orden de bits en un buffer in-place usando la tabla LUT.
#[inline]
pub fn reverse_bits_in_place(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        *b = BIT_REVERSE_LUT[*b as usize];
    }
}

/// Suma de pesos DSD (+1 para bit 1, -1 para bit 0) de los 8 bits de un byte.
/// Útil para calcular envolvente/silencio ultra-rápido directamente sobre bytes DSD sin decodificación completa.
pub const BYTE_POPCOUNT_SIGNED: [i8; 256] = {
    let mut table = [0i8; 256];
    let mut i = 0usize;
    while i < 256 {
        let ones = (i as u8).count_ones() as i8;
        table[i] = ones * 2 - 8; // rango -8..=+8
        i += 1;
    }
    table
};

/// Mapea número de canales al código `channel_type` del estándar Sony DSF.
pub fn dsf_channel_type(channels: u16) -> u32 {
    match channels {
        1 => 1, // Mono
        2 => 2, // Stereo
        3 => 3, // 3 channels
        4 => 4, // Quad
        5 => 6, // 5 channels
        6 => 7, // 5.1 channels
        _ => 2,
    }
}

/// Convierte un tiempo en milisegundos a un desplazamiento en bytes DSD por canal.
/// (Cada byte DSD contiene 8 muestras de 1 bit).
#[inline]
pub fn ms_to_dsd_byte_offset(ms: f64, sample_rate: u32) -> u64 {
    if ms <= 0.0 || sample_rate == 0 {
        return 0;
    }
    let samples = (ms / 1000.0) * (sample_rate as f64);
    (samples / 8.0).round().max(0.0) as u64
}

/// Convierte un desplazamiento en bytes DSD por canal a milisegundos.
#[inline]
pub fn dsd_byte_offset_to_ms(bytes_per_channel: u64, sample_rate: u32) -> f64 {
    if sample_rate == 0 {
        return 0.0;
    }
    (bytes_per_channel as f64 * 8.0 * 1000.0) / (sample_rate as f64)
}

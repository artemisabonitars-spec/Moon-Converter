use crate::error::{MoonError, MoonResult};

/// Decodificador puro en Rust para MPEG-4 DST (Direct Stream Transfer, ISO/IEC 14496-3 Subpart 10),
/// utilizado en discos SACD ISO y archivos DSDIFF (.dff) comprimidos sin pérdida.
pub struct DstDecoder {
    channels: usize,
    bits_per_channel: usize,
    bytes_per_channel: usize,
    max_filters: usize,
    max_ptables: usize,
}

const MAX_PRED_ORDER: usize = 128;
const MAX_PTABLE_LEN: usize = 64;
const MAX_SEGMENTS: usize = 8;
const AC_BITS: u32 = 12;
const AC_HALF: u32 = 1 << (AC_BITS - 1); // 2048
const AC_FULL: u32 = 1 << AC_BITS; // 4096

/// Coeficientes de predicción diferencial estándar MPEG-4 DST para codificación Rice de filtros FIR.
const CPRED_COEF: [[i32; 3]; 3] = [
    [-8, 0, 0],
    [-16, 8, 0],
    [-24, 24, -8],
];

/// Coeficientes de predicción diferencial estándar MPEG-4 DST para tablas de probabilidad.
const PPRED_COEF: [[i32; 3]; 3] = [
    [-8, 0, 0],
    [-16, 8, 0],
    [-24, 24, -8],
];

impl DstDecoder {
    pub fn new(channels: usize, sample_rate: u32) -> MoonResult<Self> {
        if channels == 0 || channels > 6 {
            return Err(MoonError::DstDecode(format!(
                "Número de canales DST no soportado: {channels}"
            )));
        }
        // Un frame DST estándar dura 1/75 s (= 4704 bytes/canal en DSD64)
        let bits_per_channel = (sample_rate / 75) as usize;
        if bits_per_channel == 0 || !bits_per_channel.is_multiple_of(8) {
            return Err(MoonError::DstDecode(format!(
                "Frecuencia de muestreo DST inválida: {sample_rate} Hz"
            )));
        }
        Ok(Self {
            channels,
            bits_per_channel,
            bytes_per_channel: bits_per_channel / 8,
            max_filters: 2 * channels,
            max_ptables: 2 * channels,
        })
    }

    pub fn bytes_per_channel(&self) -> usize {
        self.bytes_per_channel
    }

    /// Decodifica un frame DST completo y devuelve bytes DSD intercalados por canal (MSB-first).
    pub fn decode_frame(&mut self, frame: &[u8]) -> MoonResult<Vec<u8>> {
        if frame.is_empty() {
            return Err(MoonError::DstDecode("Frame DST vacío".into()));
        }

        let mut br = BitReader::new(frame);
        let dst_coded = br.read_bit()?;

        if !dst_coded {
            // Frame sin compresión DST (bit 0 = 0, 7 bits de relleno, seguido de bytes DSD crudos)
            br.skip_bits(7)?;
            let expected = self.bytes_per_channel * self.channels;
            let start_byte = br.byte_pos();
            if frame.len() < start_byte + expected {
                return Err(MoonError::DstDecode(format!(
                    "Frame DST sin comprimir truncado: {} < {}",
                    frame.len().saturating_sub(start_byte),
                    expected
                )));
            }
            return Ok(frame[start_byte..start_byte + expected].to_vec());
        }

        // 1. Segmentación (FSeg y PSeg)
        let fseg = read_segment_data(&mut br, self.channels, self.bits_per_channel)?;
        let same_pseg_as_fseg = br.read_bit()?;
        let pseg = if same_pseg_as_fseg {
            fseg.clone()
        } else {
            read_segment_data(&mut br, self.channels, self.bits_per_channel)?
        };

        // 2. Mapeo de filtros y tablas de probabilidad a segmentos
        let (f_table_nr, nr_of_filters) =
            read_mapping_data(&mut br, self.channels, &fseg, self.max_filters)?;
        let (p_table_nr, nr_of_ptables) =
            read_mapping_data(&mut br, self.channels, &pseg, self.max_ptables)?;

        // 3. Flags HalfProb por canal
        let mut half_prob = vec![false; self.channels];
        for hp in &mut half_prob {
            *hp = br.read_bit()?;
        }

        // 4. Coeficientes de los filtros FIR de predicción
        let filters = read_filter_coef_sets(&mut br, nr_of_filters)?;

        // 5. Tablas de probabilidad P(0)
        let ptables = read_probability_tables(&mut br, nr_of_ptables)?;

        // 6. Decodificación aritmética + reconstrucción FIR bit a bit
        let mut ac = ArithmeticDecoder::new(&mut br)?;
        let mut decoded_planar = vec![vec![0u8; self.bytes_per_channel]; self.channels];
        // Historial deslizante de bits por canal (+1 / -1)
        let mut history = vec![vec![0i16; MAX_PRED_ORDER]; self.channels];
        let mut hist_pos = vec![0usize; self.channels];

        // Cursores de segmento por canal
        let mut f_seg_idx = vec![0usize; self.channels];
        let mut f_seg_rem = vec![0usize; self.channels];
        let mut p_seg_idx = vec![0usize; self.channels];
        let mut p_seg_rem = vec![0usize; self.channels];
        for c in 0..self.channels {
            f_seg_rem[c] = fseg.seg_len[c][0];
            p_seg_rem[c] = pseg.seg_len[c][0];
        }

        for bit_nr in 0..self.bits_per_channel {
            let byte_idx = bit_nr >> 3;
            let bit_shift = 7 - (bit_nr & 7);

            for c in 0..self.channels {
                if f_seg_rem[c] == 0 {
                    f_seg_idx[c] = (f_seg_idx[c] + 1).min(fseg.nr_of_segments[c] - 1);
                    f_seg_rem[c] = fseg.seg_len[c][f_seg_idx[c]];
                }
                if p_seg_rem[c] == 0 {
                    p_seg_idx[c] = (p_seg_idx[c] + 1).min(pseg.nr_of_segments[c] - 1);
                    p_seg_rem[c] = pseg.seg_len[c][p_seg_idx[c]];
                }

                let f_id = f_table_nr[c][f_seg_idx[c]];
                let p_id = p_table_nr[c][p_seg_idx[c]];
                let filter = &filters[f_id];
                let ptable = &ptables[p_id];

                // Predicción FIR
                let mut predict: i32 = 0;
                let order = filter.order;
                let hp = hist_pos[c];
                let hist = &history[c];
                for k in 0..order {
                    let idx = (hp + MAX_PRED_ORDER - 1 - k) & (MAX_PRED_ORDER - 1);
                    predict += (hist[idx] as i32) * (filter.coefs[k] as i32);
                }

                let prob = if half_prob[c] && bit_nr < order {
                    128u32
                } else {
                    let p_idx = ((predict.abs() >> 3) as usize).min(ptable.len() - 1);
                    ptable[p_idx] as u32
                };

                let residual = ac.decode_bit(&mut br, prob)?;
                let pred_bit = if predict >= 0 { 1u8 } else { 0u8 };
                let dsd_bit = pred_bit ^ residual;

                if dsd_bit != 0 {
                    decoded_planar[c][byte_idx] |= 1u8 << bit_shift;
                    history[c][hp] = 1;
                } else {
                    history[c][hp] = -1;
                }
                hist_pos[c] = (hp + 1) & (MAX_PRED_ORDER - 1);

                f_seg_rem[c] = f_seg_rem[c].saturating_sub(1);
                p_seg_rem[c] = p_seg_rem[c].saturating_sub(1);
            }
        }

        // Intercalar canales (MSB-first)
        let mut interleaved = Vec::with_capacity(self.bytes_per_channel * self.channels);
        for i in 0..self.bytes_per_channel {
            for ch_buf in &decoded_planar {
                interleaved.push(ch_buf[i]);
            }
        }

        Ok(interleaved)
    }
}

#[derive(Clone)]
struct SegmentData {
    nr_of_segments: Vec<usize>,
    seg_len: Vec<Vec<usize>>,
}

struct FilterSet {
    order: usize,
    coefs: [i16; MAX_PRED_ORDER],
}

fn read_segment_data(
    br: &mut BitReader<'_>,
    channels: usize,
    bits_per_channel: usize,
) -> MoonResult<SegmentData> {
    let same_all_ch = br.read_bit()?;
    let resolution_bytes = (br.read_bits(5)? as usize) + 1;
    let resolution_bits = resolution_bytes * 8;

    let mut nr_of_segments = vec![1usize; channels];
    let mut seg_len = vec![vec![bits_per_channel]; channels];

    let ch_count = if same_all_ch { 1 } else { channels };
    for c in 0..ch_count {
        let mut lens = Vec::new();
        let mut remaining = bits_per_channel;
        let mut end_of_channel = false;

        while !end_of_channel && lens.len() < MAX_SEGMENTS - 1 {
            end_of_channel = br.read_bit()?;
            if !end_of_channel {
                let max_units = remaining / resolution_bits;
                let bit_width = bits_needed(max_units.saturating_sub(1));
                let units = if bit_width > 0 {
                    (br.read_bits(bit_width)? as usize) + 1
                } else {
                    1
                };
                let len_bits = (units * resolution_bits).min(remaining);
                lens.push(len_bits);
                remaining = remaining.saturating_sub(len_bits);
                if remaining == 0 {
                    break;
                }
            }
        }
        if remaining > 0 || lens.is_empty() {
            lens.push(remaining.max(1));
        }
        nr_of_segments[c] = lens.len();
        seg_len[c] = lens;
    }

    if same_all_ch {
        for c in 1..channels {
            nr_of_segments[c] = nr_of_segments[0];
            seg_len[c] = seg_len[0].clone();
        }
    }

    Ok(SegmentData {
        nr_of_segments,
        seg_len,
    })
}

fn read_mapping_data(
    br: &mut BitReader<'_>,
    channels: usize,
    seg: &SegmentData,
    max_tables: usize,
) -> MoonResult<(Vec<Vec<usize>>, usize)> {
    let same_map = br.read_bit()?;
    let mut table_nr = vec![Vec::new(); channels];
    let mut nr_of_tables = 1usize;

    let ch_count = if same_map { 1 } else { channels };
    for c in 0..ch_count {
        let mut ch_map = Vec::with_capacity(seg.nr_of_segments[c]);
        for s in 0..seg.nr_of_segments[c] {
            if c == 0 && s == 0 {
                ch_map.push(0);
            } else {
                let bit_width = bits_needed(nr_of_tables.min(max_tables - 1));
                let val = if bit_width > 0 {
                    br.read_bits(bit_width)? as usize
                } else {
                    0
                };
                if val == nr_of_tables && nr_of_tables < max_tables {
                    nr_of_tables += 1;
                }
                ch_map.push(val.min(max_tables - 1));
            }
        }
        table_nr[c] = ch_map;
    }

    if same_map {
        for c in 1..channels {
            table_nr[c] = table_nr[0].clone();
        }
    }

    Ok((table_nr, nr_of_tables))
}

fn read_filter_coef_sets(br: &mut BitReader<'_>, nr_of_filters: usize) -> MoonResult<Vec<FilterSet>> {
    let mut sets = Vec::with_capacity(nr_of_filters);
    for _ in 0..nr_of_filters {
        let order = (br.read_bits(7)? as usize) + 1;
        let coded = br.read_bit()?;
        let mut coefs = [0i16; MAX_PRED_ORDER];

        if !coded {
            for coef in coefs.iter_mut().take(order) {
                *coef = br.read_signed_bits(9)? as i16;
            }
        } else {
            let best_method = br.read_bits(2)? as usize;
            let pred_order = (best_method + 1).min(3);
            let m = br.read_bits(3)?;

            for k in 0..order {
                if k < pred_order {
                    coefs[k] = br.read_signed_bits(9)? as i16;
                } else {
                    let residual = read_rice_signed(br, m)?;
                    let mut x = 0i32;
                    for j in 0..pred_order {
                        x += CPRED_COEF[pred_order - 1][j] * (coefs[k - 1 - j] as i32);
                    }
                    let pred = if x >= 0 { (x + 4) >> 3 } else { -((-x + 4) >> 3) };
                    coefs[k] = (residual - pred) as i16;
                }
            }
        }

        sets.push(FilterSet { order, coefs });
    }
    Ok(sets)
}

fn read_probability_tables(
    br: &mut BitReader<'_>,
    nr_of_ptables: usize,
) -> MoonResult<Vec<Vec<u8>>> {
    let mut tables = Vec::with_capacity(nr_of_ptables);
    for _ in 0..nr_of_ptables {
        let len = ((br.read_bits(6)? as usize) + 1).min(MAX_PTABLE_LEN);
        let coded = br.read_bit()?;
        let mut ptable = vec![128u8; len];

        if !coded {
            for p in &mut ptable {
                let v = br.read_bits(7)? as u8;
                *p = (v + 1).clamp(1, 128);
            }
        } else {
            let best_method = br.read_bits(2)? as usize;
            let pred_order = (best_method + 1).min(3);
            let m = br.read_bits(3)?;

            for k in 0..len {
                if k < pred_order {
                    let v = br.read_bits(7)? as u8;
                    ptable[k] = (v + 1).clamp(1, 128);
                } else {
                    let residual = read_rice_signed(br, m)?;
                    let mut x = 0i32;
                    for j in 0..pred_order {
                        x += PPRED_COEF[pred_order - 1][j] * (ptable[k - 1 - j] as i32);
                    }
                    let pred = if x >= 0 { (x + 4) >> 3 } else { -((-x + 4) >> 3) };
                    let val = (residual - pred).clamp(1, 128);
                    ptable[k] = val as u8;
                }
            }
        }

        tables.push(ptable);
    }
    Ok(tables)
}

fn read_rice_signed(br: &mut BitReader<'_>, m: u32) -> MoonResult<i32> {
    let mut q = 0u32;
    while !br.read_bit()? {
        q += 1;
        if q > 256 {
            return Err(MoonError::DstDecode("Desbordamiento en código Rice DST".into()));
        }
    }
    let r = if m > 0 { br.read_bits(m)? } else { 0 };
    let mag = (q << m) | r;
    if mag == 0 {
        Ok(0)
    } else if br.read_bit()? {
        Ok(-(mag as i32))
    } else {
        Ok(mag as i32)
    }
}

struct ArithmeticDecoder {
    a: u32,
    c: u32,
}

impl ArithmeticDecoder {
    fn new(br: &mut BitReader<'_>) -> MoonResult<Self> {
        // Descartar bit inicial de sincronización del codificador aritmético DST
        let _ = br.read_bit()?;
        let c = br.read_bits_padded(AC_BITS);
        Ok(Self {
            a: AC_FULL - 1,
            c,
        })
    }

    #[inline]
    fn decode_bit(&mut self, br: &mut BitReader<'_>, prob: u32) -> MoonResult<u8> {
        let ap = (((self.a - 1) * prob) >> 8).max(1);
        let h = self.a - ap;
        let bit = if self.c >= h {
            self.c -= h;
            self.a = ap;
            1u8
        } else {
            self.a = h;
            0u8
        };

        while self.a < AC_HALF {
            self.a <<= 1;
            self.c = (self.c << 1) | (br.read_bit_padded() as u32);
        }

        Ok(bit)
    }
}

#[inline]
fn bits_needed(max_val: usize) -> u32 {
    if max_val == 0 {
        0
    } else {
        usize::BITS - max_val.leading_zeros()
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn byte_pos(&self) -> usize {
        self.bit_pos >> 3
    }

    fn skip_bits(&mut self, count: usize) -> MoonResult<()> {
        if self.bit_pos + count > self.data.len() * 8 {
            return Err(MoonError::DstDecode("Fin inesperado del flujo DST".into()));
        }
        self.bit_pos += count;
        Ok(())
    }

    #[inline]
    fn read_bit(&mut self) -> MoonResult<bool> {
        let byte_idx = self.bit_pos >> 3;
        if byte_idx >= self.data.len() {
            return Err(MoonError::DstDecode("Fin inesperado del flujo DST".into()));
        }
        let shift = 7 - (self.bit_pos & 7);
        self.bit_pos += 1;
        Ok(((self.data[byte_idx] >> shift) & 1) != 0)
    }

    #[inline]
    fn read_bit_padded(&mut self) -> u8 {
        let byte_idx = self.bit_pos >> 3;
        self.bit_pos += 1;
        if byte_idx >= self.data.len() {
            return 0;
        }
        let shift = 7 - ((self.bit_pos - 1) & 7);
        (self.data[byte_idx] >> shift) & 1
    }

    fn read_bits(&mut self, count: u32) -> MoonResult<u32> {
        let mut val = 0u32;
        for _ in 0..count {
            val = (val << 1) | (self.read_bit()? as u32);
        }
        Ok(val)
    }

    fn read_bits_padded(&mut self, count: u32) -> u32 {
        let mut val = 0u32;
        for _ in 0..count {
            val = (val << 1) | (self.read_bit_padded() as u32);
        }
        val
    }

    fn read_signed_bits(&mut self, count: u32) -> MoonResult<i32> {
        let raw = self.read_bits(count)?;
        let sign_bit = 1u32 << (count - 1);
        if (raw & sign_bit) != 0 {
            let mask = !((1u32 << count) - 1);
            Ok((raw | mask) as i32)
        } else {
            Ok(raw as i32)
        }
    }
}

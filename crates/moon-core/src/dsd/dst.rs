//! Decodificador MPEG-4 DST (Direct Stream Transfer, ISO/IEC 14496-3 Subpart 10) en Rust puro.
//!
//! Utilizado por las imágenes SACD ISO y los archivos DSDIFF (`.dff`) comprimidos sin pérdida.
//! Es el decodificador de Moon Player (`crates/decode/src/dst.rs`): una corrección en uno va
//! también en el otro.

use crate::error::{MoonError, MoonResult};

const MAX_CHANNELS: usize = 6;
const MAX_PRED_ORDER: usize = 128;
const MAX_CHUNKS: usize = MAX_PRED_ORDER / 8; // 16 bytes de historial (128 bits)
const MAX_PTABLE_LEN: usize = 64;
const MAX_F_SEGMENTS: usize = 4;
const MAX_P_SEGMENTS: usize = 8;
/// Longitud mínima de un segmento de filtro o de probabilidad, en bytes por canal.
const MIN_F_SEGMENT_BYTES: usize = 128;
const MIN_P_SEGMENT_BYTES: usize = 4;
const MAX_TABLES: usize = 2 * MAX_CHANNELS; // 12
const MAX_BYTES_PER_CH: usize = 4_704 * 4; // hasta DSD256

const AC_BITS: u32 = 12;
const AC_HALF: u32 = 1 << (AC_BITS - 1); // 2048
const AC_INIT_A: u32 = (1 << AC_BITS) - 1; // 4095

/// Coeficientes de predicción diferencial para filtros FIR (ISO/IEC 14496-3 Subpart 10).
const FSET_PRED_COEF: [[i32; 3]; 3] = [[-8, 0, 0], [-16, 8, 0], [-9, -5, 6]];

/// Coeficientes de predicción diferencial para tablas de probabilidad (ISO/IEC 14496-3 Subpart 10).
const PTABLE_PRED_COEF: [[i32; 3]; 3] = [[-8, 0, 0], [-16, 8, 0], [-24, 24, -8]];

/// Patrón inicial del registro de historial DST (10101010… = +1/−1 alternos).
const INIT_STATUS: u128 = 0xAAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA_AAAA;

fn dst_err(msg: impl Into<String>) -> MoonError {
    MoonError::DstDecode(msg.into())
}

/// Estado preasignado de un filtro FIR decodificado, con su LUT por byte (8 bits a la vez).
struct FilterLut {
    order: usize,
    chunks: usize,
    /// `lut[j][b]` = contribución de los 8 bits `j*8 .. j*8+8` con valor `b`.
    lut: Box<[[i32; 256]; MAX_CHUNKS]>,
}

impl FilterLut {
    fn new() -> Self {
        Self {
            order: 0,
            chunks: 0,
            lut: Box::new([[0i32; 256]; MAX_CHUNKS]),
        }
    }

    fn build(&mut self, order: usize, coefs: &[i16; MAX_PRED_ORDER]) {
        self.order = order;
        self.chunks = order.div_ceil(8).min(MAX_CHUNKS);
        for j in 0..self.chunks {
            let base = j * 8;
            let mut c = [0i32; 8];
            for (l, dst) in c.iter_mut().enumerate() {
                if base + l < order {
                    *dst = i32::from(coefs[base + l]);
                }
            }
            let table = &mut self.lut[j];
            for (byte_val, entry) in table.iter_mut().enumerate() {
                let mut sum = 0i32;
                for (l, &coef) in c.iter().enumerate() {
                    let bipolar = if ((byte_val >> l) & 1) != 0 { 1 } else { -1 };
                    sum += bipolar * coef;
                }
                *entry = sum;
            }
        }
    }
}

/// Decodificador DST reutilizable entre frames (un frame dura 1/75 s).
pub struct DstDecoder {
    channels: usize,
    bits_per_channel: usize,
    bytes_per_channel: usize,
    max_tables: usize,
    // Buffers reutilizados en cada `decode_frame` (sin asignaciones en régimen estable).
    filters: Vec<FilterLut>,
    ptables: [[u8; MAX_PTABLE_LEN]; MAX_TABLES],
    ptable_lens: [usize; MAX_TABLES],
    decoded_planar: Vec<u8>,
}

impl DstDecoder {
    pub fn new(channels: usize, sample_rate: u32) -> MoonResult<Self> {
        if channels == 0 || channels > MAX_CHANNELS {
            return Err(dst_err(format!(
                "número de canales no soportado: {channels}"
            )));
        }
        if sample_rate == 0 || !sample_rate.is_multiple_of(75) {
            return Err(dst_err(format!("frecuencia inválida: {sample_rate} Hz")));
        }
        let bits_per_channel = (sample_rate / 75) as usize;
        if bits_per_channel == 0 || !bits_per_channel.is_multiple_of(8) {
            return Err(dst_err(format!(
                "tamaño de frame inválido: {bits_per_channel} bits"
            )));
        }
        let bytes_per_channel = bits_per_channel / 8;
        if bytes_per_channel > MAX_BYTES_PER_CH {
            return Err(dst_err(format!(
                "frame demasiado grande: {bytes_per_channel} bytes/canal"
            )));
        }
        let max_tables = 2 * channels;
        let mut filters = Vec::with_capacity(max_tables);
        for _ in 0..max_tables {
            filters.push(FilterLut::new());
        }
        Ok(Self {
            channels,
            bits_per_channel,
            bytes_per_channel,
            max_tables,
            filters,
            ptables: [[128u8; MAX_PTABLE_LEN]; MAX_TABLES],
            ptable_lens: [1; MAX_TABLES],
            decoded_planar: vec![0u8; bytes_per_channel * channels],
        })
    }

    pub fn bytes_per_channel(&self) -> usize {
        self.bytes_per_channel
    }

    /// Decodifica un frame DST completo y devuelve bytes DSD intercalados por canal (MSB-first).
    pub fn decode_frame(&mut self, frame: &[u8]) -> MoonResult<Vec<u8>> {
        if frame.is_empty() {
            return Err(dst_err("frame vacío"));
        }

        let expected = self.bytes_per_channel * self.channels;
        let mut br = BitReader::new(frame);
        let dst_coded = br.read_bit()?;

        if !dst_coded {
            // Frame DSD sin compresión: 1 bit (0) + 7 bits reservados + bytes DSD intercalados.
            br.skip_bits(7)?;
            let start = br.byte_pos();
            if frame.len() < start + expected {
                return Err(dst_err("frame sin comprimir truncado"));
            }
            return Ok(frame[start..start + expected].to_vec());
        }

        // 1. Segmentación: ¿la de probabilidades es la de filtros?, la de filtros y, si no, la otra.
        let same_seg = br.read_bit()?;
        let fseg = read_segment_data(
            &mut br,
            self.channels,
            self.bytes_per_channel,
            MAX_F_SEGMENTS,
            MIN_F_SEGMENT_BYTES,
        )?;
        let pseg = if same_seg {
            fseg
        } else {
            read_segment_data(
                &mut br,
                self.channels,
                self.bytes_per_channel,
                MAX_P_SEGMENTS,
                MIN_P_SEGMENT_BYTES,
            )?
        };

        // 2. Mapeo de filtros y tablas a segmentos, con la misma forma.
        let same_map = br.read_bit()?;
        let (f_map, nr_filters) =
            read_mapping_data(&mut br, self.channels, &fseg, self.max_tables)?;
        let (p_map, nr_ptables) = if same_map {
            if fseg.nr_of_segments != pseg.nr_of_segments {
                return Err(dst_err("segmentos de filtros y probabilidades distintos"));
            }
            (f_map, nr_filters)
        } else {
            read_mapping_data(&mut br, self.channels, &pseg, self.max_tables)?
        };

        // 3. Flags HalfProb por canal.
        let mut half_prob = [false; MAX_CHANNELS];
        for hp in half_prob.iter_mut().take(self.channels) {
            *hp = br.read_bit()?;
        }

        // 4. Coeficientes de los filtros FIR y construcción de las LUT por byte.
        let mut first_coef = 0i16;
        for (i, filter) in self.filters.iter_mut().take(nr_filters).enumerate() {
            let (order, coefs) = read_filter_coef_set(&mut br)?;
            if i == 0 {
                first_coef = coefs[0];
            }
            filter.build(order, &coefs);
        }

        // 5. Tablas de probabilidad P(error).
        for p_id in 0..nr_ptables {
            let len = read_probability_table(&mut br, &mut self.ptables[p_id])?;
            self.ptable_lens[p_id] = len;
        }

        // 6. Decodificación aritmética + predicción FIR con registro de 128 bits.
        let mut ac = ArithmeticDecoder::new(&mut br)?;
        // El codificador gasta un primer símbolo (DST_X_Bit) que no es audio.
        ac.decode_bit(&mut br, start_probability(first_coef));
        self.decoded_planar.fill(0);

        let mut status = [INIT_STATUS; MAX_CHANNELS];
        let mut f_seg_idx = [0usize; MAX_CHANNELS];
        let mut f_seg_rem = [0usize; MAX_CHANNELS];
        let mut p_seg_idx = [0usize; MAX_CHANNELS];
        let mut p_seg_rem = [0usize; MAX_CHANNELS];
        for c in 0..self.channels {
            f_seg_rem[c] = fseg.seg_len[c][0];
            p_seg_rem[c] = pseg.seg_len[c][0];
        }

        let bpc = self.bytes_per_channel;
        for bit_nr in 0..self.bits_per_channel {
            let byte_idx = bit_nr >> 3;
            let bit_mask = 1u8 << (7 - (bit_nr & 7));

            for c in 0..self.channels {
                if f_seg_rem[c] == 0 {
                    let last = fseg.nr_of_segments[c].saturating_sub(1);
                    if f_seg_idx[c] < last {
                        f_seg_idx[c] += 1;
                    }
                    f_seg_rem[c] = fseg.seg_len[c][f_seg_idx[c]];
                }
                if p_seg_rem[c] == 0 {
                    let last = pseg.nr_of_segments[c].saturating_sub(1);
                    if p_seg_idx[c] < last {
                        p_seg_idx[c] += 1;
                    }
                    p_seg_rem[c] = pseg.seg_len[c][p_seg_idx[c]];
                }

                let f_id = f_map[c][f_seg_idx[c]];
                let filter = &self.filters[f_id];
                let s_bytes = status[c].to_le_bytes();
                let mut predict = 0i32;
                for j in 0..filter.chunks {
                    predict += filter.lut[j][s_bytes[j] as usize];
                }
                // La norma guarda la predicción en 16 bits.
                let predict = predict as i16;

                let prob = if half_prob[c] && bit_nr < filter.order {
                    128u32
                } else {
                    let p_id = p_map[c][p_seg_idx[c]];
                    let p_len = self.ptable_lens[p_id];
                    let p_idx = ((predict.unsigned_abs() >> 3) as usize).min(p_len - 1);
                    u32::from(self.ptables[p_id][p_idx])
                };

                let dsd_bit = u8::from(predict < 0) ^ ac.decode_bit(&mut br, prob);

                if dsd_bit != 0 {
                    self.decoded_planar[c * bpc + byte_idx] |= bit_mask;
                }
                status[c] = (status[c] << 1) | u128::from(dsd_bit);

                f_seg_rem[c] = f_seg_rem[c].saturating_sub(1);
                p_seg_rem[c] = p_seg_rem[c].saturating_sub(1);
            }
        }

        // Intercalar canales (L R L R …, MSB-first).
        let mut out = vec![0u8; expected];
        let ch = self.channels;
        for i in 0..bpc {
            let base = i * ch;
            for c in 0..ch {
                out[base + c] = self.decoded_planar[c * bpc + i];
            }
        }

        Ok(out)
    }
}

#[derive(Clone, Copy)]
struct SegmentData {
    nr_of_segments: [usize; MAX_CHANNELS],
    seg_len: [[usize; MAX_P_SEGMENTS]; MAX_CHANNELS],
}

fn read_segment_data(
    br: &mut BitReader<'_>,
    channels: usize,
    frame_bytes: usize,
    max_segments: usize,
    min_bytes: usize,
) -> MoonResult<SegmentData> {
    let same_all_ch = br.read_bit()?;
    let mut nr_of_segments = [1usize; MAX_CHANNELS];
    let mut seg_len = [[0usize; MAX_P_SEGMENTS]; MAX_CHANNELS];
    // Resolución en bytes: se envía una sola vez, con el primer segmento explícito.
    let mut resolution: Option<usize> = None;
    let max_bytes = frame_bytes
        .checked_sub(min_bytes)
        .filter(|&m| m > 0)
        .ok_or_else(|| dst_err("frame demasiado corto"))?;

    let ch_count = if same_all_ch { 1 } else { channels };
    for c in 0..ch_count {
        // Bytes que aún pueden ocupar los segmentos explícitos (el último va hasta el final).
        let mut left = max_bytes;
        let mut count = 0usize;
        while !br.read_bit()? {
            if count + 1 >= max_segments {
                return Err(dst_err("demasiados segmentos"));
            }
            let res = match resolution {
                Some(r) => r,
                None => {
                    let r = br.read_bits(bits_needed(max_bytes))? as usize;
                    if r == 0 || r > max_bytes {
                        return Err(dst_err("resolución de segmento inválida"));
                    }
                    resolution = Some(r);
                    r
                }
            };
            let len = res * br.read_bits(bits_needed(left / res))? as usize;
            if len < min_bytes || len > left {
                return Err(dst_err("longitud de segmento inválida"));
            }
            seg_len[c][count] = len * 8;
            count += 1;
            left -= len;
        }
        seg_len[c][count] = (left + min_bytes) * 8;
        nr_of_segments[c] = count + 1;
    }

    if same_all_ch {
        for c in 1..channels {
            nr_of_segments[c] = nr_of_segments[0];
            seg_len[c] = seg_len[0];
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
) -> MoonResult<([[usize; MAX_P_SEGMENTS]; MAX_CHANNELS], usize)> {
    let same_map = br.read_bit()?;
    let counts = &seg.nr_of_segments[..channels];
    if same_map && counts.iter().any(|&n| n != counts[0]) {
        return Err(dst_err("mapeo común con segmentos distintos por canal"));
    }
    let mut table_nr = [[0usize; MAX_P_SEGMENTS]; MAX_CHANNELS];
    let mut nr_of_tables = 1usize;

    let ch_count = if same_map { 1 } else { channels };
    for c in 0..ch_count {
        for (s, slot) in table_nr[c]
            .iter_mut()
            .enumerate()
            .take(seg.nr_of_segments[c])
        {
            if c == 0 && s == 0 {
                *slot = 0;
            } else {
                let val = br.read_bits(bits_needed(nr_of_tables))? as usize;
                if val > nr_of_tables || val >= max_tables {
                    return Err(dst_err("índice de tabla fuera de rango"));
                }
                if val == nr_of_tables {
                    nr_of_tables += 1;
                }
                *slot = val;
            }
        }
    }

    if same_map {
        for c in 1..channels {
            table_nr[c] = table_nr[0];
        }
    }

    Ok((table_nr, nr_of_tables))
}

fn read_filter_coef_set(br: &mut BitReader<'_>) -> MoonResult<(usize, [i16; MAX_PRED_ORDER])> {
    let order = (br.read_bits(7)? as usize) + 1;
    let coded = br.read_bit()?;
    let mut coefs = [0i16; MAX_PRED_ORDER];

    if !coded {
        for coef in coefs.iter_mut().take(order) {
            *coef = br.read_signed_bits(9)? as i16;
        }
    } else {
        let best_method = br.read_bits(2)? as usize;
        if best_method >= FSET_PRED_COEF.len() {
            return Err(dst_err("método de predicción de filtro inválido"));
        }
        let pred_order = best_method + 1;
        // Primero los valores iniciales del predictor y después el parámetro Rice.
        for coef in coefs.iter_mut().take(pred_order) {
            *coef = br.read_signed_bits(9)? as i16;
        }
        let m = br.read_bits(3)?;

        for k in pred_order..order {
            let residual = read_rice_signed(br, m)?;
            let mut x = 0i32;
            for j in 0..pred_order {
                x += FSET_PRED_COEF[best_method][j] * i32::from(coefs[k - 1 - j]);
            }
            // Redondeo de la norma: floor((x + 4) / 8), también con x negativo.
            let val = residual - ((x + 4) >> 3);
            if !(-256..=255).contains(&val) {
                return Err(dst_err("coeficiente fuera de rango"));
            }
            coefs[k] = val as i16;
        }
    }

    Ok((order, coefs))
}

fn read_probability_table(
    br: &mut BitReader<'_>,
    ptable: &mut [u8; MAX_PTABLE_LEN],
) -> MoonResult<usize> {
    let len = (br.read_bits(6)? as usize) + 1;
    if len == 1 {
        // Una tabla de una sola entrada no se envía: vale 128.
        ptable[0] = 128;
        return Ok(len);
    }
    let coded = br.read_bit()?;

    if !coded {
        for p in ptable.iter_mut().take(len) {
            let v = br.read_bits(7)? as u8;
            *p = (v + 1).clamp(1, 128);
        }
    } else {
        let best_method = br.read_bits(2)? as usize;
        if best_method >= PTABLE_PRED_COEF.len() {
            return Err(dst_err("método de predicción de probabilidad inválido"));
        }
        let pred_order = best_method + 1;
        for p in ptable.iter_mut().take(pred_order) {
            *p = br.read_bits(7)? as u8 + 1;
        }
        let m = br.read_bits(3)?;

        for k in pred_order..len {
            let residual = read_rice_signed(br, m)?;
            let mut x = 0i32;
            for j in 0..pred_order {
                x += PTABLE_PRED_COEF[best_method][j] * i32::from(ptable[k - 1 - j]);
            }
            let val = residual - ((x + 4) >> 3);
            if !(1..=128).contains(&val) {
                return Err(dst_err("probabilidad fuera de rango"));
            }
            ptable[k] = val as u8;
        }
    }

    Ok(len)
}

fn read_rice_signed(br: &mut BitReader<'_>, m: u32) -> MoonResult<i32> {
    let mut q = 0u32;
    while !br.read_bit()? {
        q += 1;
        if q > 256 {
            return Err(dst_err("desbordamiento en código Rice"));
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
        if br.read_bit()? {
            return Err(dst_err("código aritmético inválido"));
        }
        let c = br.read_bits_padded(AC_BITS);
        Ok(Self { a: AC_INIT_A, c })
    }

    /// Decodifica un símbolo; `prob` (1 a 128, en 1/256) es la probabilidad de que sea 0.
    #[inline]
    fn decode_bit(&mut self, br: &mut BitReader<'_>, prob: u32) -> u8 {
        // `a` está en 2048..=4095, así que `q` siempre es menor que `a`.
        let k = (self.a >> 8) | ((self.a >> 7) & 1);
        let q = k * prob;
        let rest = self.a - q;
        let bit = if self.c < rest {
            self.a = rest;
            1u8
        } else {
            self.a = q;
            self.c -= rest;
            0u8
        };

        while self.a < AC_HALF {
            self.a <<= 1;
            self.c = (self.c << 1) | u32::from(br.read_bit_padded());
        }

        bit
    }
}

/// Probabilidad del símbolo inicial: los 7 bits bajos del primer coeficiente, al revés, más 1.
fn start_probability(first_coef: i16) -> u32 {
    u32::from(((first_coef & 0x7F) as u8).reverse_bits() >> 1) + 1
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
        let end = self
            .bit_pos
            .checked_add(count)
            .ok_or_else(|| dst_err("fin inesperado del flujo"))?;
        if end > self.data.len().saturating_mul(8) {
            return Err(dst_err("fin inesperado del flujo"));
        }
        self.bit_pos = end;
        Ok(())
    }

    #[inline]
    fn read_bit(&mut self) -> MoonResult<bool> {
        let byte_idx = self.bit_pos >> 3;
        if byte_idx >= self.data.len() {
            return Err(dst_err("fin inesperado del flujo"));
        }
        let shift = 7 - (self.bit_pos & 7);
        self.bit_pos += 1;
        Ok(((self.data[byte_idx] >> shift) & 1) != 0)
    }

    #[inline]
    fn read_bit_padded(&mut self) -> u8 {
        let byte_idx = self.bit_pos >> 3;
        let shift = 7 - (self.bit_pos & 7);
        self.bit_pos = self.bit_pos.saturating_add(1);
        if byte_idx >= self.data.len() {
            return 0;
        }
        (self.data[byte_idx] >> shift) & 1
    }

    fn read_bits(&mut self, count: u32) -> MoonResult<u32> {
        let mut val = 0u32;
        for _ in 0..count {
            val = (val << 1) | u32::from(self.read_bit()?);
        }
        Ok(val)
    }

    fn read_bits_padded(&mut self, count: u32) -> u32 {
        let mut val = 0u32;
        for _ in 0..count {
            val = (val << 1) | u32::from(self.read_bit_padded());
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

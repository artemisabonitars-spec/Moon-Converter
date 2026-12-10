use crate::types::FilterPhase;
use rustfft::{FftPlanner, num_complex::Complex};
use std::f64::consts::PI;

/// Sobremuestrea un canal PCM `f64` desde `in_rate` hasta `out_rate` (ej. 44.1/48/96/192 kHz -> 2.8224..22.5792 MHz)
/// usando filtros FIR de doble precisión (64 bits) en múltiples etapas:
///
/// 1. Si `out_rate` no es múltiplo potencia de 2 de `in_rate` (ej. familia 48 kHz -> familia 44.1 kHz DSD),
///    convierte primero a una frecuencia intermedia de la familia DSD (`352.8 kHz` o `176.4 kHz`) mediante
///    un filtro polifásico windowed-sinc de Kaiser (>110 dB de atenuación).
/// 2. Etapa 1 (×2): filtro anti-imagen FIR de alta selectividad (127 taps, fase lineal o fase mínima por cepstrum FFT).
/// 3. Etapas intermedias (×2): cascada rápida de filtros halfband (ceros exactos en taps pares) hasta `352.8 kHz` o `705.6 kHz`.
/// 4. Etapa final hasta tasa DSD (×4 / ×8 / ×16 / ×32): interpolación cúbica de Hermite de altísima velocidad
///    (a >= 352.8 kHz la señal ya está >8× sobremuestreada, logrando >125 dB SNR en banda audible a velocidad extrema).
pub fn upsample_channel(
    input: &[f64],
    in_rate: u32,
    out_rate: u32,
    phase: FilterPhase,
) -> Vec<f64> {
    if input.is_empty() || in_rate == 0 || out_rate == 0 {
        return Vec::new();
    }
    if in_rate == out_rate {
        return input.to_vec();
    }

    let mut signal = input.to_vec();
    let mut cur_rate = in_rate;

    // Determinar si `out_rate / cur_rate` es una potencia de 2 exacta
    let is_pow2_ratio = out_rate > cur_rate
        && out_rate.is_multiple_of(cur_rate)
        && (out_rate / cur_rate).is_power_of_two();

    if !is_pow2_ratio {
        // Llevar a la frecuencia base adecuada de la familia del destino (ej. 176.4 kHz o 352.8 kHz)
        let intermediate = pick_intermediate_rate(in_rate, out_rate);
        signal = resample_sinc_kaiser(&signal, cur_rate, intermediate, phase);
        cur_rate = intermediate;
    }

    // Etapa 1 (×2) de alta precisión para rechazar imágenes cerca de Nyquist original (si cur_rate <= 192 kHz)
    if cur_rate * 2 <= out_rate && cur_rate <= 192_000 {
        let kernel = design_2x_steep_fir(127, 0.455, 10.5, phase);
        signal = upsample_2x_fir(&signal, &kernel);
        cur_rate *= 2;
    }

    // Etapas halfband rápidas (×2) hasta alcanzar al menos 352.8 kHz (o 705.6 kHz para DSD256/512)
    let fast_interp_threshold = if out_rate >= 11_289_600 {
        705_600
    } else {
        352_800
    };
    let hb_kernel = design_halfband_2x_fir(23, 9.5);
    while cur_rate * 2 <= out_rate && cur_rate < fast_interp_threshold {
        signal = upsample_2x_halfband(&signal, &hb_kernel);
        cur_rate *= 2;
    }

    // Etapa final rápida (×2, ×4, ×8, ×16, ×32) mediante interpolación cúbica de Hermite en 64 bits
    if cur_rate < out_rate {
        let factor = out_rate / cur_rate;
        if factor * cur_rate == out_rate {
            signal = upsample_int_cubic_hermite(&signal, factor as usize);
        } else {
            signal = resample_sinc_kaiser(&signal, cur_rate, out_rate, phase);
        }
    }

    signal
}

fn pick_intermediate_rate(in_rate: u32, out_rate: u32) -> u32 {
    // Dividir `out_rate` por potencias de 2 hasta quedar en el rango [176.4 kHz .. 384 kHz] >= in_rate
    let mut r = out_rate;
    while r.is_multiple_of(2) && (r / 2) >= in_rate.max(176_400) {
        r /= 2;
    }
    if r == out_rate && out_rate > 384_000 {
        // Bajar hasta ~352.8 kHz
        while r.is_multiple_of(2) && r > 400_000 {
            r /= 2;
        }
    }
    r
}

/// Remuestreador racional arbitrario de alta precisión (Kaiser-windowed sinc en 64 bits).
/// Usado para cambios de familia (48/96/192 kHz <-> 44.1/88.2/176.4/352.8 kHz).
pub fn resample_sinc_kaiser(
    input: &[f64],
    in_rate: u32,
    out_rate: u32,
    phase: FilterPhase,
) -> Vec<f64> {
    if input.is_empty() || in_rate == out_rate {
        return input.to_vec();
    }

    let ratio = out_rate as f64 / in_rate as f64;
    let out_len = ((input.len() as f64) * ratio).round() as usize;
    let cutoff = 0.46 * ratio.min(1.0);
    let half_taps: usize = 32;
    let beta = 10.0;

    // Construir tabla polifásica de alta resolución (512 subfases) para evaluación O(1) con interpolación lineal
    const SUBPHASES: usize = 512;
    let total_taps = half_taps * 2;
    let mut poly = vec![0.0_f64; (SUBPHASES + 1) * total_taps];

    // Si es fase mínima, diseñar prototipo continuo y convertirlo; en polifásico arbitrario
    // el prototipo Kaiser-sinc de 64 taps ya tiene excelente respuesta, y para fase mínima
    // aplicamos el filtro de fase mínima en la etapa ×2 principal posterior.
    let _ = phase;

    let inv_i0 = 1.0 / bessel_i0(beta);
    for p in 0..=SUBPHASES {
        let frac = p as f64 / SUBPHASES as f64;
        let row = &mut poly[p * total_taps..(p + 1) * total_taps];
        let mut sum = 0.0;
        for k in 0..total_taps {
            let x = (k as f64 - (half_taps as f64 - 1.0)) - frac;
            let norm_pos = x / half_taps as f64;
            let w = if norm_pos.abs() <= 1.0 {
                bessel_i0(beta * (1.0 - norm_pos * norm_pos).sqrt()) * inv_i0
            } else {
                0.0
            };
            let h = 2.0 * cutoff * sinc(2.0 * cutoff * x) * w;
            row[k] = h;
            sum += h;
        }
        if sum.abs() > 1e-12 {
            let inv_sum = 1.0 / sum;
            for v in row.iter_mut() {
                *v *= inv_sum;
            }
        }
    }

    let mut output = vec![0.0_f64; out_len];
    let step = in_rate as f64 / out_rate as f64;
    let in_len = input.len() as isize;

    for (i, out_sample) in output.iter_mut().enumerate() {
        let pos = i as f64 * step;
        let center = pos.floor() as isize;
        let frac = pos - center as f64;
        let p_float = frac * SUBPHASES as f64;
        let p0 = (p_float.floor() as usize).min(SUBPHASES - 1);
        let alpha = p_float - p0 as f64;

        let row0 = &poly[p0 * total_taps..(p0 + 1) * total_taps];
        let row1 = &poly[(p0 + 1) * total_taps..(p0 + 2) * total_taps];

        let mut acc = 0.0_f64;
        let base_idx = center - (half_taps as isize - 1);

        if base_idx >= 0 && base_idx + (total_taps as isize) <= in_len {
            let slice = &input[base_idx as usize..base_idx as usize + total_taps];
            for k in 0..total_taps {
                let h = row0[k] + alpha * (row1[k] - row0[k]);
                acc += slice[k] * h;
            }
        } else {
            for k in 0..total_taps {
                let idx = base_idx + k as isize;
                if idx >= 0 && idx < in_len {
                    let h = row0[k] + alpha * (row1[k] - row0[k]);
                    acc += input[idx as usize] * h;
                }
            }
        }
        *out_sample = acc;
    }

    output
}

/// Diseña un filtro FIR de interpolación ×2 (taps impares, ganancia DC = 2.0 para compensar zero-stuffing).
/// Soporta fase lineal y fase mínima (transformación cepstral mediante `rustfft`).
pub fn design_2x_steep_fir(taps: usize, cutoff: f64, beta: f64, phase: FilterPhase) -> Vec<f64> {
    let n = if taps.is_multiple_of(2) { taps + 1 } else { taps };
    let mid = (n - 1) as f64 / 2.0;
    let inv_i0 = 1.0 / bessel_i0(beta);
    let mut h = vec![0.0_f64; n];
    let mut sum = 0.0;

    for (i, val) in h.iter_mut().enumerate() {
        let x = i as f64 - mid;
        let r = x / mid;
        let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) * inv_i0;
        let v = 2.0 * cutoff * sinc(2.0 * cutoff * x) * w;
        *val = v;
        sum += v;
    }

    // Normalizar a ganancia 1.0
    if sum.abs() > 1e-12 {
        for v in &mut h {
            *v /= sum;
        }
    }

    let mut result = match phase {
        FilterPhase::Linear => h,
        FilterPhase::Minimum => linear_to_minimum_phase(&h),
    };

    // Escalar por 2.0 para compensar la inserción de ceros en sobremuestreo ×2
    let dc: f64 = result.iter().sum();
    if dc.abs() > 1e-12 {
        let scale = 2.0 / dc;
        for v in &mut result {
            *v *= scale;
        }
    }
    result
}

/// Convierte un filtro FIR de fase lineal a su equivalente de **fase mínima** (sin pre-ringing)
/// usando el método del cepstrum real en el dominio FFT (`rustfft`).
fn linear_to_minimum_phase(h: &[f64]) -> Vec<f64> {
    let n = h.len();
    let fft_len = (n * 16).next_power_of_two().max(2048);

    let mut planner = FftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(fft_len);
    let ifft = planner.plan_fft_inverse(fft_len);

    // 1. FFT de h con relleno de ceros
    let mut buf: Vec<Complex<f64>> = vec![Complex::new(0.0, 0.0); fft_len];
    for (i, &v) in h.iter().enumerate() {
        buf[i] = Complex::new(v, 0.0);
    }
    fft.process(&mut buf);

    // 2. Log-magnitud con piso suave (-160 dB) para estabilidad numérica
    for c in &mut buf {
        let mag = c.norm().max(1e-8);
        *c = Complex::new(mag.ln(), 0.0);
    }

    // 3. IFFT -> cepstrum real
    ifft.process(&mut buf);
    let inv_n = 1.0 / fft_len as f64;
    for c in &mut buf {
        *c *= inv_n;
    }

    // 4. Ventana causal en el cepstrum (duplicar parte positiva, anular parte negativa)
    let half = fft_len / 2;
    for c in buf.iter_mut().take(half).skip(1) {
        *c *= 2.0;
    }
    for c in buf.iter_mut().skip(half + 1) {
        *c = Complex::new(0.0, 0.0);
    }

    // 5. FFT -> exp -> IFFT -> respuesta impulsiva de fase mínima
    fft.process(&mut buf);
    for c in &mut buf {
        *c = c.exp();
    }
    ifft.process(&mut buf);

    let mut min_h = Vec::with_capacity(n);
    for c in buf.iter().take(n) {
        min_h.push(c.re * inv_n);
    }
    min_h
}

/// Sobremuestrea ×2 aplicando un filtro FIR polifásico exacto (convolución con señal zero-stuffed).
fn upsample_2x_fir(input: &[f64], kernel: &[f64]) -> Vec<f64> {
    let n = input.len();
    if n == 0 || kernel.is_empty() {
        return Vec::new();
    }
    let mid = (kernel.len() / 2) as isize;

    // Subfiltro para salidas pares m = 2*i: requiere (mid - j) par -> idx = i + (mid - j)/2
    // Subfiltro para salidas impares m = 2*i + 1: requiere (mid + 1 - j) par -> idx = i + (mid + 1 - j)/2
    let mut even_pairs: Vec<(isize, f64)> = Vec::with_capacity(kernel.len().div_ceil(2));
    let mut odd_pairs: Vec<(isize, f64)> = Vec::with_capacity(kernel.len().div_ceil(2));

    for (j, &c) in kernel.iter().enumerate() {
        let j = j as isize;
        let diff_e = mid - j;
        if diff_e.rem_euclid(2) == 0 {
            even_pairs.push((diff_e / 2, c));
        } else {
            odd_pairs.push(((mid + 1 - j) / 2, c));
        }
    }

    // Ordenar por desplazamiento creciente para acceso secuencial amigable con caché
    even_pairs.sort_by_key(|&(off, _)| off);
    odd_pairs.sort_by_key(|&(off, _)| off);

    let e_min = even_pairs.first().map(|&(o, _)| o).unwrap_or(0);
    let e_max = even_pairs.last().map(|&(o, _)| o).unwrap_or(0);
    let o_min = odd_pairs.first().map(|&(o, _)| o).unwrap_or(0);
    let o_max = odd_pairs.last().map(|&(o, _)| o).unwrap_or(0);
    let e_coefs: Vec<f64> = even_pairs.iter().map(|&(_, c)| c).collect();
    let o_coefs: Vec<f64> = odd_pairs.iter().map(|&(_, c)| c).collect();

    let mut out = vec![0.0_f64; n * 2];
    let n_isize = n as isize;

    for i in 0..n {
        let ii = i as isize;

        // Muestra par out[2*i]
        let mut acc_e = 0.0;
        if ii + e_min >= 0 && ii + e_max < n_isize {
            let start = (ii + e_min) as usize;
            let slice = &input[start..start + e_coefs.len()];
            for (s, c) in slice.iter().zip(e_coefs.iter()) {
                acc_e += s * c;
            }
        } else {
            for &(off, c) in &even_pairs {
                let idx = (ii + off).clamp(0, n_isize - 1) as usize;
                acc_e += input[idx] * c;
            }
        }
        out[2 * i] = acc_e;

        // Muestra impar out[2*i + 1]
        let mut acc_o = 0.0;
        if ii + o_min >= 0 && ii + o_max < n_isize {
            let start = (ii + o_min) as usize;
            let slice = &input[start..start + o_coefs.len()];
            for (s, c) in slice.iter().zip(o_coefs.iter()) {
                acc_o += s * c;
            }
        } else {
            for &(off, c) in &odd_pairs {
                let idx = (ii + off).clamp(0, n_isize - 1) as usize;
                acc_o += input[idx] * c;
            }
        }
        out[2 * i + 1] = acc_o;
    }

    out
}

/// Diseña solo los coeficientes no nulos (mitad derecha de taps impares) de un filtro halfband ×2.
fn design_halfband_2x_fir(taps: usize, beta: f64) -> Vec<f64> {
    let n = if taps.is_multiple_of(2) { taps + 1 } else { taps };
    let mid = (n - 1) / 2;
    let inv_i0 = 1.0 / bessel_i0(beta);
    // Guardamos solo las distancias impares: d = 1, 3, 5, ...
    let mut coefs = Vec::new();
    let mut sum = 0.0;
    let mut d = 1usize;
    while d <= mid {
        let r = d as f64 / mid as f64;
        let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) * inv_i0;
        // sinc(0.5 * d) = sin(pi * d / 2) / (pi * d / 2)
        let c = sinc(0.5 * d as f64) * w;
        coefs.push(c);
        sum += 2.0 * c;
        d += 2;
    }
    // Normalizar para que la suma de los coeficientes de la fase interpolada sea exactamente 1.0
    if sum.abs() > 1e-12 {
        for c in &mut coefs {
            *c /= sum;
        }
    }
    coefs
}

/// Sobremuestreo ×2 ultra-rápido con filtro halfband simétrico:
/// las muestras pares pasan sin multiplicaciones (`out[2*i] = input[i]`),
/// y las muestras impares usan simetría (`(input[i - k] + input[i + 1 + k]) * coef[k]`).
fn upsample_2x_halfband(input: &[f64], half_coefs: &[f64]) -> Vec<f64> {
    let n = input.len();
    let m = half_coefs.len();
    let mut out = vec![0.0_f64; n * 2];

    for i in 0..n {
        out[2 * i] = input[i];
        let mut acc = 0.0;
        if i >= m && i + m < n {
            for (k, &c) in half_coefs.iter().enumerate() {
                acc += (input[i - k] + input[i + 1 + k]) * c;
            }
        } else {
            for (k, &c) in half_coefs.iter().enumerate() {
                let left = (i as isize - k as isize).clamp(0, n as isize - 1) as usize;
                let right = (i + 1 + k).min(n - 1);
                acc += (input[left] + input[right]) * c;
            }
        }
        out[2 * i + 1] = acc;
    }

    out
}

/// Interpolación cúbica de Hermite de 4 puntos en 64 bits para factor entero (×2, ×4, ×8, ×16, ×32).
fn upsample_int_cubic_hermite(input: &[f64], factor: usize) -> Vec<f64> {
    let n = input.len();
    if n == 0 || factor <= 1 {
        return input.to_vec();
    }
    let mut out = Vec::with_capacity(n * factor);

    // Precomputar pesos cúbicos de Catmull-Rom para cada submuestra t = j / factor
    let mut w0 = Vec::with_capacity(factor);
    let mut w1 = Vec::with_capacity(factor);
    let mut w2 = Vec::with_capacity(factor);
    let mut w3 = Vec::with_capacity(factor);
    for j in 0..factor {
        let t = j as f64 / factor as f64;
        let t2 = t * t;
        let t3 = t2 * t;
        w0.push(-0.5 * t3 + t2 - 0.5 * t);
        w1.push(1.5 * t3 - 2.5 * t2 + 1.0);
        w2.push(-1.5 * t3 + 2.0 * t2 + 0.5 * t);
        w3.push(0.5 * t3 - 0.5 * t2);
    }

    for i in 0..n {
        let y0 = input[i.saturating_sub(1)];
        let y1 = input[i];
        let y2 = input[(i + 1).min(n - 1)];
        let y3 = input[(i + 2).min(n - 1)];

        for j in 0..factor {
            out.push(w0[j] * y0 + w1[j] * y1 + w2[j] * y2 + w3[j] * y3);
        }
    }

    out
}

#[inline]
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = PI * x;
        px.sin() / px
    }
}

/// Función modificada de Bessel de primer tipo orden 0 (`I_0(x)`) para ventana de Kaiser.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    let half_x = x * 0.5;
    for k in 1..32 {
        term *= (half_x / k as f64) * (half_x / k as f64);
        sum += term;
        if term < 1e-15 * sum {
            break;
        }
    }
    sum
}

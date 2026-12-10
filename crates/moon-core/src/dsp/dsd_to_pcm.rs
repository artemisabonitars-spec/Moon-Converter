use crate::dsp::resampler::resample_sinc_kaiser;
use crate::types::FilterPhase;
use rayon::prelude::*;
use std::f64::consts::PI;

/// Decimador de alta calidad DSD (1-bit MSB-first) -> PCM `f64` (ej. 88.2 kHz / 176.4 kHz / 44.1 kHz).
///
/// Emplea una tabla de búsqueda por byte (`256` entradas × grupos de 8 bits) para la primera etapa
/// de decimación ×8 (ej. 2.8224 MHz -> 352.8 kHz), logrando una velocidad ~8× superior a la convolución
/// bit a bit, seguida de decimación FIR de 64 bits hasta la frecuencia PCM objetivo.
pub fn dsd_planar_msb_to_pcm(
    dsd_channels_msb: &[Vec<u8>],
    dsd_sample_rate: u32,
    target_pcm_rate: u32,
    gain_db: f64,
) -> Vec<Vec<f64>> {
    let gain = 10.0_f64.powf(gain_db / 20.0);

    dsd_channels_msb
        .par_iter()
        .map(|bytes| dsd_channel_to_pcm(bytes, dsd_sample_rate, target_pcm_rate, gain))
        .collect()
}

fn dsd_channel_to_pcm(
    dsd_bytes_msb: &[u8],
    dsd_sample_rate: u32,
    target_pcm_rate: u32,
    gain: f64,
) -> Vec<f64> {
    if dsd_bytes_msb.is_empty() || dsd_sample_rate == 0 || target_pcm_rate == 0 {
        return Vec::new();
    }

    // Etapa 1 (×8): filtro FIR de 192 taps (24 bytes DSD, >110 dB de rechazo ultrasónico)
    // evaluado mediante 24 tablas LUT de 256 entradas (8× más rápido que bit a bit).
    const BYTES_WIN: usize = 24;
    let fir = design_lowpass_fir(BYTES_WIN * 8, 0.028, 10.5);
    let mut lut = [[0.0_f64; 256]; BYTES_WIN];
    for byte_slot in 0..BYTES_WIN {
        for val in 0..256usize {
            let mut sum = 0.0;
            for bit in 0..8 {
                let b = if ((val >> (7 - bit)) & 1) != 0 {
                    1.0
                } else {
                    -1.0
                };
                sum += b * fir[byte_slot * 8 + bit];
            }
            lut[byte_slot][val] = sum;
        }
    }

    let n = dsd_bytes_msb.len();
    let mut stage1 = Vec::with_capacity(n);
    for i in 0..n {
        let mut acc = 0.0;
        if i + BYTES_WIN <= n {
            let slice = &dsd_bytes_msb[i..i + BYTES_WIN];
            for slot in 0..BYTES_WIN {
                acc += lut[slot][slice[slot] as usize];
            }
        } else {
            for slot in 0..BYTES_WIN {
                let idx = (i + slot).min(n - 1);
                acc += lut[slot][dsd_bytes_msb[idx] as usize];
            }
        }
        stage1.push(acc);
    }
    let mut cur_rate = dsd_sample_rate / 8; // 352.8 kHz para DSD64, 705.6 kHz para DSD128...
    let mut signal = stage1;

    // Etapas de decimación ×2 con filtro pasa-bajos de 63 taps (>105 dB rechazo) mientras cur_rate / 2 >= target_pcm_rate
    let dec2_fir = design_lowpass_fir(63, 0.21, 10.5);
    while cur_rate.is_multiple_of(2) && (cur_rate / 2) >= target_pcm_rate {
        signal = decimate_2x_fir(&signal, &dec2_fir);
        cur_rate /= 2;
    }

    // Si aún queda diferencia racional (ej. 88.2 kHz -> 48 kHz o 96 kHz), usar sinc Kaiser
    if cur_rate != target_pcm_rate {
        signal = resample_sinc_kaiser(&signal, cur_rate, target_pcm_rate, FilterPhase::Linear);
    }

    // Aplicar ganancia (estándar SACD suele requerir +6 dB al pasar DSD -> PCM para igualar 0 dBFS)
    if (gain - 1.0).abs() > 1e-6 {
        for s in &mut signal {
            *s = (*s * gain).clamp(-1.0, 1.0);
        }
    }

    signal
}

fn decimate_2x_fir(input: &[f64], kernel: &[f64]) -> Vec<f64> {
    let n = input.len();
    let half = kernel.len() / 2;
    let out_len = n / 2;
    let mut out = vec![0.0_f64; out_len];

    for (i, sample) in out.iter_mut().enumerate() {
        let center = i * 2;
        let base = center as isize - half as isize;
        let mut acc = 0.0;
        if base >= 0 && (base as usize + kernel.len()) <= n {
            let s = &input[base as usize..base as usize + kernel.len()];
            for (a, b) in s.iter().zip(kernel.iter()) {
                acc += a * b;
            }
        } else {
            for (k, &c) in kernel.iter().enumerate() {
                let idx = (base + k as isize).clamp(0, n as isize - 1) as usize;
                acc += input[idx] * c;
            }
        }
        *sample = acc;
    }

    out
}

fn design_lowpass_fir(taps: usize, cutoff: f64, beta: f64) -> Vec<f64> {
    let mid = (taps - 1) as f64 / 2.0;
    let inv_i0 = 1.0 / bessel_i0(beta);
    let mut h = vec![0.0_f64; taps];
    let mut sum = 0.0;
    for (i, val) in h.iter_mut().enumerate() {
        let x = i as f64 - mid;
        let r = if mid > 0.0 { x / mid } else { 0.0 };
        let w = bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) * inv_i0;
        let v = if x.abs() < 1e-12 {
            2.0 * cutoff * w
        } else {
            let px = 2.0 * PI * cutoff * x;
            (px.sin() / (PI * x)) * w
        };
        *val = v;
        sum += v;
    }
    if sum.abs() > 1e-12 {
        for v in &mut h {
            *v /= sum;
        }
    }
    h
}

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

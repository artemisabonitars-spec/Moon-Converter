pub mod dsd_to_pcm;
pub mod resampler;
pub mod sdm;

use crate::error::MoonResult;
use crate::types::{FilterPhase, ModulatorType};
use rayon::prelude::*;
use resampler::upsample_channel;
use sdm::SigmaDeltaModulator;

/// Convierte audio PCM plano (`f64`, `[-1.0 .. 1.0]`) a canales DSD planos (MSB-first) en paralelo.
///
/// Cadena audiófila de 64 bits:
/// 1. Ganancia / nivel 0 dB SACD (`gain_db`, ej. -6 dB = 50% de modulación) + DC blocker opcional.
/// 2. Sobremuestreo multietapa de doble precisión (`Linear` o `Minimum` phase) hasta `target_dsd_rate`.
/// 3. Modulación Sigma-Delta de alto orden (3.º / 5.º CLANS / 7.º CRFB) -> bitstream 1-bit MSB-first.
pub fn pcm_to_dsd_planar_msb(
    pcm_channels: &[Vec<f64>],
    input_rate: u32,
    target_dsd_rate: u32,
    phase: FilterPhase,
    modulator: ModulatorType,
    gain_db: f64,
    dc_blocker: bool,
) -> MoonResult<Vec<Vec<u8>>> {
    let linear_gain = 10.0_f64.powf(gain_db / 20.0);

    let dsd_channels: Vec<Vec<u8>> = pcm_channels
        .par_iter()
        .map(|ch| {
            // 1. Aplicar ganancia y DC blocker suave (5 Hz) en 64 bits
            let mut conditioned = Vec::with_capacity(ch.len());
            if dc_blocker {
                let r = 1.0 - (2.0 * std::f64::consts::PI * 5.0 / input_rate as f64).min(0.05);
                let mut x_prev = 0.0_f64;
                let mut y_prev = 0.0_f64;
                for &s in ch {
                    let y = s - x_prev + r * y_prev;
                    x_prev = s;
                    y_prev = y;
                    conditioned.push(y * linear_gain);
                }
            } else {
                for &s in ch {
                    conditioned.push(s * linear_gain);
                }
            }

            // 2. Sobremuestreo de alta precisión en 64 bits hasta target_dsd_rate
            let upsampled = upsample_channel(&conditioned, input_rate, target_dsd_rate, phase);

            // 3. Modulación Sigma-Delta -> bytes DSD MSB-first
            let mut sdm = SigmaDeltaModulator::new(modulator);
            sdm.modulate_to_msb_bytes(&upsampled)
        })
        .collect();

    Ok(dsd_channels)
}

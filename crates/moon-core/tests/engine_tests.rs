use moon_core::dsd::DSD_SILENCE_BYTE;
use moon_core::dsd::dff::{DffReader, DffWriter};
use moon_core::dsd::dsf::DsfReader;
use moon_core::dsp::dsd_to_pcm::dsd_planar_msb_to_pcm;
use moon_core::dsp::pcm_to_dsd_planar_msb;
use moon_core::pcm::write_wav_file;
use moon_core::{
    AudioFormat, ConversionConfig, CoverArt, DsdRate, FilterPhase, ModulatorType, OutputFormat,
    SacdAreaKind, TrackMetadata, TrimConfig, TrimMode, analyze_track_waveform, convert_track,
    inspect_path, update_dsf_metadata_in_place,
};
use rustfft::{FftPlanner, num_complex::Complex};
use std::f64::consts::PI;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "moon_converter_test_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Calcula el SNR en banda audible (40 Hz - 20 kHz) usando ventana Blackman-Harris de 4 términos (-92 dB sidelobes,
/// piso de medición > 130 dB con tono coherente o ±7 bins) + FFT.
fn measure_sine_snr_db(signal: &[f64], sample_rate: u32, tone_hz: f64) -> f64 {
    let n = 16384usize.min(signal.len().next_power_of_two() / 2);
    let start = (signal.len() / 2).min(signal.len().saturating_sub(n));
    let slice = &signal[start..start + n];

    let mut buf: Vec<Complex<f64>> = slice
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let p = 2.0 * PI * i as f64 / n as f64;
            // Ventana Nuttall / Blackman-Harris 4-term (sidelobes < -98 dB)
            let w = 0.355768
                - 0.487396 * p.cos()
                + 0.144232 * (2.0 * p).cos()
                - 0.012604 * (3.0 * p).cos();
            Complex::new(x * w, 0.0)
        })
        .collect();

    let mut planner = FftPlanner::<f64>::new();
    planner.plan_fft_forward(n).process(&mut buf);

    let bin_hz = sample_rate as f64 / n as f64;
    let tone_bin = (tone_hz / bin_hz).round() as usize;
    let max_bin = ((20_000.0 / bin_hz) as usize).min(n / 2 - 1);
    let min_bin = ((40.0 / bin_hz) as usize).max(4);

    let mut sig_pow = 0.0;
    let mut noise_pow = 0.0;
    let mut worst_bin = 0usize;
    let mut worst_pow = 0.0_f64;

    for (b, c) in buf.iter().enumerate().take(max_bin + 1).skip(min_bin) {
        let p = c.norm_sqr();
        if b.abs_diff(tone_bin) <= 7 {
            sig_pow += p;
        } else {
            noise_pow += p;
            if p > worst_pow {
                worst_pow = p;
                worst_bin = b;
            }
        }
    }

    eprintln!(
        "  [FFT] worst noise bin = {:.1} Hz ({:.1} dB rel tone)",
        worst_bin as f64 * bin_hz,
        10.0 * (worst_pow / sig_pow.max(1e-30)).log10()
    );

    10.0 * (sig_pow / noise_pow.max(1e-30)).log10()
}

#[test]
fn dff_to_dsf_and_back_is_bit_exact_with_metadata() {
    let dir = temp_dir("dff_dsf");
    let dff_path = dir.join("sample.dff");

    // Crear un DFF estéreo DSD64 con patrón determinista no trivial
    let bytes_per_ch = 20_000usize;
    let mut ch0 = Vec::with_capacity(bytes_per_ch);
    let mut ch1 = Vec::with_capacity(bytes_per_ch);
    for i in 0..bytes_per_ch {
        ch0.push(((i * 37 + 13) & 0xFF) as u8);
        ch1.push(((i * 91 + 7) & 0xFF) as u8);
    }

    let orig_meta = TrackMetadata {
        title: "Claro de Luna".into(),
        artist: "Debussy".into(),
        album: "Nocturnos Hi-Res".into(),
        album_artist: "Debussy".into(),
        track_number: Some(3),
        total_tracks: Some(8),
        disc_number: Some(1),
        total_discs: Some(1),
        year: Some(2025),
        genre: "Classical".into(),
        composer: "Claude Debussy".into(),
        comment: "Master DSD64".into(),
        cover: Some(CoverArt {
            mime_type: "image/png".into(),
            data_base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=".into(),
        }),
    };

    {
        let mut w = DffWriter::create(&dff_path, 2, 2_822_400).unwrap();
        w.write_planar_msb(&[&ch0, &ch1]).unwrap();
        w.finish(Some(&orig_meta)).unwrap();
    }

    // 1. Inspeccionar DFF
    let tracks = inspect_path(&dff_path).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].format, AudioFormat::Dff);
    assert_eq!(tracks[0].sample_rate, 2_822_400);
    assert_eq!(tracks[0].metadata.title, "Claro de Luna");
    assert_eq!(tracks[0].metadata.artist, "Debussy");

    // 2. Convertir DFF -> DSF lossless
    let cfg_dsf = ConversionConfig {
        output_format: OutputFormat::Dsf,
        dsd_rate: DsdRate::Direct,
        output_dir: Some(dir.clone()),
        ..ConversionConfig::default()
    };
    let cancel = AtomicBool::new(false);
    let dsf_path = convert_track(
        &tracks[0],
        &orig_meta,
        &TrimConfig::default(),
        &cfg_dsf,
        &cancel,
        |_| {},
    )
    .unwrap();

    // 3. Verificar DSF bit-exacto + metadatos + portada
    let mut dsf_reader = DsfReader::open(&dsf_path).unwrap();
    assert_eq!(dsf_reader.header.channels, 2);
    assert_eq!(dsf_reader.header.sample_rate, 2_822_400);
    assert_eq!(dsf_reader.header.sample_count, (bytes_per_ch as u64) * 8);
    assert_eq!(dsf_reader.metadata.title, "Claro de Luna");
    assert_eq!(dsf_reader.metadata.album, "Nocturnos Hi-Res");
    assert_eq!(dsf_reader.metadata.track_number, Some(3));
    assert_eq!(dsf_reader.metadata.year, Some(2025));
    assert!(dsf_reader.metadata.cover.is_some());

    let read_planar = dsf_reader.read_planar_msb(0, bytes_per_ch).unwrap();
    assert_eq!(read_planar[0], ch0);
    assert_eq!(read_planar[1], ch1);

    // 4. Editar metadatos ID3v2 in-place sin alterar audio
    let mut updated_meta = orig_meta.clone();
    updated_meta.title = "Claro de Luna (Remaster)".into();
    update_dsf_metadata_in_place(&dsf_path, &updated_meta).unwrap();

    let mut dsf_reader2 = DsfReader::open(&dsf_path).unwrap();
    assert_eq!(dsf_reader2.metadata.title, "Claro de Luna (Remaster)");
    let read_planar2 = dsf_reader2.read_planar_msb(0, bytes_per_ch).unwrap();
    assert_eq!(read_planar2[0], ch0);
    assert_eq!(read_planar2[1], ch1);

    // 5. Convertir DSF -> DFF de regreso y verificar bit-exactitud
    let dsf_tracks = inspect_path(&dsf_path).unwrap();
    let cfg_dff = ConversionConfig {
        output_format: OutputFormat::Dff,
        dsd_rate: DsdRate::Direct,
        output_dir: Some(dir.join("back")),
        ..ConversionConfig::default()
    };
    let dff_back = convert_track(
        &dsf_tracks[0],
        &updated_meta,
        &TrimConfig::default(),
        &cfg_dff,
        &cancel,
        |_| {},
    )
    .unwrap();
    let mut dff_reader = DffReader::open(&dff_back).unwrap();
    let back_planar = dff_reader.read_planar_msb(0, bytes_per_ch).unwrap();
    assert_eq!(back_planar[0], ch0);
    assert_eq!(back_planar[1], ch1);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pcm_to_dsd_modulators_achieve_audiophile_snr() {
    let sr = 44_100u32;
    let frames = sr as usize; // 1 segundo completo
    let tone_hz = 186.0 * 88_200.0 / 16384.0; // Tono coherente exacto (~1001.3 Hz) para medición >140 dB
    let sine: Vec<f64> = (0..frames)
        .map(|i| 0.95 * (2.0 * PI * tone_hz * i as f64 / sr as f64).sin())
        .collect();

    for (modulator, phase, min_snr_db) in [
        (ModulatorType::Fast3rd, FilterPhase::Linear, 85.0),
        (ModulatorType::Clans5th, FilterPhase::Linear, 100.0),
        (ModulatorType::Clans5th, FilterPhase::Minimum, 100.0),
        (ModulatorType::Crfb7th, FilterPhase::Linear, 100.0),
    ] {
        let dsd = pcm_to_dsd_planar_msb(
            &[sine.clone()],
            sr,
            2_822_400,
            phase,
            modulator,
            -6.0,
            true,
        )
        .unwrap();
        assert_eq!(dsd[0].len(), 2_822_400 / 8);

        // Decimar a 88.2 kHz y medir SNR en banda audible (40 Hz - 20 kHz)
        let pcm_back = dsd_planar_msb_to_pcm(&dsd, 2_822_400, 88_200, 6.0);
        let snr = measure_sine_snr_db(&pcm_back[0], 88_200, tone_hz);
        eprintln!("Modulador {modulator:?} ({phase:?}) DSD64 SNR = {snr:.2} dB");
        assert!(
            snr >= min_snr_db,
            "SNR demasiado bajo para {modulator:?}/{phase:?}: {snr:.2} dB < {min_snr_db} dB"
        );
    }

    // Probar también familia 48 kHz -> DSD64 (cambio de familia 48k -> 2.8224 MHz)
    let sr48 = 48_000u32;
    let sine48: Vec<f64> = (0..sr48 as usize)
        .map(|i| 0.95 * (2.0 * PI * tone_hz * i as f64 / sr48 as f64).sin())
        .collect();
    let dsd48 = pcm_to_dsd_planar_msb(
        &[sine48],
        sr48,
        2_822_400,
        FilterPhase::Linear,
        ModulatorType::Clans5th,
        -6.0,
        true,
    )
    .unwrap();
    let pcm_back48 = dsd_planar_msb_to_pcm(&dsd48, 2_822_400, 88_200, 6.0);
    let snr48 = measure_sine_snr_db(&pcm_back48[0], 88_200, tone_hz);
    eprintln!("48 kHz -> DSD64 (Clans5th) SNR = {snr48:.2} dB");
    assert!(snr48 >= 90.0, "SNR 48kHz->DSD64 insuficiente: {snr48:.2} dB");
}

#[test]
fn silence_detection_and_trimming_works_for_pcm_and_dsd() {
    let dir = temp_dir("silence_trim");
    let wav_path = dir.join("leading_silence.wav");
    let sr = 44_100u32;

    // 600 ms de silencio + 600 ms de tono a 1 kHz (-6 dBFS)
    let silent_frames = (sr as f64 * 0.6) as usize;
    let tone_frames = (sr as f64 * 0.6) as usize;
    let mut ch = vec![0.0_f64; silent_frames + tone_frames];
    for i in 0..tone_frames {
        ch[silent_frames + i] = 0.5 * (2.0 * PI * 1000.0 * i as f64 / sr as f64).sin();
    }
    write_wav_file(&wav_path, &[ch.clone(), ch], sr, 24).unwrap();

    let tracks = inspect_path(&wav_path).unwrap();
    let wf = analyze_track_waveform(&tracks[0], 0.0, None, 240, -50.0, 30.0).unwrap();
    assert!(
        (wf.auto_start_ms - 570.0).abs() < 40.0,
        "Silencio PCM detectado fuera de rango: {:.1} ms",
        wf.auto_start_ms
    );

    // Convertir WAV a DSF aplicando recorte automático de silencio
    let cfg = ConversionConfig {
        output_format: OutputFormat::Dsf,
        dsd_rate: DsdRate::Dsd64,
        output_dir: Some(dir.clone()),
        ..ConversionConfig::default()
    };
    let trim = TrimConfig {
        enabled: true,
        mode: TrimMode::Auto,
        threshold_db: -50.0,
        pre_roll_ms: 30.0,
        ..TrimConfig::default()
    };
    let cancel = AtomicBool::new(false);
    let dsf_out = convert_track(&tracks[0], &tracks[0].metadata, &trim, &cfg, &cancel, |_| {})
        .unwrap();

    let dsf_reader = DsfReader::open(&dsf_out).unwrap();
    let dur_ms = dsf_reader.header.duration_ms();
    // Debería medir ~630 ms (600 ms tono + 30 ms pre-roll), no 1200 ms
    assert!(
        (dur_ms - 630.0).abs() < 60.0,
        "Duración DSF recortada inesperada: {dur_ms:.1} ms"
    );

    // Ahora crear un DFF con 500 ms de silencio DSD (`0x69`) + 500 ms de tono DSD y recortar manualmente
    let dff_path = dir.join("dsd_silent.dff");
    let dsd_sr = 2_822_400u32;
    let half_sec_bytes = (dsd_sr / 8 / 2) as usize;
    let tone_pcm: Vec<f64> = (0..(sr / 2) as usize)
        .map(|i| 0.5 * (2.0 * PI * 1000.0 * i as f64 / sr as f64).sin())
        .collect();
    let tone_dsd = pcm_to_dsd_planar_msb(
        &[tone_pcm],
        sr,
        dsd_sr,
        FilterPhase::Linear,
        ModulatorType::Fast3rd,
        -6.0,
        true,
    )
    .unwrap();
    let mut full_ch = vec![DSD_SILENCE_BYTE; half_sec_bytes];
    full_ch.extend_from_slice(&tone_dsd[0]);

    {
        let mut w = DffWriter::create(&dff_path, 2, dsd_sr).unwrap();
        w.write_planar_msb(&[&full_ch, &full_ch]).unwrap();
        w.finish(None).unwrap();
    }

    let dff_tracks = inspect_path(&dff_path).unwrap();
    let dsd_wf = analyze_track_waveform(&dff_tracks[0], 0.0, None, 200, -45.0, 20.0).unwrap();
    assert!(
        (dsd_wf.auto_start_ms - 480.0).abs() < 60.0,
        "Silencio DSD detectado fuera de rango: {:.1} ms",
        dsd_wf.auto_start_ms
    );

    // Recorte manual exacto en 400 ms sobre DFF -> DSF
    let manual_trim = TrimConfig {
        enabled: true,
        mode: TrimMode::Manual,
        start_ms: 400.0,
        end_ms: None,
        ..TrimConfig::default()
    };
    let dsf_trimmed = convert_track(
        &dff_tracks[0],
        &dff_tracks[0].metadata,
        &manual_trim,
        &ConversionConfig {
            output_format: OutputFormat::Dsf,
            dsd_rate: DsdRate::Direct,
            output_dir: Some(dir.join("manual")),
            ..ConversionConfig::default()
        },
        &cancel,
        |_| {},
    )
    .unwrap();
    let trimmed_reader = DsfReader::open(&dsf_trimmed).unwrap();
    assert!((trimmed_reader.header.duration_ms() - 600.0).abs() < 15.0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sacd_iso_parsing_and_lossless_extraction_works() {
    let dir = temp_dir("sacd_iso");
    let iso_path = dir.join("test_album.iso");

    // Construir una imagen SACD ISO sintética conforme al estándar Scarlet Book (sectores de 2048 bytes)
    let total_sectors = 540usize;
    let mut img = vec![0u8; total_sectors * 2048];

    // Sector 510: SACDMTOC
    let mtoc = &mut img[510 * 2048..511 * 2048];
    mtoc[0..8].copy_from_slice(b"SACDMTOC");
    mtoc[8] = 1;
    mtoc[9] = 20;
    mtoc[16..18].copy_from_slice(&1u16.to_be_bytes()); // album_set_size
    mtoc[18..20].copy_from_slice(&1u16.to_be_bytes()); // album_seq_num
    mtoc[42..44].copy_from_slice(&13u16.to_be_bytes()); // Jazz
    mtoc[64..68].copy_from_slice(&512u32.to_be_bytes()); // area_1_toc_1_start
    mtoc[84..86].copy_from_slice(&5u16.to_be_bytes()); // area_1_toc_size (5 sectores: 512..516)
    mtoc[120..122].copy_from_slice(&2024u16.to_be_bytes()); // year
    mtoc[138] = 1; // UTF-8/ASCII

    // Sector 511: SACDText
    let mtext = &mut img[511 * 2048..512 * 2048];
    mtext[0..8].copy_from_slice(b"SACDText");
    mtext[16..18].copy_from_slice(&64u16.to_be_bytes()); // album_title offset
    mtext[18..20].copy_from_slice(&128u16.to_be_bytes()); // album_artist offset
    let album_bytes = b"Moonlight Sessions\0";
    mtext[64..64 + album_bytes.len()].copy_from_slice(album_bytes);
    let artist_bytes = b"Quartet Noir\0";
    mtext[128..128 + artist_bytes.len()].copy_from_slice(artist_bytes);

    // Sector 512: TWOCHTOC (Area 1 Stereo, 1 pista DSD sin comprimir)
    let atoc = &mut img[512 * 2048..513 * 2048];
    atoc[0..8].copy_from_slice(b"TWOCHTOC");
    atoc[20] = 0x04; // 2.8224 MHz
    atoc[21] = 0x02; // DSD 3-in-14
    atoc[32] = 2; // 2 canales
    atoc[69] = 1; // 1 pista (offset real Scarlet Book = 69)
    atoc[90] = 1; // charset

    // Sector 513: SACDTRL1 (start LSN = 520, length = 14 sectores)
    let trl1 = &mut img[513 * 2048..514 * 2048];
    trl1[0..8].copy_from_slice(b"SACDTRL1");
    trl1[8..12].copy_from_slice(&520u32.to_be_bytes());
    trl1[8 + 255 * 4..8 + 255 * 4 + 4].copy_from_slice(&14u32.to_be_bytes());

    // Sector 514: SACDTRL2 (duración 0m 0s 3f = 40 ms)
    let trl2 = &mut img[514 * 2048..515 * 2048];
    trl2[0..8].copy_from_slice(b"SACDTRL2");
    let dur_off = 8 + 255 * 4;
    trl2[dur_off] = 0;
    trl2[dur_off + 1] = 0;
    trl2[dur_off + 2] = 3;

    // Sector 515: SACDTTxt (título de pista 1)
    let ttxt = &mut img[515 * 2048..516 * 2048];
    ttxt[0..8].copy_from_slice(b"SACDTTxt");
    ttxt[8..10].copy_from_slice(&600u16.to_be_bytes());
    ttxt[600] = 1; // 1 item
    ttxt[604] = 0x01; // Title
    ttxt[605] = 0;
    let t_title = b"Blue Horizon\0";
    ttxt[606..606 + t_title.len()].copy_from_slice(t_title);

    // Sectores de audio 520..534 (14 sectores × 2016 bytes = 28224 bytes interleaved = 14112 bytes/canal)
    let mut expected_ch0 = Vec::new();
    let mut expected_ch1 = Vec::new();
    for s_idx in 0..14u32 {
        let sec = &mut img[(520 + s_idx as usize) * 2048..(521 + s_idx as usize) * 2048];
        // Header: packet_info_count = 1 (bits 7..5), frame_info_count = 1 (bits 4..2), dst = 0
        sec[0] = (1 << 5) | (1 << 2);
        // Packet 0: frame_start = 1, data_type = 2 (audio), length = 2016
        let pkt_word: u16 = (1 << 15) | (2 << 11) | 2016;
        sec[1..3].copy_from_slice(&pkt_word.to_be_bytes());
        // Frame info (3 bytes): 00:00:00
        // Payload comienza en offset 1 + 2 + 3 = 6
        for i in 0..1008usize {
            let b0 = ((s_idx as usize * 17 + i * 3) & 0xFF) as u8;
            let b1 = ((s_idx as usize * 29 + i * 5 + 1) & 0xFF) as u8;
            sec[6 + i * 2] = b0;
            sec[6 + i * 2 + 1] = b1;
            expected_ch0.push(b0);
            expected_ch1.push(b1);
        }
    }

    File::create(&iso_path).unwrap().write_all(&img).unwrap();

    // Inspeccionar ISO
    let tracks = inspect_path(&iso_path).unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].format, AudioFormat::SacdIso);
    assert_eq!(tracks[0].sacd_area, Some(SacdAreaKind::Stereo));
    assert_eq!(tracks[0].metadata.title, "Blue Horizon");
    assert_eq!(tracks[0].metadata.album, "Moonlight Sessions");
    assert_eq!(tracks[0].metadata.artist, "Quartet Noir");
    assert_eq!(tracks[0].metadata.year, Some(2024));
    assert_eq!(tracks[0].metadata.genre, "Jazz");

    // Extraer a DSF sin pérdida
    let cancel = AtomicBool::new(false);
    let cfg = ConversionConfig {
        output_format: OutputFormat::Dsf,
        dsd_rate: DsdRate::Direct,
        output_dir: Some(dir.join("extracted")),
        create_album_subfolder: true,
        ..ConversionConfig::default()
    };
    let dsf_out = convert_track(&tracks[0], &tracks[0].metadata, &TrimConfig::default(), &cfg, &cancel, |_| {})
        .unwrap();

    let mut dsf = DsfReader::open(&dsf_out).unwrap();
    assert_eq!(dsf.metadata.title, "Blue Horizon");
    assert_eq!(dsf.metadata.album, "Moonlight Sessions");
    assert_eq!(dsf.header.sample_count, (expected_ch0.len() as u64) * 8);
    let got = dsf.read_planar_msb(0, expected_ch0.len()).unwrap();
    assert_eq!(got[0], expected_ch0);
    assert_eq!(got[1], expected_ch1);

    let _ = std::fs::remove_dir_all(&dir);
}

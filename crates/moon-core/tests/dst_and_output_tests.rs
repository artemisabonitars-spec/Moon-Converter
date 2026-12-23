//! Fuentes comprimidas en DST (DFF y SACD ISO) y nombres de salida que ya existen.

use moon_core::dsd::dff::{DffReader, DffWriter};
use moon_core::dsd::dsf::DsfReader;
use moon_core::dsd::dst::DstDecoder;
use moon_core::{
    ConversionConfig, MoonError, OutputFormat, TrackMetadata, TrimConfig, convert_track,
    inspect_path,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Frames de un codificador ajeno (crate `scarletbook` 1.4.0, señal sintética). Llevan el mismo
/// audio; el segundo, repartido en segmentos.
const FRAME_O128: &[u8] = include_bytes!("data/dst_2ch_o128.bin");
const FRAME_SEGMENTED: &[u8] = include_bytes!("data/dst_2ch_segmented.bin");
const REFERENCE_FNV: u64 = 0xf16c_da0f_5dfc_56e3;

const SR: u32 = 2_822_400;
const FRAME_BYTES: usize = 4_704;
const SECTOR: usize = 2048;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("moon_converter_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fnv(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Audio de referencia (L R L R…) de los dos frames comprimidos.
fn reference_audio() -> Vec<u8> {
    let audio = DstDecoder::new(2, SR).unwrap().decode_frame(FRAME_O128).unwrap();
    assert_eq!(fnv(&audio), REFERENCE_FNV);
    audio
}

/// Audio cualquiera y su frame DST «sin comprimir» (un byte a 0 y los datos).
fn plain_frame(seed: usize, channels: usize) -> (Vec<u8>, Vec<u8>) {
    let audio: Vec<u8> = (0..FRAME_BYTES * channels)
        .map(|i| (i * 37 + seed * 101 + (i >> 8)) as u8)
        .collect();
    let mut frame = vec![0u8];
    frame.extend_from_slice(&audio);
    (audio, frame)
}

fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend_from_slice(&(body.len() as u64).to_be_bytes());
    out.extend_from_slice(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
    out
}

fn write_dst_dff(path: &Path, frames: &[&[u8]]) {
    let mut prop = b"SND ".to_vec();
    prop.extend(chunk(b"FS  ", &SR.to_be_bytes()));
    prop.extend(chunk(b"CHNL", b"\0\x02SLFTSRGT"));
    prop.extend(chunk(b"CMPR", b"DST \x0bDST Encoded"));
    let mut frte = (frames.len() as u32).to_be_bytes().to_vec();
    frte.extend_from_slice(&75u16.to_be_bytes());
    let mut dst = chunk(b"FRTE", &frte);
    for frame in frames {
        dst.extend(chunk(b"DSTF", frame));
    }
    let mut form = b"DSD ".to_vec();
    form.extend(chunk(b"PROP", &prop));
    form.extend(chunk(b"DST ", &dst));
    std::fs::write(path, chunk(b"FRM8", &form)).unwrap();
}

fn timecode(n: u32) -> [u8; 3] {
    [(n / 4_500) as u8, (n / 75 % 60) as u8, (n % 75) as u8]
}

/// SACD ISO con los frames seguidos, como en un disco: un sector puede llevar el final de uno y
/// el principio del siguiente. `tracks` = (primer frame, cuántos).
///
/// La tabla de sectores abarca lo que en un disco: la pista empieza en un sector que aún lleva
/// audio de la anterior y acaba justo antes del que comparte con la siguiente.
fn write_dst_iso(path: &Path, channels: u8, frames: &[&[u8]], tracks: &[(usize, usize)]) {
    const AUDIO_LSN: usize = 520;
    let mut audio: Vec<[u8; SECTOR]> = Vec::new();
    let mut starts = vec![0usize; frames.len() + 1];
    let (mut f, mut off) = (0usize, 0usize);
    while f < frames.len() {
        let mut packets = Vec::new();
        let mut space = SECTOR - 1;
        while f < frames.len() && space > 64 && packets.len() < 7 {
            let cost = if off == 0 { 6 } else { 2 };
            let take = (space - cost).min(frames[f].len() - off);
            if off == 0 {
                starts[f] = audio.len();
            }
            packets.push((f, off, take));
            space -= cost + take;
            off += take;
            if off == frames[f].len() {
                f += 1;
                off = 0;
            }
        }
        let started: Vec<usize> = packets.iter().filter(|p| p.1 == 0).map(|p| p.0).collect();
        let mut sec = vec![(packets.len() << 5 | started.len() << 2 | 1) as u8];
        for &(_, off, take) in &packets {
            let word = u16::from(off == 0) << 15 | 2 << 11 | take as u16;
            sec.extend_from_slice(&word.to_be_bytes());
        }
        for &n in &started {
            sec.extend_from_slice(&timecode(n as u32));
            sec.push(0);
        }
        for &(n, off, take) in &packets {
            sec.extend_from_slice(&frames[n][off..off + take]);
        }
        sec.resize(SECTOR, 0);
        audio.push(sec.try_into().unwrap());
    }
    starts[frames.len()] = audio.len();

    let mut img = vec![0u8; AUDIO_LSN * SECTOR];
    let mut put = |lsn: usize, at: usize, bytes: &[u8]| {
        img[lsn * SECTOR + at..][..bytes.len()].copy_from_slice(bytes);
    };
    put(510, 0, b"SACDMTOC");
    put(510, 64, &512u32.to_be_bytes());
    put(510, 84, &3u16.to_be_bytes());
    put(512, 0, if channels == 2 { b"TWOCHTOC" } else { b"MULCHTOC" });
    put(512, 20, &[0x04, 0x00]); // DSD64, DST
    put(512, 32, &[channels]);
    put(512, 69, &[tracks.len() as u8]);
    put(513, 0, b"SACDTRL1");
    put(514, 0, b"SACDTRL2");
    for (i, &(first, count)) in tracks.iter().enumerate() {
        let start = starts[first.saturating_sub(1)];
        let len = starts[first + count] - start;
        let (at, len_at) = (8 + i * 4, 8 + 255 * 4 + i * 4);
        put(513, at, &((AUDIO_LSN + start) as u32).to_be_bytes());
        put(513, len_at, &(len as u32).to_be_bytes());
        put(514, at, &timecode(first as u32));
        put(514, len_at, &timecode(count as u32));
    }
    for sec in &audio {
        img.extend_from_slice(sec);
    }
    std::fs::write(path, img).unwrap();
}

fn config(dir: &Path, output_format: OutputFormat) -> ConversionConfig {
    ConversionConfig {
        output_format,
        output_dir: Some(dir.to_path_buf()),
        create_album_subfolder: false,
        ..ConversionConfig::default()
    }
}

fn convert(source: &moon_core::TrackSourceInfo, cfg: &ConversionConfig) -> Result<PathBuf, MoonError> {
    let cancel = AtomicBool::new(false);
    convert_track(source, &source.metadata, &TrimConfig::default(), cfg, &cancel, |_| {})
}

/// Todo el audio de un DSF, intercalado por canal.
fn dsf_audio(path: &Path) -> Vec<u8> {
    let mut dsf = DsfReader::open(path).unwrap();
    let n = dsf.header.bytes_per_channel() as usize;
    let planar = dsf.read_planar_msb(0, n).unwrap();
    (0..n).flat_map(|i| planar.iter().map(move |ch| ch[i])).collect()
}

fn write_raw_dff(path: &Path, seed: usize) -> Vec<u8> {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let (audio, _) = plain_frame(seed, 2);
    let mut w = DffWriter::create(path, 2, SR).unwrap();
    w.write_interleaved_msb(&audio).unwrap();
    w.finish(None).unwrap();
    audio
}

#[test]
fn dst_frames_from_an_independent_encoder_decode_bit_exact() {
    let mut dec = DstDecoder::new(2, SR).unwrap();
    for frame in [FRAME_O128, FRAME_SEGMENTED] {
        assert_eq!(fnv(&dec.decode_frame(frame).unwrap()), REFERENCE_FNV);
    }
}

#[test]
fn corrupt_dst_frames_are_errors() {
    let mut dec = DstDecoder::new(2, SR).unwrap();
    for frame in [&[][..], &[0x00, 1, 2, 3], &[0xFF], &FRAME_O128[..40]] {
        assert!(dec.decode_frame(frame).is_err());
    }
}

#[test]
fn dst_dff_converts_to_the_original_audio() {
    let dir = temp_dir("dst_dff");
    let input = dir.join("comprimido.dff");
    let (plain, plain_dst) = plain_frame(1, 2);
    write_dst_dff(&input, &[FRAME_O128, &plain_dst, FRAME_SEGMENTED]);
    let expected = [reference_audio(), plain, reference_audio()].concat();

    let track = &inspect_path(&input).unwrap()[0];
    assert!(track.is_dst_compressed);
    let dsf = convert(track, &config(&dir.join("dsf"), OutputFormat::Dsf)).unwrap();
    assert!(dsf_audio(&dsf) == expected);

    let dff = convert(track, &config(&dir.join("dff"), OutputFormat::Dff)).unwrap();
    let mut dff = DffReader::open(&dff).unwrap();
    assert!(!dff.header.is_dst);
    assert!(dff.read_interleaved_msb(0, FRAME_BYTES * 9).unwrap() == expected);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dst_sacd_tracks_start_and_end_on_their_own_frames() {
    let dir = temp_dir("dst_iso");
    let iso = dir.join("disco.iso");
    let (a, a_dst) = plain_frame(1, 2);
    let (b, b_dst) = plain_frame(2, 2);
    write_dst_iso(
        &iso,
        2,
        &[FRAME_O128, &a_dst, FRAME_SEGMENTED, &b_dst, FRAME_O128],
        &[(0, 3), (3, 2)],
    );
    let tracks = inspect_path(&iso).unwrap();
    assert_eq!(tracks.len(), 2);
    let cfg = config(&dir.join("out"), OutputFormat::Dsf);
    let reference = reference_audio();
    let first = dsf_audio(&convert(&tracks[0], &cfg).unwrap());
    assert!(first == [reference.clone(), a, reference.clone()].concat());
    let second = dsf_audio(&convert(&tracks[1], &cfg).unwrap());
    assert!(second == [b, reference].concat());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dst_sacd_multichannel_5_0_keeps_its_five_channels() {
    let dir = temp_dir("dst_iso_5ch");
    let iso = dir.join("disco.iso");
    let (a, a_dst) = plain_frame(1, 5);
    write_dst_iso(&iso, 5, &[&a_dst], &[(0, 1)]);
    let tracks = inspect_path(&iso).unwrap();
    assert_eq!(tracks[0].channels, 5);
    let out = convert(&tracks[0], &config(&dir.join("out"), OutputFormat::Dsf)).unwrap();
    assert!(dsf_audio(&out) == a);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn corrupt_dst_track_fails_and_leaves_no_file() {
    let dir = temp_dir("dst_corrupt");
    let iso = dir.join("disco.iso");
    // El último frame también cuenta: antes se perdía sin avisar.
    write_dst_iso(&iso, 2, &[FRAME_O128, &[0xFF; 3000]], &[(0, 2)]);
    let out = dir.join("out");
    let track = &inspect_path(&iso).unwrap()[0];
    assert!(matches!(
        convert(track, &config(&out, OutputFormat::Dsf)),
        Err(MoonError::DstDecode(_))
    ));
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn existing_files_are_never_replaced() {
    let dir = temp_dir("no_replace");
    let input = dir.join("Tema.dff");
    let audio = write_raw_dff(&input, 1);
    let track = &inspect_path(&input).unwrap()[0];

    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("Tema.dsf"), b"otra cancion").unwrap();
    let cfg = config(&out, OutputFormat::Dsf);
    let second = convert(track, &cfg).unwrap();
    assert_eq!(second, out.join("Tema (2).dsf"));
    assert!(dsf_audio(&second) == audio);
    assert_eq!(convert(track, &cfg).unwrap(), out.join("Tema (3).dsf"));
    assert_eq!(std::fs::read(out.join("Tema.dsf")).unwrap(), b"otra cancion");

    // Sobre su propia carpeta: el original intacto y `_moon`, también la segunda vez.
    let original = std::fs::read(&input).unwrap();
    let same_dir = config(&dir, OutputFormat::Dff);
    assert_eq!(convert(track, &same_dir).unwrap(), dir.join("Tema_moon.dff"));
    assert_eq!(convert(track, &same_dir).unwrap(), dir.join("Tema_moon (2).dff"));
    assert_eq!(std::fs::read(&input).unwrap(), original);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn same_name_in_one_parallel_batch_keeps_every_track() {
    let dir = temp_dir("same_name_batch");
    let cfg = config(&dir.join("out"), OutputFormat::Dsf);
    let inputs: Vec<PathBuf> = (0..8).map(|i| dir.join(format!("cd{i}/01.dff"))).collect();
    let expected: Vec<Vec<u8>> =
        inputs.iter().enumerate().map(|(i, p)| write_raw_dff(p, i)).collect();
    let outputs: Vec<PathBuf> = std::thread::scope(|s| {
        let handles: Vec<_> = inputs
            .iter()
            .map(|p| s.spawn(|| convert(&inspect_path(p).unwrap()[0], &cfg).unwrap()))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (out, audio) in outputs.iter().zip(&expected) {
        assert!(&dsf_audio(out) == audio, "{}", out.display());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancelled_conversion_leaves_no_file() {
    let dir = temp_dir("cancelled");
    let input = dir.join("Tema.dff");
    write_raw_dff(&input, 1);
    let track = &inspect_path(&input).unwrap()[0];
    let out = dir.join("out");
    let cancel = AtomicBool::new(false);
    let res = convert_track(
        track,
        &TrackMetadata::default(),
        &TrimConfig::default(),
        &config(&out, OutputFormat::Dsf),
        &cancel,
        |_| cancel.store(true, std::sync::atomic::Ordering::Relaxed),
    );
    assert!(matches!(res, Err(MoonError::Cancelled)));
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

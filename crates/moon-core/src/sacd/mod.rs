use crate::dsd::dst::DstDecoder;
use crate::error::{MoonError, MoonResult};
use crate::types::{SacdAreaKind, TrackMetadata};
use encoding_rs::{SHIFT_JIS, UTF_16BE, WINDOWS_1252};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

const SACD_LSN_SIZE: usize = 2048;
const SACD_RAW_SECTOR_SIZE: usize = 2064;
const MASTER_TOC_LSN: u32 = 510;
const MASTER_TEXT_LSN: u32 = 511;

const FRAME_FORMAT_DST: u8 = 0;
const FRAME_FORMAT_DSD_3_IN_14: u8 = 2;
const FRAME_FORMAT_DSD_3_IN_16: u8 = 3;

const DATA_TYPE_AUDIO: u8 = 2;
/// Frames de audio por segundo en un SACD.
const FRAMES_PER_SECOND: u32 = 75;
/// Sectores que puede ocupar como mucho un frame (6 canales sin comprimir: 14).
const MAX_FRAME_SECTORS: u32 = 16;

/// Descriptor de una pista dentro de un área de un disco SACD ISO.
#[derive(Debug, Clone)]
pub struct SacdTrack {
    pub area: SacdAreaKind,
    /// Índice 1-based de la pista dentro del área.
    pub track_number: usize,
    pub total_tracks: usize,
    pub channels: u16,
    pub sample_rate: u32,
    pub is_dst: bool,
    pub frame_format: u8,
    pub start_lsn: u32,
    pub length_lsn: u32,
    /// Frames `[primero, fin)` de la pista en el tiempo del área, según `SACDTRL2`.
    pub frame_range: Option<(u32, u32)>,
    pub duration_ms: f64,
    pub metadata: TrackMetadata,
}

/// Área parseada dentro de un SACD ISO (Estéreo o Multicanal).
#[derive(Debug, Clone)]
pub struct SacdArea {
    pub kind: SacdAreaKind,
    pub channels: u16,
    pub sample_rate: u32,
    pub frame_format: u8,
    pub is_dst: bool,
    pub tracks: Vec<SacdTrack>,
}

/// Información global del disco SACD ISO.
#[derive(Debug, Clone)]
pub struct SacdDiscInfo {
    pub album_title: String,
    pub album_artist: String,
    pub disc_title: String,
    pub disc_artist: String,
    pub publisher: String,
    pub year: Option<i32>,
    pub genre: String,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub sector_size: usize,
    pub sector_header_offset: usize,
    pub areas: Vec<SacdArea>,
}

/// Lector nativo puro en Rust de imágenes SACD ISO (Scarlet Book, sectores 2048 y 2064 bytes).
pub struct SacdIsoReader {
    reader: BufReader<File>,
    pub info: SacdDiscInfo,
}

impl SacdIsoReader {
    pub fn open(path: &Path) -> MoonResult<Self> {
        let file = File::open(path)?;
        let mut reader = BufReader::with_capacity(512 * 1024, file);

        // Detectar automáticamente formato de sector (2048 estándar vs 2064 con cabecera de 12 bytes)
        let (sector_size, sector_header_offset) = detect_sector_layout(&mut reader)?;

        // Leer Master TOC (sector 510)
        let mtoc = read_sector(&mut reader, MASTER_TOC_LSN, sector_size, sector_header_offset)?;
        if &mtoc[0..8] != b"SACDMTOC" {
            return Err(MoonError::SacdIso(
                "El archivo ISO no contiene una firma SACDMTOC válida".into(),
            ));
        }

        let album_set_size = u16::from_be_bytes([mtoc[16], mtoc[17]]);
        let album_seq_num = u16::from_be_bytes([mtoc[18], mtoc[19]]);
        let area_1_toc_start = u32::from_be_bytes(mtoc[64..68].try_into().unwrap());
        let area_2_toc_start = u32::from_be_bytes(mtoc[72..76].try_into().unwrap());
        let area_1_toc_size = u16::from_be_bytes([mtoc[84], mtoc[85]]);
        let area_2_toc_size = u16::from_be_bytes([mtoc[86], mtoc[87]]);
        let disc_year = u16::from_be_bytes([mtoc[120], mtoc[121]]);
        let year = if (1900..=2100).contains(&disc_year) {
            Some(disc_year as i32)
        } else {
            None
        };
        let charset = mtoc[138]; // primer idioma charset
        let genre_code = u16::from_be_bytes([mtoc[42], mtoc[43]]);
        let genre = sacd_genre_name(genre_code).to_string();

        // Leer Master Text (sector 511)
        let mut album_title = String::new();
        let mut album_artist = String::new();
        let mut disc_title = String::new();
        let mut disc_artist = String::new();
        let mut publisher = String::new();

        if let Ok(mtext) =
            read_sector(&mut reader, MASTER_TEXT_LSN, sector_size, sector_header_offset)
        {
            if &mtext[0..8] == b"SACDText" {
                album_title = read_sacd_text_at(&mtext, u16::from_be_bytes([mtext[16], mtext[17]]), charset);
                album_artist = read_sacd_text_at(&mtext, u16::from_be_bytes([mtext[18], mtext[19]]), charset);
                publisher = read_sacd_text_at(&mtext, u16::from_be_bytes([mtext[20], mtext[21]]), charset);
                disc_title = read_sacd_text_at(&mtext, u16::from_be_bytes([mtext[32], mtext[33]]), charset);
                disc_artist = read_sacd_text_at(&mtext, u16::from_be_bytes([mtext[34], mtext[35]]), charset);
            }
        }

        let effective_album = if !album_title.is_empty() {
            album_title.clone()
        } else {
            disc_title.clone()
        };
        let effective_artist = if !album_artist.is_empty() {
            album_artist.clone()
        } else {
            disc_artist.clone()
        };

        let disc_number = if album_seq_num > 0 {
            Some(album_seq_num as u32)
        } else {
            None
        };
        let total_discs = if album_set_size > 0 {
            Some(album_set_size as u32)
        } else {
            None
        };

        // Parsear áreas (Estéreo y Multicanal)
        let mut areas = Vec::new();
        for &(start, size) in &[
            (area_1_toc_start, area_1_toc_size),
            (area_2_toc_start, area_2_toc_size),
        ] {
            if start > 0 && size > 0 {
                if let Ok(area) = parse_area(
                    &mut reader,
                    start,
                    size,
                    sector_size,
                    sector_header_offset,
                    &effective_album,
                    &effective_artist,
                    year,
                    &genre,
                    disc_number,
                    total_discs,
                ) {
                    if !area.tracks.is_empty() {
                        areas.push(area);
                    }
                }
            }
        }

        if areas.is_empty() {
            return Err(MoonError::SacdIso(
                "No se encontraron pistas de audio válidas en la imagen SACD ISO".into(),
            ));
        }

        Ok(Self {
            reader,
            info: SacdDiscInfo {
                album_title: effective_album,
                album_artist: effective_artist,
                disc_title,
                disc_artist,
                publisher,
                year,
                genre,
                disc_number,
                total_discs,
                sector_size,
                sector_header_offset,
                areas,
            },
        })
    }

    /// Encuentra una pista por área y número (1-based).
    pub fn find_track(&self, area: SacdAreaKind, track_number: usize) -> MoonResult<SacdTrack> {
        self.info
            .areas
            .iter()
            .find(|a| a.kind == area)
            .and_then(|a| a.tracks.iter().find(|t| t.track_number == track_number))
            .cloned()
            .ok_or_else(|| {
                MoonError::SacdIso(format!(
                    "No se encontró la pista {track_number} en el área {area:?}"
                ))
            })
    }

    /// Extrae bytes DSD intercalados (MSB-first) de una pista SACD por streaming mediante callback.
    /// Soporta tanto DSD sin comprimir (3-in-14 / 3-in-16) como compresión sin pérdida DST.
    pub fn stream_track_dsd_msb<F>(
        &mut self,
        track: &SacdTrack,
        mut on_chunk: F,
    ) -> MoonResult<u64>
    where
        F: FnMut(&[u8], f64) -> MoonResult<()>,
    {
        if track.is_dst {
            return self.stream_track_dst(track, on_chunk);
        }
        let start_lsn = track.start_lsn;
        let end_lsn = track.start_lsn + track.length_lsn;
        let total_lsns = track.length_lsn.max(1) as f64;
        let mut total_bytes_written = 0u64;

        for lsn in start_lsn..end_lsn {
            let sector = read_sector(
                &mut self.reader,
                lsn,
                self.info.sector_size,
                self.info.sector_header_offset,
            )?;
            let progress = ((lsn - start_lsn + 1) as f64 / total_lsns).clamp(0.0, 1.0);

            let b0 = sector[0];
            let packet_info_count = ((b0 >> 5) & 0x07) as usize;
            let frame_info_count = ((b0 >> 2) & 0x07) as usize;
            let dst_encoded = (b0 & 0x01) != 0;

            if dst_encoded {
                return Err(MoonError::SacdIso(
                    "Audio DST en una pista marcada como DSD sin comprimir".into(),
                ));
            }

            if packet_info_count == 0 {
                // Fallback para sectores DSD de desplazamiento fijo sin tabla de paquetes
                let payload_len = match track.frame_format {
                    FRAME_FORMAT_DSD_3_IN_14 => 2016usize,
                    FRAME_FORMAT_DSD_3_IN_16 => 1764usize,
                    _ => 2016usize,
                };
                let offset = SACD_LSN_SIZE - payload_len;
                let slice = &sector[offset..offset + payload_len];
                on_chunk(slice, progress)?;
                total_bytes_written += slice.len() as u64;
                continue;
            }

            let mut payload_offset = 1 + packet_info_count * 2 + frame_info_count * 3;

            for p in 0..packet_info_count {
                let p_off = 1 + p * 2;
                if p_off + 2 > SACD_LSN_SIZE {
                    break;
                }
                let word = u16::from_be_bytes([sector[p_off], sector[p_off + 1]]);
                let data_type = ((word >> 11) & 0x07) as u8;
                let pkt_len = (word & 0x07FF) as usize;

                if payload_offset + pkt_len > SACD_LSN_SIZE {
                    break;
                }
                let payload = &sector[payload_offset..payload_offset + pkt_len];
                payload_offset += pkt_len;

                if data_type != DATA_TYPE_AUDIO || pkt_len == 0 {
                    continue;
                }

                on_chunk(payload, progress)?;
                total_bytes_written += payload.len() as u64;
            }
        }

        Ok(total_bytes_written)
    }

    /// Pista DST: decodifica sus frames completos. Los sectores de los extremos se comparten con
    /// las pistas vecinas, así que lo que es de cada una lo dice el número de frame; el último
    /// puede acabar en sectores de la pista siguiente. Un frame corrupto es un error.
    fn stream_track_dst<F>(&mut self, track: &SacdTrack, mut on_chunk: F) -> MoonResult<u64>
    where
        F: FnMut(&[u8], f64) -> MoonResult<()>,
    {
        let end_lsn = track.start_lsn.saturating_add(track.length_lsn);
        let mut decoder = DstDecoder::new(track.channels as usize, track.sample_rate)?;
        let mut range = track.frame_range;
        let mut range_checked = false;
        let mut frame_buf: Vec<u8> = Vec::with_capacity(32 * 1024);
        let mut in_frame = false;
        let mut total_bytes_written = 0u64;

        'sectors: for lsn in track.start_lsn..end_lsn.saturating_add(MAX_FRAME_SECTORS) {
            let sector = match read_sector(
                &mut self.reader,
                lsn,
                self.info.sector_size,
                self.info.sector_header_offset,
            ) {
                Ok(sector) => sector,
                Err(_) if lsn >= end_lsn => break, // la imagen acaba con esta pista
                Err(e) => return Err(e),
            };
            let progress =
                ((lsn - track.start_lsn + 1) as f64 / track.length_lsn.max(1) as f64).min(1.0);

            let packet_count = (sector[0] >> 5) as usize;
            let record_count = ((sector[0] >> 2) & 0x07) as usize;
            let record_size = if sector[0] & 0x01 != 0 { 4 } else { 3 };
            let records = 1 + packet_count * 2;
            let mut offset = records + record_count * record_size;
            let mut started = 0usize;

            for p in 0..packet_count {
                let word = u16::from_be_bytes([sector[1 + p * 2], sector[2 + p * 2]]);
                let len = (word & 0x07FF) as usize;
                if offset + len > SACD_LSN_SIZE {
                    break;
                }
                let payload = &sector[offset..offset + len];
                offset += len;
                if ((word >> 11) & 0x07) as u8 != DATA_TYPE_AUDIO {
                    continue;
                }

                if word & 0x8000 != 0 {
                    if in_frame {
                        let decoded = decoder.decode_frame(&frame_buf)?;
                        in_frame = false;
                        on_chunk(&decoded, progress)?;
                        total_bytes_written += decoded.len() as u64;
                    }
                    let number = (started < record_count).then(|| {
                        let at = records + started * record_size;
                        timecode_frames(&sector[at..at + 3])
                    });
                    started += 1;
                    // Los números solo valen si cuadran con la tabla de pistas.
                    if let (false, Some((first, _)), Some(n)) = (range_checked, range, number) {
                        range_checked = true;
                        if n.abs_diff(first) > FRAMES_PER_SECOND {
                            range = None;
                        }
                    }
                    let (before, after) = match (range, number) {
                        (Some((first, end)), Some(n)) => (n < first, n >= end),
                        _ => (false, lsn >= end_lsn),
                    };
                    if after {
                        break 'sectors;
                    }
                    in_frame = !before;
                    frame_buf.clear();
                }
                if in_frame {
                    frame_buf.extend_from_slice(payload);
                }
            }
        }

        if in_frame {
            let decoded = decoder.decode_frame(&frame_buf)?;
            on_chunk(&decoded, 1.0)?;
            total_bytes_written += decoded.len() as u64;
        }

        Ok(total_bytes_written)
    }
}

fn detect_sector_layout(reader: &mut BufReader<File>) -> MoonResult<(usize, usize)> {
    // 1. Probar sectores de 2048 bytes (ISO estándar)
    if let Ok(sec) = read_sector(reader, MASTER_TOC_LSN, SACD_LSN_SIZE, 0) {
        if &sec[0..8] == b"SACDMTOC" {
            return Ok((SACD_LSN_SIZE, 0));
        }
    }
    // 2. Probar sectores de 2064 bytes (cabecera de 12 bytes + 2048 datos + 4 EDC)
    if let Ok(sec) = read_sector(reader, MASTER_TOC_LSN, SACD_RAW_SECTOR_SIZE, 12) {
        if &sec[0..8] == b"SACDMTOC" {
            return Ok((SACD_RAW_SECTOR_SIZE, 12));
        }
    }
    Err(MoonError::SacdIso(
        "No se reconoció una estructura SACD ISO válida (sectores de 2048 o 2064 bytes)".into(),
    ))
}

fn read_sector(
    reader: &mut BufReader<File>,
    lsn: u32,
    sector_size: usize,
    header_offset: usize,
) -> MoonResult<[u8; SACD_LSN_SIZE]> {
    let pos = (lsn as u64) * (sector_size as u64) + (header_offset as u64);
    reader.seek(SeekFrom::Start(pos))?;
    let mut buf = [0u8; SACD_LSN_SIZE];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

#[allow(clippy::too_many_arguments)]
fn parse_area(
    reader: &mut BufReader<File>,
    toc_start: u32,
    toc_size: u16,
    sector_size: usize,
    header_offset: usize,
    album_title: &str,
    album_artist: &str,
    year: Option<i32>,
    genre: &str,
    disc_number: Option<u32>,
    total_discs: Option<u32>,
) -> MoonResult<SacdArea> {
    let toc0 = read_sector(reader, toc_start, sector_size, header_offset)?;
    let kind = match &toc0[0..8] {
        b"TWOCHTOC" => SacdAreaKind::Stereo,
        b"MULCHTOC" => SacdAreaKind::Multichannel,
        _ => {
            return Err(MoonError::SacdIso(
                "Cabecera de Area TOC desconocida en SACD ISO".into(),
            ));
        }
    };

    let sample_rate = match toc0[20] {
        0x04 => 2_822_400,
        _ => 2_822_400,
    };
    let frame_format = toc0[21] & 0x0F;
    let is_dst = frame_format == FRAME_FORMAT_DST;
    let channels = match toc0[32] {
        0 if kind == SacdAreaKind::Stereo => 2,
        0 => 6,
        n => n as u16, // 5 en los multicanal 5.0
    };
    let track_count = toc0[69] as usize;
    let charset = toc0[90];

    let mut trl1: Option<[u8; SACD_LSN_SIZE]> = None;
    let mut trl2: Option<[u8; SACD_LSN_SIZE]> = None;
    let mut ttxt_sectors: Vec<u8> = Vec::new();
    let mut in_ttxt = false;

    for offset in 1..toc_size as u32 {
        let Ok(sec) = read_sector(reader, toc_start + offset, sector_size, header_offset) else {
            break;
        };
        match &sec[0..8] {
            b"SACDTRL1" => {
                in_ttxt = false;
                trl1 = Some(sec);
            }
            b"SACDTRL2" => {
                in_ttxt = false;
                trl2 = Some(sec);
            }
            b"SACDTTxt" => {
                // Tomar el primer bloque de idioma de texto de pistas
                if ttxt_sectors.is_empty() {
                    in_ttxt = true;
                    ttxt_sectors.extend_from_slice(&sec);
                } else {
                    in_ttxt = false;
                }
            }
            b"SACD_IGL" | b"SACD_ACC" => {
                in_ttxt = false;
            }
            _ => {
                if in_ttxt && ttxt_sectors.len() < 64 * SACD_LSN_SIZE {
                    ttxt_sectors.extend_from_slice(&sec);
                }
            }
        }
    }

    let trl1 = trl1.ok_or_else(|| {
        MoonError::SacdIso("Falta la tabla de pistas SACDTRL1 en el Area TOC".into())
    })?;

    let mut tracks = Vec::with_capacity(track_count);
    for i in 0..track_count {
        let start_off = 8 + i * 4;
        let len_off = 8 + 255 * 4 + i * 4;
        if len_off + 4 > SACD_LSN_SIZE {
            break;
        }
        let start_lsn = u32::from_be_bytes(trl1[start_off..start_off + 4].try_into().unwrap());
        let length_lsn = u32::from_be_bytes(trl1[len_off..len_off + 4].try_into().unwrap());

        let duration_ms = if let Some(ref t2) = trl2 {
            let dur_off = 8 + 255 * 4 + i * 4;
            let mins = t2[dur_off] as f64;
            let secs = t2[dur_off + 1] as f64;
            let frames = t2[dur_off + 2] as f64;
            (mins * 60.0 + secs + frames / 75.0) * 1000.0
        } else {
            // Estimación a partir de sectores DSD 3-in-14
            let approx_bytes = length_lsn as f64 * 2016.0 / channels as f64;
            (approx_bytes * 8.0 * 1000.0) / sample_rate as f64
        };

        let frame_range = trl2.as_ref().and_then(|t2| {
            let first = timecode_frames(&t2[start_off..start_off + 3]);
            let count = timecode_frames(&t2[len_off..len_off + 3]);
            (count > 0).then_some((first, first + count))
        });

        let (track_title, performer, composer) = parse_track_text(&ttxt_sectors, i, charset);

        let metadata = TrackMetadata {
            title: if !track_title.is_empty() {
                track_title
            } else {
                format!("Pista {:02}", i + 1)
            },
            artist: if !performer.is_empty() {
                performer
            } else {
                album_artist.to_string()
            },
            album: album_title.to_string(),
            album_artist: album_artist.to_string(),
            track_number: Some((i + 1) as u32),
            total_tracks: Some(track_count as u32),
            disc_number,
            total_discs,
            year,
            genre: genre.to_string(),
            composer,
            comment: String::new(),
            cover: None,
        };

        tracks.push(SacdTrack {
            area: kind,
            track_number: i + 1,
            total_tracks: track_count,
            channels,
            sample_rate,
            is_dst,
            frame_format,
            start_lsn,
            length_lsn,
            frame_range,
            duration_ms,
            metadata,
        });
    }

    Ok(SacdArea {
        kind,
        channels,
        sample_rate,
        frame_format,
        is_dst,
        tracks,
    })
}

/// Frames de 1/75 s de un código de tiempo `[minutos, segundos, frames]`.
fn timecode_frames(tc: &[u8]) -> u32 {
    (tc[0] as u32 * 60 + tc[1] as u32) * FRAMES_PER_SECOND + tc[2] as u32
}

fn parse_track_text(ttxt: &[u8], track_idx: usize, charset: u8) -> (String, String, String) {
    let mut title = String::new();
    let mut performer = String::new();
    let mut composer = String::new();

    let pos_off = 8 + track_idx * 2;
    if ttxt.len() < pos_off + 2 {
        return (title, performer, composer);
    }
    let start_pos = u16::from_be_bytes([ttxt[pos_off], ttxt[pos_off + 1]]) as usize;
    if start_pos == 0 || start_pos + 4 >= ttxt.len() {
        return (title, performer, composer);
    }

    // Cada bloque de texto de pista comienza con el número de elementos (u8) + 3 bytes reservados,
    // seguido de elementos alineados a 4 bytes: (item_type: u8, flags/0x20: u8, texto\0, padding 0x00...).
    let mut cur = start_pos;
    let item_count = ttxt[cur] as usize;
    cur += 4;

    for _ in 0..item_count.min(16) {
        while cur < ttxt.len() && ttxt[cur] == 0 {
            cur += 1;
        }
        if cur + 2 >= ttxt.len() {
            break;
        }
        let item_type = ttxt[cur];
        cur += 2; // item_type + flag/espacio (ej. 0x20 o 0x00)
        let text = read_c_string(ttxt, &mut cur, charset);
        match item_type {
            0x01 if title.is_empty() => title = text,
            0x02 if performer.is_empty() => performer = text,
            0x03 if composer.is_empty() => composer = text,
            0x04 => composer = text,
            _ => {}
        }
    }

    (title, performer, composer)
}

fn read_sacd_text_at(buf: &[u8], offset: u16, charset: u8) -> String {
    let mut pos = offset as usize;
    if pos == 0 || pos >= buf.len() {
        return String::new();
    }
    read_c_string(buf, &mut pos, charset)
}

fn read_c_string(buf: &[u8], cur: &mut usize, charset: u8) -> String {
    if *cur >= buf.len() {
        return String::new();
    }
    if charset == 4 {
        // UTF-16BE (terminado en 0x00, 0x00)
        let start = *cur;
        while *cur + 1 < buf.len() {
            if buf[*cur] == 0 && buf[*cur + 1] == 0 {
                let slice = &buf[start..*cur];
                *cur += 2;
                let (decoded, _, _) = UTF_16BE.decode(slice);
                return decoded.trim().to_string();
            }
            *cur += 2;
        }
        let (decoded, _, _) = UTF_16BE.decode(&buf[start..]);
        return decoded.trim().to_string();
    }

    let start = *cur;
    while *cur < buf.len() && buf[*cur] != 0 {
        *cur += 1;
    }
    let slice = &buf[start..*cur];
    if *cur < buf.len() {
        *cur += 1;
    }

    match charset {
        2 => {
            // ISO-8859-1 / Windows-1252
            let (decoded, _, _) = WINDOWS_1252.decode(slice);
            decoded.trim().to_string()
        }
        3 => {
            // Shift-JIS
            let (decoded, _, _) = SHIFT_JIS.decode(slice);
            decoded.trim().to_string()
        }
        _ => String::from_utf8_lossy(slice).trim().to_string(),
    }
}

fn sacd_genre_name(code: u16) -> &'static str {
    match code {
        1 => "Adult Contemporary",
        2 => "Alternative Rock",
        3 => "Children's Music",
        4 => "Classical",
        5 => "Contemporary Christian",
        6 => "Country",
        7 => "Dance",
        8 => "Easy Listening",
        9 => "Erotic",
        10 => "Folk",
        11 => "Gospel",
        12 => "Hip Hop",
        13 => "Jazz",
        14 => "Latin",
        15 => "Musical",
        16 => "New Age",
        17 => "Opera",
        18 => "Operetta",
        19 => "Pop",
        20 => "Rap",
        21 => "Reggae",
        22 => "Rock",
        23 => "R&B",
        24 => "Sound Effects",
        25 => "Soundtrack",
        26 => "Spoken Word",
        27 => "World Music",
        28 => "Blues",
        _ => "",
    }
}

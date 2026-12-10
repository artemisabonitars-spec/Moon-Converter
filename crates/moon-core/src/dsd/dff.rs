use crate::dsd::dst::DstDecoder;
use crate::error::{MoonError, MoonResult};
use crate::metadata::{encode_id3v2_bytes, has_any_metadata, parse_id3v2_bytes};
use crate::types::TrackMetadata;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Información parseada de las cabeceras de un archivo Philips DSDIFF (`.dff`).
#[derive(Debug, Clone)]
pub struct DffHeader {
    pub sample_rate: u32,
    pub channels: u16,
    pub is_dst: bool,
    /// Offset de los datos de audio (`DSD ` chunk payload o inicio de frames `DSTF`).
    pub data_offset: u64,
    /// Tamaño del bloque de datos de audio en bytes.
    pub data_byte_len: u64,
    /// Si es DST: número total de frames DST y framerate (normalmente 75).
    pub dst_frame_count: u32,
    pub dst_frame_rate: u16,
    /// Offsets y tamaños de cada frame `DSTF` (solo si `is_dst == true`).
    pub dst_frames: Vec<(u64, u32)>,
}

impl DffHeader {
    /// Total de muestras de 1 bit por canal.
    pub fn sample_count(&self) -> u64 {
        if self.is_dst {
            if self.dst_frame_rate == 0 {
                return 0;
            }
            let samples_per_frame = self.sample_rate as u64 / self.dst_frame_rate as u64;
            self.dst_frame_count as u64 * samples_per_frame
        } else {
            if self.channels == 0 {
                return 0;
            }
            (self.data_byte_len / self.channels as u64) * 8
        }
    }

    pub fn bytes_per_channel(&self) -> u64 {
        self.sample_count() / 8
    }

    pub fn duration_ms(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        (self.sample_count() as f64 * 1000.0) / (self.sample_rate as f64)
    }
}

/// Lector de archivos Philips DSDIFF (`.dff`), compatible con DSD crudo y DST comprimido.
pub struct DffReader {
    reader: BufReader<File>,
    pub header: DffHeader,
    pub metadata: TrackMetadata,
}

impl DffReader {
    pub fn open(path: &Path) -> MoonResult<Self> {
        let file = File::open(path)?;
        let file_len = file.metadata()?.len();
        let mut reader = BufReader::with_capacity(256 * 1024, file);

        // FRM8 header: 4 bytes ID + 8 bytes BE size + 4 bytes form type "DSD "
        let mut root = [0u8; 16];
        reader.read_exact(&mut root)?;
        if &root[0..4] != b"FRM8" || &root[12..16] != b"DSD " {
            return Err(MoonError::InvalidHeader(
                "El archivo no es un contenedor DSDIFF (.dff) válido (falta FRM8/DSD)".into(),
            ));
        }
        let form_size = u64::from_be_bytes(root[4..12].try_into().unwrap());
        let form_end = (12u64 + form_size).min(file_len);

        let mut sample_rate = 0u32;
        let mut channels = 0u16;
        let mut is_dst = false;
        let mut data_offset = 0u64;
        let mut data_byte_len = 0u64;
        let mut dst_frame_count = 0u32;
        let mut dst_frame_rate = 75u16;
        let mut dst_frames = Vec::new();
        let mut metadata = TrackMetadata::default();

        while reader.stream_position()? + 12 <= form_end {
            let mut ch_hdr = [0u8; 12];
            if reader.read_exact(&mut ch_hdr).is_err() {
                break;
            }
            let id = &ch_hdr[0..4];
            let size = u64::from_be_bytes(ch_hdr[4..12].try_into().unwrap());
            let chunk_start = reader.stream_position()?;
            let padded_size = size + (size & 1);
            let next_chunk = (chunk_start + padded_size).min(form_end);

            match id {
                b"PROP" => {
                    if size >= 4 {
                        let mut prop_type = [0u8; 4];
                        reader.read_exact(&mut prop_type)?;
                        if &prop_type == b"SND " {
                            parse_prop_snd(
                                &mut reader,
                                chunk_start + size,
                                &mut sample_rate,
                                &mut channels,
                                &mut is_dst,
                                &mut metadata,
                            )?;
                        }
                    }
                }
                b"DSD " => {
                    data_offset = chunk_start;
                    data_byte_len = size;
                }
                b"DST " => {
                    is_dst = true;
                    data_offset = chunk_start;
                    data_byte_len = size;
                    parse_dst_chunk(
                        &mut reader,
                        chunk_start + size,
                        &mut dst_frame_count,
                        &mut dst_frame_rate,
                        &mut dst_frames,
                    )?;
                }
                b"DIIN" => {
                    parse_diin(&mut reader, chunk_start + size, &mut metadata)?;
                }
                b"ID3 "
                    if size <= 64 * 1024 * 1024 => {
                        let mut id3_bytes = vec![0u8; size as usize];
                        if reader.read_exact(&mut id3_bytes).is_ok() {
                            if let Ok(parsed) = parse_id3v2_bytes(&id3_bytes) {
                                merge_metadata(&mut metadata, parsed);
                            }
                        }
                    }
                _ => {}
            }

            reader.seek(SeekFrom::Start(next_chunk))?;
        }

        if sample_rate == 0 || channels == 0 || data_offset == 0 {
            return Err(MoonError::InvalidHeader(
                "Archivo DFF incompleto: falta FS, CHNL o datos de audio".into(),
            ));
        }

        Ok(Self {
            reader,
            header: DffHeader {
                sample_rate,
                channels,
                is_dst,
                data_offset,
                data_byte_len,
                dst_frame_count,
                dst_frame_rate,
                dst_frames,
            },
            metadata,
        })
    }

    /// Lee bytes DSD intercalados en orden **MSB-first** en el rango `[start_byte_per_ch .. start_byte_per_ch + count_per_ch)`.
    /// Si el archivo DFF está comprimido en DST, decodifica únicamente los frames DST necesarios al vuelo.
    pub fn read_interleaved_msb(
        &mut self,
        start_byte_per_ch: u64,
        count_per_ch: usize,
    ) -> MoonResult<Vec<u8>> {
        let ch = self.header.channels as usize;
        let total_per_ch = self.header.bytes_per_channel();
        if start_byte_per_ch >= total_per_ch || count_per_ch == 0 {
            return Ok(Vec::new());
        }
        let to_read_per_ch = ((total_per_ch - start_byte_per_ch) as usize).min(count_per_ch);

        if !self.header.is_dst {
            let file_pos = self.header.data_offset + start_byte_per_ch * ch as u64;
            self.reader.seek(SeekFrom::Start(file_pos))?;
            let mut buf = vec![0u8; to_read_per_ch * ch];
            let mut filled = 0usize;
            while filled < buf.len() {
                let n = self.reader.read(&mut buf[filled..])?;
                if n == 0 {
                    break;
                }
                filled += n;
            }
            buf.truncate(filled - (filled % ch));
            return Ok(buf);
        }

        // Ruta DST comprimido: decodifica solo los frames cubiertos por el rango
        let frame_rate = self.header.dst_frame_rate.max(1) as u64;
        let bytes_per_ch_per_frame = (self.header.sample_rate as u64 / 8) / frame_rate;
        let first_frame = (start_byte_per_ch / bytes_per_ch_per_frame) as usize;
        let last_byte_excl = start_byte_per_ch + to_read_per_ch as u64;
        let last_frame = last_byte_excl
            .div_ceil(bytes_per_ch_per_frame)
            .min(self.header.dst_frames.len() as u64) as usize;

        let mut dst_dec = DstDecoder::new(ch, self.header.sample_rate)?;
        let mut out = Vec::with_capacity(to_read_per_ch * ch);
        let mut raw_frame = Vec::new();

        for frame_idx in first_frame..last_frame {
            let (offset, len) = self.header.dst_frames[frame_idx];
            self.reader.seek(SeekFrom::Start(offset))?;
            raw_frame.resize(len as usize, 0);
            self.reader.read_exact(&mut raw_frame)?;
            let decoded = dst_dec.decode_frame(&raw_frame)?; // interleaved MSB-first

            let frame_start_byte = frame_idx as u64 * bytes_per_ch_per_frame;
            let frame_end_byte = frame_start_byte + (decoded.len() / ch) as u64;
            let slice_start = start_byte_per_ch.max(frame_start_byte) - frame_start_byte;
            let slice_end = last_byte_excl.min(frame_end_byte) - frame_start_byte;
            if slice_end > slice_start {
                out.extend_from_slice(
                    &decoded[(slice_start as usize) * ch..(slice_end as usize) * ch],
                );
            }
        }

        Ok(out)
    }

    /// Lee bytes DSD planos (un `Vec<u8>` por canal) en orden **MSB-first**.
    pub fn read_planar_msb(
        &mut self,
        start_byte_per_ch: u64,
        count_per_ch: usize,
    ) -> MoonResult<Vec<Vec<u8>>> {
        let ch = self.header.channels as usize;
        let interleaved = self.read_interleaved_msb(start_byte_per_ch, count_per_ch)?;
        let frames = interleaved.len() / ch;
        let mut planar = vec![Vec::with_capacity(frames); ch];
        for i in 0..frames {
            let base = i * ch;
            for c in 0..ch {
                planar[c].push(interleaved[base + c]);
            }
        }
        Ok(planar)
    }
}

fn parse_prop_snd(
    reader: &mut BufReader<File>,
    end: u64,
    sample_rate: &mut u32,
    channels: &mut u16,
    is_dst: &mut bool,
    metadata: &mut TrackMetadata,
) -> MoonResult<()> {
    while reader.stream_position()? + 12 <= end {
        let mut hdr = [0u8; 12];
        reader.read_exact(&mut hdr)?;
        let id = &hdr[0..4];
        let size = u64::from_be_bytes(hdr[4..12].try_into().unwrap());
        let start = reader.stream_position()?;
        let next = (start + size + (size & 1)).min(end);

        match id {
            b"FS  " if size >= 4 => {
                let mut b = [0u8; 4];
                reader.read_exact(&mut b)?;
                *sample_rate = u32::from_be_bytes(b);
            }
            b"CHNL" if size >= 2 => {
                let mut b = [0u8; 2];
                reader.read_exact(&mut b)?;
                *channels = u16::from_be_bytes(b);
            }
            b"CMPR" if size >= 4 => {
                let mut b = [0u8; 4];
                reader.read_exact(&mut b)?;
                *is_dst = &b == b"DST ";
            }
            b"ID3 " if size <= 64 * 1024 * 1024 => {
                let mut id3_bytes = vec![0u8; size as usize];
                if reader.read_exact(&mut id3_bytes).is_ok() {
                    if let Ok(parsed) = parse_id3v2_bytes(&id3_bytes) {
                        merge_metadata(metadata, parsed);
                    }
                }
            }
            _ => {}
        }

        reader.seek(SeekFrom::Start(next))?;
    }
    Ok(())
}

fn parse_dst_chunk(
    reader: &mut BufReader<File>,
    end: u64,
    frame_count: &mut u32,
    frame_rate: &mut u16,
    frames: &mut Vec<(u64, u32)>,
) -> MoonResult<()> {
    while reader.stream_position()? + 12 <= end {
        let mut hdr = [0u8; 12];
        if reader.read_exact(&mut hdr).is_err() {
            break;
        }
        let id = &hdr[0..4];
        let size = u64::from_be_bytes(hdr[4..12].try_into().unwrap());
        let start = reader.stream_position()?;
        let next = (start + size + (size & 1)).min(end);

        match id {
            b"FRTE" if size >= 6 => {
                let mut b = [0u8; 6];
                reader.read_exact(&mut b)?;
                *frame_count = u32::from_be_bytes(b[0..4].try_into().unwrap());
                *frame_rate = u16::from_be_bytes(b[4..6].try_into().unwrap());
            }
            b"DSTF" => {
                frames.push((start, size as u32));
            }
            _ => {}
        }

        reader.seek(SeekFrom::Start(next))?;
    }
    if *frame_count == 0 {
        *frame_count = frames.len() as u32;
    }
    Ok(())
}

fn parse_diin(
    reader: &mut BufReader<File>,
    end: u64,
    metadata: &mut TrackMetadata,
) -> MoonResult<()> {
    while reader.stream_position()? + 12 <= end {
        let mut hdr = [0u8; 12];
        if reader.read_exact(&mut hdr).is_err() {
            break;
        }
        let id = &hdr[0..4];
        let size = u64::from_be_bytes(hdr[4..12].try_into().unwrap());
        let start = reader.stream_position()?;
        let next = (start + size + (size & 1)).min(end);

        match id {
            b"DIAR" if size >= 4 => {
                let mut len_b = [0u8; 4];
                reader.read_exact(&mut len_b)?;
                let len = u32::from_be_bytes(len_b).min((size - 4) as u32) as usize;
                let mut text = vec![0u8; len];
                reader.read_exact(&mut text)?;
                if metadata.artist.is_empty() {
                    metadata.artist = String::from_utf8_lossy(&text).trim().to_string();
                }
            }
            b"DITI" if size >= 4 => {
                let mut len_b = [0u8; 4];
                reader.read_exact(&mut len_b)?;
                let len = u32::from_be_bytes(len_b).min((size - 4) as u32) as usize;
                let mut text = vec![0u8; len];
                reader.read_exact(&mut text)?;
                if metadata.title.is_empty() {
                    metadata.title = String::from_utf8_lossy(&text).trim().to_string();
                }
            }
            _ => {}
        }

        reader.seek(SeekFrom::Start(next))?;
    }
    Ok(())
}

fn merge_metadata(dst: &mut TrackMetadata, src: TrackMetadata) {
    if !src.title.is_empty() {
        dst.title = src.title;
    }
    if !src.artist.is_empty() {
        dst.artist = src.artist;
    }
    if !src.album.is_empty() {
        dst.album = src.album;
    }
    if !src.album_artist.is_empty() {
        dst.album_artist = src.album_artist;
    }
    if src.track_number.is_some() {
        dst.track_number = src.track_number;
    }
    if src.total_tracks.is_some() {
        dst.total_tracks = src.total_tracks;
    }
    if src.disc_number.is_some() {
        dst.disc_number = src.disc_number;
    }
    if src.total_discs.is_some() {
        dst.total_discs = src.total_discs;
    }
    if src.year.is_some() {
        dst.year = src.year;
    }
    if !src.genre.is_empty() {
        dst.genre = src.genre;
    }
    if !src.composer.is_empty() {
        dst.composer = src.composer;
    }
    if !src.comment.is_empty() {
        dst.comment = src.comment;
    }
    if src.cover.is_some() {
        dst.cover = src.cover;
    }
}

/// Escritor por streaming de archivos Philips DSDIFF (`.dff`) sin compresión (MSB-first intercalado).
pub struct DffWriter {
    writer: BufWriter<File>,
    channels: u16,
    dsd_chunk_size_offset: u64,
    data_bytes_written: u64,
}

impl DffWriter {
    pub fn create(path: &Path, channels: u16, sample_rate: u32) -> MoonResult<Self> {
        if channels == 0 || channels > 6 {
            return Err(MoonError::InvalidParam(format!(
                "DFF soporta entre 1 y 6 canales, recibido: {channels}"
            )));
        }
        let file = File::create(path)?;
        let mut writer = BufWriter::with_capacity(512 * 1024, file);

        // FRM8 header (se actualiza el tamaño en `finish`)
        writer.write_all(b"FRM8")?;
        writer.write_all(&0u64.to_be_bytes())?;
        writer.write_all(b"DSD ")?;

        // FVER chunk: versión 1.5.0.0
        writer.write_all(b"FVER")?;
        writer.write_all(&4u64.to_be_bytes())?;
        writer.write_all(&0x0105_0000u32.to_be_bytes())?;

        // PROP chunk (SND + FS + CHNL + CMPR)
        let mut prop_body = Vec::new();
        prop_body.extend_from_slice(b"SND ");

        // FS
        prop_body.extend_from_slice(b"FS  ");
        prop_body.extend_from_slice(&4u64.to_be_bytes());
        prop_body.extend_from_slice(&sample_rate.to_be_bytes());

        // CHNL
        let chnl_size = 2u64 + 4u64 * channels as u64;
        prop_body.extend_from_slice(b"CHNL");
        prop_body.extend_from_slice(&chnl_size.to_be_bytes());
        prop_body.extend_from_slice(&channels.to_be_bytes());
        let ch_names: &[&[u8; 4]] = match channels {
            1 => &[b"C   "],
            2 => &[b"SLFT", b"SRGT"],
            3 => &[b"SLFT", b"SRGT", b"C   "],
            4 => &[b"SLFT", b"SRGT", b"LS  ", b"RS  "],
            5 => &[b"SLFT", b"SRGT", b"C   ", b"LS  ", b"RS  "],
            _ => &[b"SLFT", b"SRGT", b"C   ", b"LFE ", b"LS  ", b"RS  "],
        };
        for name in ch_names.iter().take(channels as usize) {
            prop_body.extend_from_slice(*name);
        }

        // CMPR ("DSD " + pascal string "not compressed")
        let cmpr_text = b"not compressed";
        let cmpr_raw_len = 4 + 1 + cmpr_text.len();
        prop_body.extend_from_slice(b"CMPR");
        prop_body.extend_from_slice(&(cmpr_raw_len as u64).to_be_bytes());
        prop_body.extend_from_slice(b"DSD ");
        prop_body.push(cmpr_text.len() as u8);
        prop_body.extend_from_slice(cmpr_text);
        if cmpr_raw_len % 2 == 1 {
            prop_body.push(0);
        }

        writer.write_all(b"PROP")?;
        writer.write_all(&(prop_body.len() as u64).to_be_bytes())?;
        writer.write_all(&prop_body)?;

        // DSD data chunk header
        writer.write_all(b"DSD ")?;
        let dsd_chunk_size_offset = writer.stream_position()?;
        writer.write_all(&0u64.to_be_bytes())?;

        Ok(Self {
            writer,
            channels,
            dsd_chunk_size_offset,
            data_bytes_written: 0,
        })
    }

    /// Escribe bytes DSD intercalados en orden MSB-first.
    pub fn write_interleaved_msb(&mut self, interleaved: &[u8]) -> MoonResult<()> {
        self.writer.write_all(interleaved)?;
        self.data_bytes_written += interleaved.len() as u64;
        Ok(())
    }

    /// Escribe canales planos MSB-first intercalándolos al vuelo.
    pub fn write_planar_msb(&mut self, planar: &[&[u8]]) -> MoonResult<()> {
        let ch = self.channels as usize;
        if planar.len() != ch {
            return Err(MoonError::InvalidParam(
                "Número de canales incorrecto al escribir DFF".into(),
            ));
        }
        let n = planar[0].len();
        let mut inter = Vec::with_capacity(n * ch);
        for i in 0..n {
            for c in 0..ch {
                inter.push(planar[c][i]);
            }
        }
        self.write_interleaved_msb(&inter)
    }

    /// Finaliza el archivo DFF: añade chunks `DIIN` / `ID3 ` opcionales y actualiza tamaños FRM8/DSD.
    pub fn finish(mut self, metadata: Option<&TrackMetadata>) -> MoonResult<u64> {
        // Alinear chunk DSD a longitud par
        if self.data_bytes_written % 2 == 1 {
            self.writer.write_all(&[0u8])?;
        }

        if let Some(meta) = metadata {
            if !meta.title.trim().is_empty() || !meta.artist.trim().is_empty() {
                let mut diin = Vec::new();
                if !meta.artist.trim().is_empty() {
                    let b = meta.artist.trim().as_bytes();
                    diin.extend_from_slice(b"DIAR");
                    diin.extend_from_slice(&((4 + b.len()) as u64).to_be_bytes());
                    diin.extend_from_slice(&(b.len() as u32).to_be_bytes());
                    diin.extend_from_slice(b);
                    if b.len() % 2 == 1 {
                        diin.push(0);
                    }
                }
                if !meta.title.trim().is_empty() {
                    let b = meta.title.trim().as_bytes();
                    diin.extend_from_slice(b"DITI");
                    diin.extend_from_slice(&((4 + b.len()) as u64).to_be_bytes());
                    diin.extend_from_slice(&(b.len() as u32).to_be_bytes());
                    diin.extend_from_slice(b);
                    if b.len() % 2 == 1 {
                        diin.push(0);
                    }
                }
                self.writer.write_all(b"DIIN")?;
                self.writer.write_all(&(diin.len() as u64).to_be_bytes())?;
                self.writer.write_all(&diin)?;
            }

            if has_any_metadata(meta) {
                let id3_bytes = encode_id3v2_bytes(meta)?;
                if !id3_bytes.is_empty() {
                    self.writer.write_all(b"ID3 ")?;
                    self.writer.write_all(&(id3_bytes.len() as u64).to_be_bytes())?;
                    self.writer.write_all(&id3_bytes)?;
                    if id3_bytes.len() % 2 == 1 {
                        self.writer.write_all(&[0u8])?;
                    }
                }
            }
        }

        self.writer.flush()?;
        let end_pos = self.writer.stream_position()?;
        let frm8_size = end_pos - 12;

        self.writer.seek(SeekFrom::Start(4))?;
        self.writer.write_all(&frm8_size.to_be_bytes())?;

        self.writer.seek(SeekFrom::Start(self.dsd_chunk_size_offset))?;
        self.writer.write_all(&self.data_bytes_written.to_be_bytes())?;
        self.writer.flush()?;

        Ok((self.data_bytes_written / self.channels as u64) * 8)
    }
}

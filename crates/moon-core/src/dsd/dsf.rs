use crate::dsd::{BIT_REVERSE_LUT, DSD_SILENCE_BYTE, DSF_BLOCK_SIZE, dsf_channel_type};
use crate::error::{MoonError, MoonResult};
use crate::metadata::{encode_id3v2_bytes, has_any_metadata, parse_id3v2_bytes};
use crate::types::TrackMetadata;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Información parseada de las cabeceras de un archivo DSF.
#[derive(Debug, Clone)]
pub struct DsfHeader {
    pub file_size: u64,
    pub metadata_offset: u64,
    pub format_version: u32,
    pub format_id: u32,
    pub channel_type: u32,
    pub channels: u16,
    pub sample_rate: u32,
    /// 1 = LSB-first (estándar Sony DSF), 8 = MSB-first.
    pub bits_per_sample: u32,
    /// Número exacto de muestras de 1 bit por canal.
    pub sample_count: u64,
    pub block_size_per_channel: usize,
    /// Desplazamiento del inicio de los bytes de audio en el archivo (normalmente 92).
    pub data_offset: u64,
    /// Tamaño útil del payload de datos en bytes (sin cabecera de 12 bytes del chunk `data`).
    pub data_byte_len: u64,
}

impl DsfHeader {
    pub fn duration_ms(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        (self.sample_count as f64 * 1000.0) / (self.sample_rate as f64)
    }

    pub fn bytes_per_channel(&self) -> u64 {
        self.sample_count.div_ceil(8)
    }

    pub fn is_lsb_first(&self) -> bool {
        self.bits_per_sample == 1
    }
}

/// Lector de archivos Sony DSF.
pub struct DsfReader {
    reader: BufReader<File>,
    pub header: DsfHeader,
    pub metadata: TrackMetadata,
}

impl DsfReader {
    pub fn open(path: &Path) -> MoonResult<Self> {
        let file = File::open(path)?;
        let actual_file_size = file.metadata()?.len();
        let mut reader = BufReader::with_capacity(256 * 1024, file);

        // 1. DSD Chunk (28 bytes)
        let mut dsd_chunk = [0u8; 28];
        reader.read_exact(&mut dsd_chunk)?;
        if &dsd_chunk[0..4] != b"DSD " {
            return Err(MoonError::InvalidHeader(
                "El archivo no comienza con la firma 'DSD ' de Sony DSF".into(),
            ));
        }
        let dsd_chunk_size = u64::from_le_bytes(dsd_chunk[4..12].try_into().unwrap());
        if dsd_chunk_size < 28 {
            return Err(MoonError::InvalidHeader(format!(
                "Tamaño de chunk DSD inválido: {dsd_chunk_size}"
            )));
        }
        let file_size = u64::from_le_bytes(dsd_chunk[12..20].try_into().unwrap());
        let metadata_offset = u64::from_le_bytes(dsd_chunk[20..28].try_into().unwrap());
        if dsd_chunk_size > 28 {
            reader.seek(SeekFrom::Start(dsd_chunk_size))?;
        }

        // 2. fmt Chunk (52 bytes)
        let mut fmt_chunk = [0u8; 52];
        reader.read_exact(&mut fmt_chunk)?;
        if &fmt_chunk[0..4] != b"fmt " {
            return Err(MoonError::InvalidHeader(
                "Falta el chunk 'fmt ' en el archivo DSF".into(),
            ));
        }
        let fmt_chunk_size = u64::from_le_bytes(fmt_chunk[4..12].try_into().unwrap());
        if fmt_chunk_size < 52 {
            return Err(MoonError::InvalidHeader(format!(
                "Tamaño de chunk fmt inválido: {fmt_chunk_size}"
            )));
        }
        let format_version = u32::from_le_bytes(fmt_chunk[12..16].try_into().unwrap());
        let format_id = u32::from_le_bytes(fmt_chunk[16..20].try_into().unwrap());
        let channel_type = u32::from_le_bytes(fmt_chunk[20..24].try_into().unwrap());
        let channels = u32::from_le_bytes(fmt_chunk[24..28].try_into().unwrap()) as u16;
        let sample_rate = u32::from_le_bytes(fmt_chunk[28..32].try_into().unwrap());
        let bits_per_sample = u32::from_le_bytes(fmt_chunk[32..36].try_into().unwrap());
        let sample_count = u64::from_le_bytes(fmt_chunk[36..44].try_into().unwrap());
        let block_size_per_channel =
            u32::from_le_bytes(fmt_chunk[44..48].try_into().unwrap()) as usize;

        if channels == 0 || channels > 8 {
            return Err(MoonError::InvalidHeader(format!(
                "Número de canales DSF inválido: {channels}"
            )));
        }
        if block_size_per_channel == 0 || block_size_per_channel > 1_048_576 {
            return Err(MoonError::InvalidHeader(format!(
                "Tamaño de bloque DSF inválido: {block_size_per_channel}"
            )));
        }
        if fmt_chunk_size > 52 {
            reader.seek(SeekFrom::Current((fmt_chunk_size - 52) as i64))?;
        }

        // 3. data Chunk header (12 bytes)
        let mut data_hdr = [0u8; 12];
        reader.read_exact(&mut data_hdr)?;
        if &data_hdr[0..4] != b"data" {
            return Err(MoonError::InvalidHeader(
                "Falta el chunk 'data' en el archivo DSF".into(),
            ));
        }
        let data_chunk_size = u64::from_le_bytes(data_hdr[4..12].try_into().unwrap());
        let data_offset = reader.stream_position()?;
        let data_byte_len = data_chunk_size.saturating_sub(12);

        // 4. Metadatos ID3v2 opcionales
        let mut metadata = TrackMetadata::default();
        if metadata_offset > 0 && metadata_offset < actual_file_size {
            let meta_len = (actual_file_size - metadata_offset) as usize;
            if meta_len <= 64 * 1024 * 1024 {
                reader.seek(SeekFrom::Start(metadata_offset))?;
                let mut meta_bytes = vec![0u8; meta_len];
                if reader.read_exact(&mut meta_bytes).is_ok() {
                    if let Ok(parsed) = parse_id3v2_bytes(&meta_bytes) {
                        metadata = parsed;
                    }
                }
            }
            reader.seek(SeekFrom::Start(data_offset))?;
        }

        Ok(Self {
            reader,
            header: DsfHeader {
                file_size: if file_size > 0 { file_size } else { actual_file_size },
                metadata_offset,
                format_version,
                format_id,
                channel_type,
                channels,
                sample_rate,
                bits_per_sample,
                sample_count,
                block_size_per_channel,
                data_offset,
                data_byte_len,
            },
            metadata,
        })
    }

    /// Lee un rango de bytes DSD por canal `[start_byte..end_byte)` devolviendo canales planos en orden **MSB-first**.
    /// Esto facilita el procesamiento uniforme (recorte, DFF, decodificación PCM y envolvente).
    pub fn read_planar_msb(
        &mut self,
        start_byte: u64,
        byte_count: usize,
    ) -> MoonResult<Vec<Vec<u8>>> {
        let ch = self.header.channels as usize;
        let blk = self.header.block_size_per_channel;
        let total_bytes = self.header.bytes_per_channel();
        if start_byte >= total_bytes || byte_count == 0 {
            return Ok(vec![Vec::new(); ch]);
        }
        let to_read = ((total_bytes - start_byte) as usize).min(byte_count);
        let mut out = vec![Vec::with_capacity(to_read); ch];

        let mut remaining = to_read;
        let mut cursor_byte = start_byte;
        let mut block_buf = vec![0u8; blk * ch];
        let flip = self.header.is_lsb_first();

        while remaining > 0 {
            let block_idx = cursor_byte / blk as u64;
            let in_block_off = (cursor_byte % blk as u64) as usize;
            let take = (blk - in_block_off).min(remaining);

            let file_pos = self.header.data_offset + block_idx * (blk * ch) as u64;
            self.reader.seek(SeekFrom::Start(file_pos))?;
            let read_n = self.reader.read(&mut block_buf)?;
            if read_n == 0 {
                break;
            }

            for c in 0..ch {
                let c_start = c * blk + in_block_off;
                let c_end = (c_start + take).min(block_buf.len());
                if c_start < c_end {
                    let slice = &block_buf[c_start..c_end];
                    if flip {
                        out[c].extend(slice.iter().map(|&b| BIT_REVERSE_LUT[b as usize]));
                    } else {
                        out[c].extend_from_slice(slice);
                    }
                }
            }

            cursor_byte += take as u64;
            remaining -= take;
        }

        Ok(out)
    }
}

/// Escritor por streaming de archivos Sony DSF (bloques de 4096 bytes/canal, LSB-first, ID3v2 al final).
pub struct DsfWriter {
    writer: BufWriter<File>,
    channels: u16,
    sample_rate: u32,
    /// Buffers acumulados por canal hasta completar `DSF_BLOCK_SIZE` (4096 bytes).
    channel_bufs: Vec<Vec<u8>>,
    /// Total de bytes válidos escritos por canal.
    bytes_written_per_channel: u64,
    /// Total de bloques de 4096 bytes volcados a disco.
    blocks_written: u64,
    finished: bool,
}

impl DsfWriter {
    pub fn create(path: &Path, channels: u16, sample_rate: u32) -> MoonResult<Self> {
        if channels == 0 || channels > 6 {
            return Err(MoonError::InvalidParam(format!(
                "DSF soporta entre 1 y 6 canales, recibido: {channels}"
            )));
        }
        let file = File::create(path)?;
        let mut writer = BufWriter::with_capacity(512 * 1024, file);
        // Reservamos 92 bytes (28 DSD + 52 fmt + 12 data header) que se reescribirán en `finish`.
        writer.write_all(&[0u8; 92])?;

        Ok(Self {
            writer,
            channels,
            sample_rate,
            channel_bufs: (0..channels as usize)
                .map(|_| Vec::with_capacity(DSF_BLOCK_SIZE))
                .collect(),
            bytes_written_per_channel: 0,
            blocks_written: 0,
            finished: false,
        })
    }

    /// Escribe datos DSD planos por canal en orden **MSB-first** (se invierten los bits a LSB-first automáticamente).
    pub fn write_planar_msb(&mut self, channels_msb: &[&[u8]]) -> MoonResult<()> {
        if channels_msb.len() != self.channels as usize {
            return Err(MoonError::InvalidParam(
                "El número de canales no coincide con el escritor DSF".into(),
            ));
        }
        let len = channels_msb[0].len();
        if len == 0 {
            return Ok(());
        }
        let mut pos = 0usize;
        while pos < len {
            let space = DSF_BLOCK_SIZE - self.channel_bufs[0].len();
            let take = space.min(len - pos);
            for c in 0..self.channels as usize {
                let src = &channels_msb[c][pos..pos + take];
                self.channel_bufs[c]
                    .extend(src.iter().map(|&b| BIT_REVERSE_LUT[b as usize]));
            }
            self.bytes_written_per_channel += take as u64;
            pos += take;

            if self.channel_bufs[0].len() == DSF_BLOCK_SIZE {
                self.flush_full_block()?;
            }
        }
        Ok(())
    }

    /// Escribe datos DSD intercalados por byte (formato DFF/SACD: Ch0, Ch1, Ch0, Ch1...) en orden **MSB-first**.
    pub fn write_interleaved_msb(&mut self, interleaved: &[u8]) -> MoonResult<()> {
        let ch = self.channels as usize;
        if !interleaved.len().is_multiple_of(ch) {
            return Err(MoonError::InvalidParam(
                "Buffer DSD intercalado no alineado al número de canales".into(),
            ));
        }
        let frames = interleaved.len() / ch;
        let mut frame_pos = 0usize;
        while frame_pos < frames {
            let space = DSF_BLOCK_SIZE - self.channel_bufs[0].len();
            let take = space.min(frames - frame_pos);
            for i in 0..take {
                let base = (frame_pos + i) * ch;
                for c in 0..ch {
                    self.channel_bufs[c]
                        .push(BIT_REVERSE_LUT[interleaved[base + c] as usize]);
                }
            }
            self.bytes_written_per_channel += take as u64;
            frame_pos += take;

            if self.channel_bufs[0].len() == DSF_BLOCK_SIZE {
                self.flush_full_block()?;
            }
        }
        Ok(())
    }

    /// Escribe datos DSD ya planos y en orden **LSB-first** (camino ultrarrápido para DSF -> DSF).
    pub fn write_planar_lsb(&mut self, channels_lsb: &[&[u8]]) -> MoonResult<()> {
        if channels_lsb.len() != self.channels as usize {
            return Err(MoonError::InvalidParam(
                "El número de canales no coincide con el escritor DSF".into(),
            ));
        }
        let len = channels_lsb[0].len();
        let mut pos = 0usize;
        while pos < len {
            let space = DSF_BLOCK_SIZE - self.channel_bufs[0].len();
            let take = space.min(len - pos);
            for c in 0..self.channels as usize {
                self.channel_bufs[c].extend_from_slice(&channels_lsb[c][pos..pos + take]);
            }
            self.bytes_written_per_channel += take as u64;
            pos += take;

            if self.channel_bufs[0].len() == DSF_BLOCK_SIZE {
                self.flush_full_block()?;
            }
        }
        Ok(())
    }

    fn flush_full_block(&mut self) -> MoonResult<()> {
        for buf in &mut self.channel_bufs {
            self.writer.write_all(buf)?;
            buf.clear();
        }
        self.blocks_written += 1;
        Ok(())
    }

    /// Finaliza el archivo DSF: rellena el último bloque con `0x69` (silencio DSD), escribe ID3v2 si hay metadatos y actualiza cabeceras.
    pub fn finish(mut self, metadata: Option<&TrackMetadata>) -> MoonResult<u64> {
        if !self.channel_bufs[0].is_empty() {
            let pad_byte = BIT_REVERSE_LUT[DSD_SILENCE_BYTE as usize];
            for buf in &mut self.channel_bufs {
                buf.resize(DSF_BLOCK_SIZE, pad_byte);
                self.writer.write_all(buf)?;
                buf.clear();
            }
            self.blocks_written += 1;
        }

        let data_payload_bytes =
            self.blocks_written * (DSF_BLOCK_SIZE as u64) * (self.channels as u64);
        let data_chunk_size = 12 + data_payload_bytes;

        let mut metadata_offset = 0u64;
        let mut id3_len = 0u64;
        if let Some(meta) = metadata {
            if has_any_metadata(meta) {
                let id3_bytes = encode_id3v2_bytes(meta)?;
                if !id3_bytes.is_empty() {
                    metadata_offset = 92 + data_payload_bytes;
                    id3_len = id3_bytes.len() as u64;
                    self.writer.write_all(&id3_bytes)?;
                }
            }
        }

        let total_file_size = 92 + data_payload_bytes + id3_len;
        let sample_count = self.bytes_written_per_channel * 8;

        // Reescribir los 92 bytes de cabecera exacta
        self.writer.flush()?;
        self.writer.seek(SeekFrom::Start(0))?;

        // DSD chunk (28 bytes)
        self.writer.write_all(b"DSD ")?;
        self.writer.write_all(&28u64.to_le_bytes())?;
        self.writer.write_all(&total_file_size.to_le_bytes())?;
        self.writer.write_all(&metadata_offset.to_le_bytes())?;

        // fmt chunk (52 bytes)
        self.writer.write_all(b"fmt ")?;
        self.writer.write_all(&52u64.to_le_bytes())?;
        self.writer.write_all(&1u32.to_le_bytes())?; // format version 1
        self.writer.write_all(&0u32.to_le_bytes())?; // format ID 0 (DSD raw)
        self.writer
            .write_all(&dsf_channel_type(self.channels).to_le_bytes())?;
        self.writer.write_all(&(self.channels as u32).to_le_bytes())?;
        self.writer.write_all(&self.sample_rate.to_le_bytes())?;
        self.writer.write_all(&1u32.to_le_bytes())?; // bits_per_sample = 1 (LSB-first)
        self.writer.write_all(&sample_count.to_le_bytes())?;
        self.writer
            .write_all(&(DSF_BLOCK_SIZE as u32).to_le_bytes())?;
        self.writer.write_all(&0u32.to_le_bytes())?; // reserved

        // data chunk header (12 bytes)
        self.writer.write_all(b"data")?;
        self.writer.write_all(&data_chunk_size.to_le_bytes())?;
        self.writer.flush()?;

        self.finished = true;
        Ok(sample_count)
    }
}

/// Actualiza únicamente los metadatos ID3v2 de un archivo DSF existente en su lugar (sin recodificar audio).
pub fn update_dsf_metadata_in_place(path: &Path, metadata: &TrackMetadata) -> MoonResult<()> {
    let reader = DsfReader::open(path)?;
    let header = reader.header.clone();
    drop(reader);

    let data_end = header.data_offset + header.data_byte_len;
    let id3_bytes = if has_any_metadata(metadata) {
        encode_id3v2_bytes(metadata)?
    } else {
        Vec::new()
    };

    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)?;

    let (metadata_offset, new_file_size) = if id3_bytes.is_empty() {
        file.set_len(data_end)?;
        (0u64, data_end)
    } else {
        file.seek(SeekFrom::Start(data_end))?;
        file.write_all(&id3_bytes)?;
        let end_pos = data_end + id3_bytes.len() as u64;
        file.set_len(end_pos)?;
        (data_end, end_pos)
    };

    // Actualizar total_file_size (offset 12) y metadata_offset (offset 20)
    file.seek(SeekFrom::Start(12))?;
    file.write_all(&new_file_size.to_le_bytes())?;
    file.write_all(&metadata_offset.to_le_bytes())?;
    file.flush()?;
    Ok(())
}

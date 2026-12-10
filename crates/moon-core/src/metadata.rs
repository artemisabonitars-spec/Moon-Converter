use crate::error::{MoonError, MoonResult};
use crate::types::{CoverArt, TrackMetadata};
use base64::Engine;
use id3::frame::{Comment, Picture, PictureType};
use id3::{Tag, TagLike, Version};
use std::io::Cursor;
use std::path::Path;

/// Lee metadatos ID3v2 desde un bloque de bytes crudos (por ejemplo el bloque ID3 de un archivo DSF o DFF).
pub fn parse_id3v2_bytes(bytes: &[u8]) -> MoonResult<TrackMetadata> {
    if bytes.len() < 10 || &bytes[0..3] != b"ID3" {
        return Ok(TrackMetadata::default());
    }
    let mut cursor = Cursor::new(bytes);
    let tag = Tag::read_from2(&mut cursor).map_err(|e| MoonError::Metadata(e.to_string()))?;
    Ok(tag_to_metadata(&tag))
}

/// Serializa `TrackMetadata` en bytes ID3v2.3 listos para incrustar en un archivo DSF o DFF.
pub fn encode_id3v2_bytes(meta: &TrackMetadata) -> MoonResult<Vec<u8>> {
    let tag = metadata_to_tag(meta)?;
    let mut buf = Vec::new();
    tag.write_to(&mut buf, Version::Id3v23)
        .map_err(|e| MoonError::Metadata(e.to_string()))?;
    Ok(buf)
}

/// Carga una imagen de portada desde disco y la codifica en `CoverArt`.
pub fn load_cover_from_path(path: &Path) -> MoonResult<CoverArt> {
    let bytes = std::fs::read(path)?;
    let mime_type = detect_image_mime(&bytes, path);
    let data_base64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(CoverArt {
        mime_type,
        data_base64,
    })
}

pub fn detect_image_mime(bytes: &[u8], path: &Path) -> String {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png".to_string();
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return "image/jpeg".to_string();
    }
    if bytes.starts_with(b"RIFF") && bytes.len() > 12 && &bytes[8..12] == b"WEBP" {
        return "image/webp".to_string();
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png".to_string(),
        Some("webp") => "image/webp".to_string(),
        _ => "image/jpeg".to_string(),
    }
}

pub fn tag_to_metadata(tag: &Tag) -> TrackMetadata {
    let mut meta = TrackMetadata {
        title: tag.title().unwrap_or_default().to_string(),
        artist: tag.artist().unwrap_or_default().to_string(),
        album: tag.album().unwrap_or_default().to_string(),
        album_artist: tag.album_artist().unwrap_or_default().to_string(),
        track_number: tag.track(),
        total_tracks: tag.total_tracks(),
        disc_number: tag.disc(),
        total_discs: tag.total_discs(),
        year: tag
            .year()
            .or_else(|| tag.date_recorded().map(|d| d.year))
            .or_else(|| tag.date_released().map(|d| d.year)),
        genre: tag.genre_parsed().map(|g| g.to_string()).unwrap_or_default(),
        composer: tag
            .get("TCOM")
            .and_then(|f| f.content().text())
            .unwrap_or_default()
            .to_string(),
        comment: tag
            .comments()
            .next()
            .map(|c| c.text.clone())
            .unwrap_or_default(),
        cover: None,
    };

    if let Some(pic) = tag
        .pictures()
        .find(|p| p.picture_type == PictureType::CoverFront)
        .or_else(|| tag.pictures().next())
    {
        meta.cover = Some(CoverArt {
            mime_type: if pic.mime_type.is_empty() {
                "image/jpeg".to_string()
            } else {
                pic.mime_type.clone()
            },
            data_base64: base64::engine::general_purpose::STANDARD.encode(&pic.data),
        });
    }

    meta
}

pub fn metadata_to_tag(meta: &TrackMetadata) -> MoonResult<Tag> {
    let mut tag = Tag::new();
    if !meta.title.trim().is_empty() {
        tag.set_title(meta.title.trim());
    }
    if !meta.artist.trim().is_empty() {
        tag.set_artist(meta.artist.trim());
    }
    if !meta.album.trim().is_empty() {
        tag.set_album(meta.album.trim());
    }
    if !meta.album_artist.trim().is_empty() {
        tag.set_album_artist(meta.album_artist.trim());
    }
    if let Some(t) = meta.track_number {
        tag.set_track(t);
    }
    if let Some(tt) = meta.total_tracks {
        tag.set_total_tracks(tt);
    }
    if let Some(d) = meta.disc_number {
        tag.set_disc(d);
    }
    if let Some(td) = meta.total_discs {
        tag.set_total_discs(td);
    }
    if let Some(y) = meta.year {
        tag.set_year(y);
    }
    if !meta.genre.trim().is_empty() {
        tag.set_genre(meta.genre.trim());
    }
    if !meta.composer.trim().is_empty() {
        tag.set_text("TCOM", meta.composer.trim());
    }
    if !meta.comment.trim().is_empty() {
        tag.add_frame(Comment {
            lang: "spa".to_string(),
            description: String::new(),
            text: meta.comment.trim().to_string(),
        });
    }
    if let Some(cover) = &meta.cover {
        let data = base64::engine::general_purpose::STANDARD
            .decode(&cover.data_base64)
            .map_err(|e| MoonError::Metadata(format!("Portada base64 inválida: {e}")))?;
        tag.add_frame(Picture {
            mime_type: cover.mime_type.clone(),
            picture_type: PictureType::CoverFront,
            description: "Cover".to_string(),
            data,
        });
    }
    Ok(tag)
}

/// Determina si los metadatos contienen al menos un campo útil.
pub fn has_any_metadata(meta: &TrackMetadata) -> bool {
    !meta.title.trim().is_empty()
        || !meta.artist.trim().is_empty()
        || !meta.album.trim().is_empty()
        || !meta.album_artist.trim().is_empty()
        || meta.track_number.is_some()
        || meta.year.is_some()
        || !meta.genre.trim().is_empty()
        || !meta.composer.trim().is_empty()
        || !meta.comment.trim().is_empty()
        || meta.cover.is_some()
}

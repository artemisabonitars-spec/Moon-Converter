import { CopyCheck, Disc3, ImagePlus, Save, Trash2 } from "lucide-react";
import { useState } from "react";
import { api } from "../api";
import { useConverterStore } from "../store";
import type { QueueTrack } from "../types";
import styles from "./MetadataEditor.module.css";

export function MetadataEditor({ track }: { track: QueueTrack }) {
  const updateMeta = useConverterStore((s) => s.updateTrackMetadata);
  const applyAlbumToAll = useConverterStore((s) => s.applyAlbumMetadataToAll);
  const notify = useConverterStore((s) => s.notify);
  const trackCount = useConverterStore((s) => s.tracks.length);

  const [saving, setSaving] = useState(false);

  const { metadata, source } = track;

  const handlePickCover = async () => {
    try {
      const path = await api.pickCoverImage();
      if (!path) return;
      const cover = await api.loadCoverImage(path);
      updateMeta(source.id, { cover });
    } catch (e) {
      notify("error", `No se pudo cargar la portada: ${String(e)}`);
    }
  };

  const handleSaveInPlace = async () => {
    if (source.format !== "dsf") return;
    setSaving(true);
    try {
      await api.saveDsfMetadata(source.path, metadata);
      notify("info", "Metadatos ID3v2 guardados directamente en el archivo DSF");
    } catch (e) {
      notify("error", `Error al guardar metadatos: ${String(e)}`);
    } finally {
      setSaving(false);
    }
  };

  const setNum = (field: "track_number" | "total_tracks" | "disc_number" | "year", raw: string) => {
    const trimmed = raw.trim();
    if (!trimmed) {
      updateMeta(source.id, { [field]: null });
      return;
    }
    const n = Number(trimmed);
    if (Number.isFinite(n)) {
      updateMeta(source.id, { [field]: Math.trunc(n) });
    }
  };

  const coverUrl = metadata.cover
    ? `data:${metadata.cover.mime_type};base64,${metadata.cover.data_base64}`
    : null;

  return (
    <div className={styles.wrap}>
      <div className={styles.topRow}>
        <div className={styles.coverBox}>
          {coverUrl ? (
            <img src={coverUrl} alt="Portada" className={styles.coverImg} />
          ) : (
            <div className={styles.coverEmpty}>
              <Disc3 size={28} strokeWidth={1.3} />
            </div>
          )}
        </div>

        <div className={styles.coverActions}>
          <span className="eyebrow">Portada incrustada (ID3v2)</span>
          <div className={styles.btnStack}>
            <button type="button" className={styles.btn} onClick={() => void handlePickCover()}>
              <ImagePlus size={14} />
              <span>Elegir imagen</span>
            </button>
            {coverUrl && (
              <button
                type="button"
                className={styles.btnGhost}
                onClick={() => updateMeta(source.id, { cover: null })}
              >
                <Trash2 size={13} />
                <span>Quitar</span>
              </button>
            )}
          </div>
          <p className={styles.caption}>
            Se incrusta como carátula frontal en los archivos DSF generados.
          </p>
        </div>
      </div>

      <div className={styles.form}>
        <label className={styles.field}>
          <span className="eyebrow">Título</span>
          <input
            value={metadata.title}
            onChange={(e) => updateMeta(source.id, { title: e.target.value })}
            placeholder="Título de la canción"
          />
        </label>

        <div className={styles.row2}>
          <label className={styles.field}>
            <span className="eyebrow">Artista</span>
            <input
              value={metadata.artist}
              onChange={(e) => updateMeta(source.id, { artist: e.target.value })}
              placeholder="Intérprete"
            />
          </label>
          <label className={styles.field}>
            <span className="eyebrow">Artista del álbum</span>
            <input
              value={metadata.album_artist}
              onChange={(e) => updateMeta(source.id, { album_artist: e.target.value })}
              placeholder="Artista principal"
            />
          </label>
        </div>

        <label className={styles.field}>
          <span className="eyebrow">Álbum</span>
          <input
            value={metadata.album}
            onChange={(e) => updateMeta(source.id, { album: e.target.value })}
            placeholder="Nombre del álbum"
          />
        </label>

        <div className={styles.row4}>
          <label className={styles.field}>
            <span className="eyebrow">Pista</span>
            <input
              inputMode="numeric"
              className="num"
              value={metadata.track_number ?? ""}
              onChange={(e) => setNum("track_number", e.target.value)}
              placeholder="1"
            />
          </label>
          <label className={styles.field}>
            <span className="eyebrow">De</span>
            <input
              inputMode="numeric"
              className="num"
              value={metadata.total_tracks ?? ""}
              onChange={(e) => setNum("total_tracks", e.target.value)}
              placeholder="12"
            />
          </label>
          <label className={styles.field}>
            <span className="eyebrow">Disco</span>
            <input
              inputMode="numeric"
              className="num"
              value={metadata.disc_number ?? ""}
              onChange={(e) => setNum("disc_number", e.target.value)}
              placeholder="1"
            />
          </label>
          <label className={styles.field}>
            <span className="eyebrow">Año</span>
            <input
              inputMode="numeric"
              className="num"
              value={metadata.year ?? ""}
              onChange={(e) => setNum("year", e.target.value)}
              placeholder="2025"
            />
          </label>
        </div>

        <div className={styles.row2}>
          <label className={styles.field}>
            <span className="eyebrow">Género</span>
            <input
              value={metadata.genre}
              onChange={(e) => updateMeta(source.id, { genre: e.target.value })}
              placeholder="Jazz, Classical…"
            />
          </label>
          <label className={styles.field}>
            <span className="eyebrow">Compositor</span>
            <input
              value={metadata.composer}
              onChange={(e) => updateMeta(source.id, { composer: e.target.value })}
              placeholder="Opcional"
            />
          </label>
        </div>

        <label className={styles.field}>
          <span className="eyebrow">Comentario</span>
          <input
            value={metadata.comment}
            onChange={(e) => updateMeta(source.id, { comment: e.target.value })}
            placeholder="Notas de masterización o edición"
          />
        </label>
      </div>

      <div className={styles.footerActions}>
        {trackCount > 1 && (
          <button
            type="button"
            className={styles.btn}
            onClick={() => {
              applyAlbumToAll(source.id);
              notify("info", "Álbum, artista, año, género y portada aplicados a toda la cola");
            }}
          >
            <CopyCheck size={14} />
            <span>Aplicar álbum a todas</span>
          </button>
        )}

        {source.format === "dsf" && (
          <button
            type="button"
            className={styles.btnPrimary}
            onClick={() => void handleSaveInPlace()}
            disabled={saving}
          >
            <Save size={14} />
            <span>{saving ? "Guardando…" : "Guardar etiquetas en DSF"}</span>
          </button>
        )}
      </div>
    </div>
  );
}

import { getCurrentWebview } from "@tauri-apps/api/webview";
import {
  CheckCircle2,
  Disc3,
  FolderOpen,
  Moon,
  Plus,
  Scissors,
  Sliders,
  Square,
  Sun,
  Tag,
  Trash2,
  Upload,
  X,
  AlertCircle,
  Play,
} from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { api } from "./api";
import styles from "./App.module.css";
import { DspSettings } from "./components/DspSettings";
import { Wordmark } from "./components/Logo";
import { MetadataEditor } from "./components/MetadataEditor";
import { WaveformTrimmer } from "./components/WaveformTrimmer";
import { useConverterStore } from "./store";
import { formatBytes, formatDurationMs, type QueueTrack } from "./types";

export default function App() {
  const tracks = useConverterStore((s) => s.tracks);
  const activeTrackId = useConverterStore((s) => s.activeTrackId);
  const activeTab = useConverterStore((s) => s.activeTab);
  const theme = useConverterStore((s) => s.theme);
  const config = useConverterStore((s) => s.config);
  const isConverting = useConverterStore((s) => s.isConverting);
  const isInspecting = useConverterStore((s) => s.isInspecting);
  const notice = useConverterStore((s) => s.notice);

  const setTheme = useConverterStore((s) => s.setTheme);
  const setActiveTab = useConverterStore((s) => s.setActiveTab);
  const setActiveTrackId = useConverterStore((s) => s.setActiveTrackId);
  const setInspecting = useConverterStore((s) => s.setInspecting);
  const setConverting = useConverterStore((s) => s.setConverting);
  const addSources = useConverterStore((s) => s.addSources);
  const removeTrack = useConverterStore((s) => s.removeTrack);
  const clearQueue = useConverterStore((s) => s.clearQueue);
  const toggleTrackSelected = useConverterStore((s) => s.toggleTrackSelected);
  const selectAllTracks = useConverterStore((s) => s.selectAllTracks);
  const applyProgressEvent = useConverterStore((s) => s.applyProgressEvent);
  const resetStatusesForRun = useConverterStore((s) => s.resetStatusesForRun);
  const notify = useConverterStore((s) => s.notify);
  const clearNotice = useConverterStore((s) => s.clearNotice);

  const [dragOver, setDragOver] = useState(false);

  const activeTrack: QueueTrack | null =
    tracks.find((t) => t.source.id === activeTrackId) ?? tracks[0] ?? null;

  const selectedTracks = tracks.filter((t) => t.selected);

  const ingestPaths = useCallback(
    async (paths: string[]) => {
      if (paths.length === 0) return;
      setInspecting(true);
      try {
        const found = await api.inspectFiles(paths);
        addSources(found);
        notify(
          "info",
          found.length === 1
            ? `Se añadió «${found[0].metadata.title}»`
            : `Se añadieron ${found.length} pistas a la cola`,
        );
      } catch (e) {
        notify("error", String(e));
      } finally {
        setInspecting(false);
      }
    },
    [addSources, notify, setInspecting],
  );

  // Suscripción a eventos de progreso de Rust + Drag & Drop nativo de archivos
  useEffect(() => {
    let unlistenProgress: (() => void) | null = null;
    let unlistenDrop: (() => void) | null = null;

    api.onProgress((ev) => applyProgressEvent(ev)).then((fn) => {
      unlistenProgress = fn;
    });

    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type === "over") {
          setDragOver(true);
        } else if (event.payload.type === "leave") {
          setDragOver(false);
        } else if (event.payload.type === "drop") {
          setDragOver(false);
          void ingestPaths(event.payload.paths);
        }
      })
      .then((fn) => {
        unlistenDrop = fn;
      })
      .catch(() => {
        // Fuera del entorno Tauri (vista previa web)
      });

    return () => {
      unlistenProgress?.();
      unlistenDrop?.();
    };
  }, [applyProgressEvent, ingestPaths]);

  // Archivos recibidos al abrirse, o con la ventana ya abierta (p. ej. desde Moon Player)
  useEffect(() => {
    const receive = () =>
      api
        .takeOpenedFiles()
        .then(ingestPaths)
        .catch((e) => notify("error", String(e)));
    const listening = api.onFilesOpened(receive);
    // Primero se escucha y luego se recoge: así no se pierde lo que llegue entre medias.
    listening.then(receive).catch(() => {
      // Fuera del entorno Tauri (vista previa web)
    });
    return () => void listening.then((stop) => stop()).catch(() => {});
  }, [ingestPaths, notify]);

  const handleAddFiles = async () => {
    try {
      const paths = await api.pickAudioFiles();
      await ingestPaths(paths);
    } catch (e) {
      notify("error", String(e));
    }
  };

  const handleStartConversion = async () => {
    if (selectedTracks.length === 0 || isConverting) return;
    setConverting(true);
    resetStatusesForRun(selectedTracks.map((t) => t.source.id));
    try {
      const jobs = selectedTracks.map((t) => ({
        source: t.source,
        metadata: t.metadata,
        trim: t.trim,
      }));
      const outcomes = await api.startBatchConversion(jobs, config);
      const errors = outcomes.filter((o) => o.error);
      if (errors.length === 0) {
        notify(
          "info",
          outcomes.length === 1
            ? "Conversión completada con éxito"
            : `${outcomes.length} pistas convertidas con éxito`,
        );
      } else {
        notify(
          "error",
          `${outcomes.length - errors.length} completadas, ${errors.length} con error`,
        );
      }
    } catch (e) {
      notify("error", `Error durante la conversión: ${String(e)}`);
    } finally {
      setConverting(false);
    }
  };

  const handleCancel = async () => {
    await api.cancelConversion();
    notify("info", "Cancelando conversión…");
  };

  const allSelected = tracks.length > 0 && selectedTracks.length === tracks.length;

  return (
    <div className={styles.shell}>
      {/* Barra superior minimalista estilo Moon Player */}
      <header className={styles.topbar}>
        <div className={styles.brand}>
          <Wordmark />
        </div>

        <div className={styles.topActions}>
          <button
            type="button"
            className={styles.secondaryBtn}
            onClick={() => void handleAddFiles()}
            disabled={isInspecting || isConverting}
          >
            <Plus size={15} />
            <span>{isInspecting ? "Analizando…" : "Añadir archivos / ISO"}</span>
          </button>

          <button
            type="button"
            className={styles.iconBtn}
            title={theme === "dark" ? "Cambiar a tema claro" : "Cambiar a tema oscuro"}
            onClick={() => setTheme(theme === "dark" ? "light" : "dark")}
          >
            {theme === "dark" ? <Sun size={16} /> : <Moon size={16} />}
          </button>

          {isConverting ? (
            <button
              type="button"
              className={styles.cancelBtn}
              onClick={() => void handleCancel()}
            >
              <Square size={13} />
              <span>Cancelar</span>
            </button>
          ) : (
            <button
              type="button"
              className={styles.primaryBtn}
              disabled={selectedTracks.length === 0}
              onClick={() => void handleStartConversion()}
            >
              <Play size={13} />
              <span>
                Convertir{selectedTracks.length > 0 ? ` (${selectedTracks.length})` : ""}
              </span>
            </button>
          )}
        </div>
      </header>

      {/* Cuerpo dividido: Cola a la izquierda + Inspector (Recorte / Metadatos / DSP) a la derecha */}
      <div className={styles.workspace}>
        <main className={`${styles.queuePane} ${dragOver ? styles.dropActive : ""}`}>
          {tracks.length === 0 ? (
            <div className={styles.emptyState} onClick={() => void handleAddFiles()}>
              <div className={styles.emptyIcon}>
                <Upload size={26} strokeWidth={1.4} />
              </div>
              <h1 className={styles.emptyTitle}>Arrastra tu música de alta fidelidad aquí</h1>
              <p className={styles.emptySubtitle}>
                DFF a DSF sin pérdida · PCM (WAV, FLAC, AIFF, ALAC) a DSD64–512 · Extracción
                nativa de imágenes SACD ISO
              </p>
              <span className={styles.emptyCta}>Seleccionar archivos o SACD ISO</span>
            </div>
          ) : (
            <>
              <div className={styles.queueHeader}>
                <label className={styles.selectAll}>
                  <input
                    type="checkbox"
                    checked={allSelected}
                    onChange={(e) => selectAllTracks(e.target.checked)}
                    disabled={isConverting}
                  />
                  <span className="eyebrow">
                    Cola · {selectedTracks.length} de {tracks.length} seleccionadas
                  </span>
                </label>

                <button
                  type="button"
                  className={styles.clearBtn}
                  onClick={clearQueue}
                  disabled={isConverting}
                >
                  <Trash2 size={13} />
                  <span>Limpiar</span>
                </button>
              </div>

              <div className={styles.trackList}>
                {tracks.map((tr) => {
                  const isActive = activeTrack?.source.id === tr.source.id;
                  const coverUrl = tr.metadata.cover
                    ? `data:${tr.metadata.cover.mime_type};base64,${tr.metadata.cover.data_base64}`
                    : null;

                  return (
                    <div
                      key={tr.source.id}
                      className={`${styles.trackRow} ${isActive ? styles.trackActive : ""}`}
                      onClick={() => setActiveTrackId(tr.source.id)}
                    >
                      <input
                        type="checkbox"
                        className={styles.trackCheck}
                        checked={tr.selected}
                        disabled={isConverting}
                        onClick={(e) => e.stopPropagation()}
                        onChange={() => toggleTrackSelected(tr.source.id)}
                      />

                      <div className={styles.thumb}>
                        {coverUrl ? (
                          <img src={coverUrl} alt="" />
                        ) : (
                          <Disc3 size={16} strokeWidth={1.4} />
                        )}
                      </div>

                      <div className={styles.trackMeta}>
                        <div className={styles.trackTitleRow}>
                          <span className={styles.trackTitle}>
                            {tr.metadata.track_number ? (
                              <span className={`${styles.trackNum} num`}>
                                {String(tr.metadata.track_number).padStart(2, "0")}
                              </span>
                            ) : null}
                            {tr.metadata.title || "Sin título"}
                          </span>

                          <span
                            className={`${styles.badge} ${
                              tr.source.format === "dsf" ||
                              tr.source.format === "dff" ||
                              tr.source.format === "sacdiso"
                                ? styles.badgeDsd
                                : styles.badgePcm
                            }`}
                          >
                            {tr.source.format_badge}
                          </span>

                          {tr.trim.enabled && tr.trim.start_ms > 0 && (
                            <span className={`${styles.trimPill} num`} title="Recorte de silencio activo">
                              <Scissors size={10} />-{Math.round(tr.trim.start_ms)} ms
                            </span>
                          )}
                        </div>

                        <div className={styles.trackSub}>
                          <span>
                            {[tr.metadata.artist, tr.metadata.album].filter(Boolean).join(" · ") ||
                              tr.source.path.split(/[\\/]/).pop()}
                          </span>
                          <span className="num">
                            {formatDurationMs(tr.source.duration_ms)} · {tr.source.channels} ch ·{" "}
                            {formatBytes(tr.source.file_size_bytes)}
                          </span>
                        </div>

                        {tr.status === "converting" && (
                          <div className={styles.progressWrap}>
                            <div className={styles.progressTrack}>
                              <div
                                className={styles.progressFill}
                                style={{ width: `${Math.round(tr.progress * 100)}%` }}
                              />
                            </div>
                            <span className={`${styles.progressText} num`}>
                              {tr.stage} {Math.round(tr.progress * 100)}%
                            </span>
                          </div>
                        )}

                        {tr.status === "error" && tr.error && (
                          <div className={styles.errorRow}>
                            <AlertCircle size={12} />
                            <span>{tr.error}</span>
                          </div>
                        )}
                      </div>

                      <div className={styles.rowActions} onClick={(e) => e.stopPropagation()}>
                        {tr.status === "done" && tr.outputPath && (
                          <button
                            type="button"
                            className={styles.doneBtn}
                            title="Mostrar archivo generado en carpeta"
                            onClick={() => void api.revealFile(tr.outputPath!)}
                          >
                            <CheckCircle2 size={15} />
                            <FolderOpen size={13} />
                          </button>
                        )}
                        <button
                          type="button"
                          className={styles.removeBtn}
                          title="Quitar de la cola"
                          disabled={isConverting}
                          onClick={() => removeTrack(tr.source.id)}
                        >
                          <X size={14} />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </main>

        {/* Panel lateral derecho: Recorte / Metadatos / DSP */}
        <aside className={styles.inspector}>
          <nav className={styles.tabs}>
            <button
              type="button"
              className={`${styles.tab} ${activeTab === "trim" ? styles.tabOn : ""}`}
              onClick={() => setActiveTab("trim")}
            >
              <Scissors size={14} />
              <span>Recorte</span>
            </button>
            <button
              type="button"
              className={`${styles.tab} ${activeTab === "metadata" ? styles.tabOn : ""}`}
              onClick={() => setActiveTab("metadata")}
            >
              <Tag size={14} />
              <span>Metadatos</span>
            </button>
            <button
              type="button"
              className={`${styles.tab} ${activeTab === "dsp" ? styles.tabOn : ""}`}
              onClick={() => setActiveTab("dsp")}
            >
              <Sliders size={14} />
              <span>Conversión</span>
            </button>
          </nav>

          <div className={styles.inspectorBody}>
            {activeTab === "dsp" ? (
              <DspSettings activeTrack={activeTrack} />
            ) : !activeTrack ? (
              <div className={styles.inspectorEmpty}>
                <p>Selecciona o añade una pista para editar sus metadatos o recortar silencios.</p>
              </div>
            ) : activeTab === "trim" ? (
              <WaveformTrimmer track={activeTrack} />
            ) : (
              <MetadataEditor track={activeTrack} />
            )}
          </div>
        </aside>
      </div>

      {/* Aviso discreto inferior */}
      {notice && (
        <div
          className={`${styles.toast} ${notice.kind === "error" ? styles.toastError : ""}`}
          role="status"
        >
          <span>{notice.text}</span>
          <button type="button" onClick={clearNotice} aria-label="Cerrar aviso">
            <X size={14} />
          </button>
        </div>
      )}
    </div>
  );
}

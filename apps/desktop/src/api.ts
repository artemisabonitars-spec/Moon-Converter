import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  ConversionConfig,
  ConversionJob,
  ConversionOutcome,
  CoverArt,
  ProgressEvent,
  TrackMetadata,
  TrackSourceInfo,
  WaveformData,
} from "./types";

export const api = {
  async pickAudioFiles(): Promise<string[]> {
    const picked = await open({
      multiple: true,
      title: "Seleccionar archivos de audio o imágenes SACD ISO",
      filters: [
        {
          name: "Audio de alta fidelidad y SACD ISO",
          extensions: ["dsf", "dff", "iso", "wav", "flac", "aiff", "aif", "m4a", "mp3", "ogg"],
        },
        { name: "DSD / SACD", extensions: ["dsf", "dff", "iso"] },
        { name: "PCM sin pérdida", extensions: ["wav", "flac", "aiff", "aif", "m4a"] },
      ],
    });
    if (!picked) return [];
    return Array.isArray(picked) ? picked : [picked];
  },

  async pickOutputFolder(): Promise<string | null> {
    const picked = await open({
      directory: true,
      multiple: false,
      title: "Elegir carpeta de salida",
    });
    return typeof picked === "string" ? picked : null;
  },

  async pickCoverImage(): Promise<string | null> {
    const picked = await open({
      multiple: false,
      title: "Seleccionar portada del álbum",
      filters: [{ name: "Imágenes", extensions: ["jpg", "jpeg", "png", "webp"] }],
    });
    return typeof picked === "string" ? picked : null;
  },

  async inspectFiles(paths: string[]): Promise<TrackSourceInfo[]> {
    return invoke<TrackSourceInfo[]>("inspect_files", { paths });
  },

  async analyzeWaveform(
    source: TrackSourceInfo,
    windowStartMs: number,
    windowEndMs: number | null,
    bins: number,
    thresholdDb: number,
    preRollMs: number,
  ): Promise<WaveformData> {
    return invoke<WaveformData>("analyze_waveform", {
      source,
      windowStartMs,
      windowEndMs,
      bins,
      thresholdDb,
      preRollMs,
    });
  },

  async previewAudio(
    source: TrackSourceInfo,
    startMs: number,
    durationMs: number,
  ): Promise<string> {
    return invoke<string>("preview_audio", { source, startMs, durationMs });
  },

  async loadCoverImage(path: string): Promise<CoverArt> {
    return invoke<CoverArt>("load_cover_image", { path });
  },

  async saveDsfMetadata(path: string, metadata: TrackMetadata): Promise<void> {
    return invoke<void>("save_dsf_metadata", { path, metadata });
  },

  async startBatchConversion(
    jobs: ConversionJob[],
    config: ConversionConfig,
  ): Promise<ConversionOutcome[]> {
    return invoke<ConversionOutcome[]>("start_batch_conversion", { jobs, config });
  },

  async cancelConversion(): Promise<void> {
    return invoke<void>("cancel_conversion");
  },

  async revealFile(path: string): Promise<void> {
    return revealItemInDir(path);
  },

  /** Archivos con los que se abrió el programa (p. ej. desde Moon Player); se entregan una vez. */
  async takeOpenedFiles(): Promise<string[]> {
    return invoke<string[]>("take_opened_files");
  },

  onFilesOpened(cb: () => void): Promise<UnlistenFn> {
    return listen("files-opened", cb);
  },

  onProgress(cb: (ev: ProgressEvent) => void): Promise<UnlistenFn> {
    return listen<ProgressEvent>("conversion-progress", (event) => cb(event.payload));
  },
};

import { create } from "zustand";
import type {
  ConversionConfig,
  ProgressEvent,
  QueueTrack,
  TrackMetadata,
  TrackSourceInfo,
  TrimConfig,
} from "./types";

export type InspectorTab = "trim" | "metadata" | "dsp";
export type ThemeMode = "dark" | "light";

export interface Notice {
  id: number;
  kind: "info" | "error";
  text: string;
}

const DEFAULT_TRIM: TrimConfig = {
  enabled: false,
  mode: "auto",
  threshold_db: -60,
  pre_roll_ms: 40,
  trim_end: false,
  start_ms: 0,
  end_ms: null,
  fade_in_ms: 5,
};

const DEFAULT_CONFIG: ConversionConfig = {
  output_format: "dsf",
  dsd_rate: "direct",
  filter_phase: "linear",
  modulator: "clans5th",
  gain_db: -6.0,
  dc_blocker: true,
  pcm_sample_rate: 88_200,
  pcm_bit_depth: 24,
  output_dir: null,
  create_album_subfolder: true,
};

interface AppState {
  tracks: QueueTrack[];
  activeTrackId: string | null;
  activeTab: InspectorTab;
  theme: ThemeMode;
  config: ConversionConfig;
  isConverting: boolean;
  isInspecting: boolean;
  notice: Notice | null;

  setTheme: (theme: ThemeMode) => void;
  setActiveTab: (tab: InspectorTab) => void;
  setActiveTrackId: (id: string | null) => void;
  setInspecting: (v: boolean) => void;
  setConverting: (v: boolean) => void;
  notify: (kind: "info" | "error", text: string) => void;
  clearNotice: () => void;

  addSources: (sources: TrackSourceInfo[]) => void;
  removeTrack: (id: string) => void;
  clearQueue: () => void;
  toggleTrackSelected: (id: string) => void;
  selectAllTracks: (selected: boolean) => void;

  updateTrackMetadata: (id: string, patch: Partial<TrackMetadata>) => void;
  applyAlbumMetadataToAll: (sourceId: string) => void;
  updateTrackTrim: (id: string, patch: Partial<TrimConfig>) => void;
  applyTrimSettingsToAll: (trim: TrimConfig) => void;

  updateConfig: (patch: Partial<ConversionConfig>) => void;
  applyProgressEvent: (ev: ProgressEvent) => void;
  resetStatusesForRun: (ids: string[]) => void;
}

let noticeSeq = 1;

export const useConverterStore = create<AppState>((set) => ({
  tracks: [],
  activeTrackId: null,
  activeTab: "trim",
  theme: "dark",
  config: DEFAULT_CONFIG,
  isConverting: false,
  isInspecting: false,
  notice: null,

  setTheme: (theme) => {
    document.documentElement.setAttribute("data-theme", theme);
    set({ theme });
  },

  setActiveTab: (activeTab) => set({ activeTab }),
  setActiveTrackId: (activeTrackId) => set({ activeTrackId }),
  setInspecting: (isInspecting) => set({ isInspecting }),
  setConverting: (isConverting) => set({ isConverting }),

  notify: (kind, text) => {
    const id = noticeSeq++;
    set({ notice: { id, kind, text } });
    window.setTimeout(() => {
      set((s) => (s.notice?.id === id ? { notice: null } : s));
    }, 4500);
  },

  clearNotice: () => set({ notice: null }),

  addSources: (sources) =>
    set((state) => {
      const existing = new Set(state.tracks.map((t) => t.source.id));
      const added: QueueTrack[] = [];
      for (const src of sources) {
        if (existing.has(src.id)) continue;
        existing.add(src.id);
        const leading = src.detected_leading_silence_ms ?? 0;
        added.push({
          source: src,
          metadata: { ...src.metadata },
          trim: {
            ...DEFAULT_TRIM,
            start_ms: leading > 80 ? Math.round(leading) : 0,
          },
          selected: true,
          status: "idle",
          stage: "",
          progress: 0,
          outputPath: null,
          error: null,
        });
      }
      const nextTracks = [...state.tracks, ...added];
      const nextActive = state.activeTrackId ?? added[0]?.source.id ?? null;
      return { tracks: nextTracks, activeTrackId: nextActive };
    }),

  removeTrack: (id) =>
    set((state) => {
      const tracks = state.tracks.filter((t) => t.source.id !== id);
      const activeTrackId =
        state.activeTrackId === id ? (tracks[0]?.source.id ?? null) : state.activeTrackId;
      return { tracks, activeTrackId };
    }),

  clearQueue: () => set({ tracks: [], activeTrackId: null }),

  toggleTrackSelected: (id) =>
    set((state) => ({
      tracks: state.tracks.map((t) =>
        t.source.id === id ? { ...t, selected: !t.selected } : t,
      ),
    })),

  selectAllTracks: (selected) =>
    set((state) => ({
      tracks: state.tracks.map((t) => ({ ...t, selected })),
    })),

  updateTrackMetadata: (id, patch) =>
    set((state) => ({
      tracks: state.tracks.map((t) =>
        t.source.id === id ? { ...t, metadata: { ...t.metadata, ...patch } } : t,
      ),
    })),

  applyAlbumMetadataToAll: (sourceId) =>
    set((state) => {
      const ref = state.tracks.find((t) => t.source.id === sourceId);
      if (!ref) return state;
      const { album, artist, album_artist, year, genre, composer, cover } = ref.metadata;
      return {
        tracks: state.tracks.map((t) => ({
          ...t,
          metadata: {
            ...t.metadata,
            album: album || t.metadata.album,
            artist: artist || t.metadata.artist,
            album_artist: album_artist || t.metadata.album_artist,
            year: year ?? t.metadata.year,
            genre: genre || t.metadata.genre,
            composer: composer || t.metadata.composer,
            cover: cover ?? t.metadata.cover,
          },
        })),
      };
    }),

  updateTrackTrim: (id, patch) =>
    set((state) => ({
      tracks: state.tracks.map((t) =>
        t.source.id === id ? { ...t, trim: { ...t.trim, ...patch } } : t,
      ),
    })),

  applyTrimSettingsToAll: (trim) =>
    set((state) => ({
      tracks: state.tracks.map((t) => ({
        ...t,
        trim: {
          ...t.trim,
          enabled: trim.enabled,
          mode: trim.mode,
          threshold_db: trim.threshold_db,
          pre_roll_ms: trim.pre_roll_ms,
          trim_end: trim.trim_end,
          fade_in_ms: trim.fade_in_ms,
          ...(trim.mode === "manual" ? { start_ms: trim.start_ms } : {}),
        },
      })),
    })),

  updateConfig: (patch) =>
    set((state) => ({ config: { ...state.config, ...patch } })),

  resetStatusesForRun: (ids) =>
    set((state) => {
      const setIds = new Set(ids);
      return {
        tracks: state.tracks.map((t) =>
          setIds.has(t.source.id)
            ? {
                ...t,
                status: "converting",
                stage: "En cola…",
                progress: 0,
                outputPath: null,
                error: null,
              }
            : t,
        ),
      };
    }),

  applyProgressEvent: (ev) =>
    set((state) => ({
      tracks: state.tracks.map((t) => {
        if (t.source.id !== ev.track_id) return t;
        return {
          ...t,
          stage: ev.stage,
          progress: ev.progress,
          status: ev.error ? "error" : ev.done ? "done" : "converting",
          outputPath: ev.output_path ?? t.outputPath,
          error: ev.error ?? t.error,
        };
      }),
    })),
}));

export type AudioFormat =
  | "dsf"
  | "dff"
  | "sacdiso"
  | "wav"
  | "flac"
  | "aiff"
  | "alac"
  | "mp3"
  | "ogg";

export type DsdRate = "direct" | "dsd64" | "dsd128" | "dsd256" | "dsd512";
export type FilterPhase = "linear" | "minimum";
export type ModulatorType = "clans5th" | "crfb7th" | "fast3rd";
export type OutputFormat = "dsf" | "dff" | "wav";
export type SacdAreaKind = "stereo" | "multichannel";
export type TrimMode = "auto" | "manual";

export interface CoverArt {
  mime_type: string;
  data_base64: string;
}

export interface TrackMetadata {
  title: string;
  artist: string;
  album: string;
  album_artist: string;
  track_number: number | null;
  total_tracks: number | null;
  disc_number: number | null;
  total_discs: number | null;
  year: number | null;
  genre: string;
  composer: string;
  comment: string;
  cover: CoverArt | null;
}

export interface TrimConfig {
  enabled: boolean;
  mode: TrimMode;
  threshold_db: number;
  pre_roll_ms: number;
  trim_end: boolean;
  start_ms: number;
  end_ms: number | null;
  fade_in_ms: number;
}

export interface ConversionConfig {
  output_format: OutputFormat;
  dsd_rate: DsdRate;
  filter_phase: FilterPhase;
  modulator: ModulatorType;
  gain_db: number;
  dc_blocker: boolean;
  pcm_sample_rate: number;
  pcm_bit_depth: number;
  output_dir: string | null;
  create_album_subfolder: boolean;
}

export interface TrackSourceInfo {
  id: string;
  path: string;
  format: AudioFormat;
  sacd_area: SacdAreaKind | null;
  sacd_track_index: number | null;
  is_dst_compressed: boolean;
  channels: number;
  sample_rate: number;
  bits_per_sample: number;
  duration_ms: number;
  file_size_bytes: number;
  format_badge: string;
  metadata: TrackMetadata;
  detected_leading_silence_ms: number | null;
  detected_trailing_end_ms: number | null;
}

export interface WaveformData {
  total_duration_ms: number;
  window_start_ms: number;
  window_end_ms: number;
  peaks: number[];
  rms_db: number[];
  auto_start_ms: number;
  auto_end_ms: number;
}

export interface ProgressEvent {
  track_id: string;
  stage: string;
  progress: number;
  done: boolean;
  output_path: string | null;
  error: string | null;
}

export interface ConversionJob {
  source: TrackSourceInfo;
  metadata: TrackMetadata;
  trim: TrimConfig;
}

export interface ConversionOutcome {
  track_id: string;
  output_path: string | null;
  error: string | null;
}

export type TrackStatus = "idle" | "converting" | "done" | "error";

export interface QueueTrack {
  source: TrackSourceInfo;
  metadata: TrackMetadata;
  trim: TrimConfig;
  selected: boolean;
  status: TrackStatus;
  stage: string;
  progress: number;
  outputPath: string | null;
  error: string | null;
}

export function formatDurationMs(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "0:00";
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${secs.toString().padStart(2, "0")}`;
}

export function formatTimestampMs(ms: number): string {
  if (!Number.isFinite(ms) || ms < 0) return "00:00.000";
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  const millis = Math.floor(ms % 1000);
  return `${mins.toString().padStart(2, "0")}:${secs.toString().padStart(2, "0")}.${millis
    .toString()
    .padStart(3, "0")}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

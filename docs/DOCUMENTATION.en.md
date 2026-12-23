# Technical Documentation & User Guide — Moon Converter

> [Español](DOCUMENTACION.md) · **English**

This guide documents in detail the architecture, 64-bit DSP engine, audio containers, desktop IPC commands, CLI, and recommended workflows for **Moon Converter** (`v0.2.0`, MIT License).

---

## Table of Contents

1. [Overview & Relationship with Moon Player](#1-overview--relationship-with-moon-player)
2. [Workspace Architecture](#2-workspace-architecture)
3. [DSD Containers & Native SACD ISO Extraction](#3-dsd-containers--native-sacd-iso-extraction)
4. [64-bit DSP Engine (PCM → DSD, DSD → PCM & PCM → PCM)](#4-64-bit-dsp-engine-pcm--dsd-dsd--pcm--pcm--pcm)
5. [Silence Detection, Waveform & Audio Preview](#5-silence-detection-waveform--audio-preview)
6. [ID3v2.3 Metadata & Cover Art](#6-id3v23-metadata--cover-art)
7. [Desktop UI & IPC API (Tauri v2)](#7-desktop-ui--ipc-api-tauri-v2)
8. [Full CLI Reference (`moon-cli`)](#8-full-cli-reference-moon-cli)
9. [Recommended Configuration Presets](#9-recommended-configuration-presets)
10. [Development, Testing & Distribution](#10-development-testing--distribution)

---

## 1. Overview & Relationship with Moon Player

**Moon Converter** is a standalone application built to handle the most common archiving and preparation workflows for high-resolution audio libraries:

- Convert `.dff` collections (including **DST**-compressed files) into `.dsf` with native ID3v2.3 metadata and embedded cover art.
- Extract **SACD ISO** disc images directly to `.dsf` or `.dff` without relying on external binaries (`sacd_extract.exe`).
- Convert PCM files (WAV, FLAC, AIFF, ALAC, MP3, OGG) to **DSD64–DSD512** using double-precision filters and high-performance Sigma-Delta modulators, or decimate DSD to PCM WAV.
- Trim leading/trailing silence (automatically or manually) while verifying the cut point visually and by ear before converting.

It shares the monochrome aesthetic of **Moon Player** (`#0a0a0a` / `#f3f3f0`, *Source Sans 3* typography, and the "Signal Path" concept), but lives in its own repository and never modifies any Moon Player files.

---

## 2. Workspace Architecture

The repository is a three-member Cargo workspace:

| Member | Path | Responsibility |
|---|---|---|
| `moon-core` | `crates/moon-core` | Pure-Rust core library: DSF/DFF/DST containers, SACD ISO reader, PCM decoder (`symphonia`), `f64` DSP engine, silence/waveform analysis, ID3v2.3 metadata, and conversion pipeline. |
| `moon-cli` | `crates/moon-cli` | `moon-converter` binary powered by `clap` for inspection (`inspect`), silence analysis (`detect-silence`), and conversion (`convert`). |
| `moon-converter-desktop` | `apps/desktop/src-tauri` + `apps/desktop/src` | **Tauri v2 + React 19 + TypeScript + Zustand** desktop application with parallel batch conversion (`rayon`) and real-time progress reporting. |

### Data Flow

```text
Audio Files / SACD ISO
        │
        ▼
inspect_path() ──► Vec<TrackSourceInfo> (format, rate, channels, metadata, leading silence)
        │
        ├─► analyze_track_waveform()        ──► WaveformData (peaks, RMS dBFS, auto start/end)
        ├─► generate_audio_preview_base64() ──► Short base64 WAV for instant audio preview
        ├─► update_dsf_metadata_in_place()  ──► Direct ID3v2.3 write to .dsf without touching audio
        └─► convert_track()                 ──► Output file (.dsf / .dff / .wav) + ProgressEvent
```

### Conversion Routes in `pipeline.rs`

`convert_track` automatically selects the optimal route based on source and destination:

1. **DFF / DSF / SACD ISO → DSF / DFF at the same DSD rate (`dsd_rate = direct` or matching source):**  
   **100% lossless (direct 1-bit)** streaming path in 256 KiB/channel blocks. Never converts through PCM or resamples.
2. **DSD source → different DSD rate (e.g., DSD64 → DSD128) or WAV output:**  
   Decimates the DSD stream to `f64` PCM (176.4 kHz for DSD resampling, or the chosen WAV rate) with +6 dB SACD compensation, then writes WAV or re-modulates to the target DSD rate.
3. **PCM source → DSF / DFF:**  
   Decodes the file into planar `f64` via `symphonia`, applies exact trimming (and micro *fade-in* if enabled), upsamples in `f64`, and modulates with the selected Sigma-Delta modulator.
4. **PCM source → WAV:**  
   Decodes to `f64`, applies trimming, resamples with Kaiser-sinc only if the sample rate changes, and writes 16/24-bit integer PCM or 32-bit float WAV (`hound`).

---

## 3. DSD Containers & Native SACD ISO Extraction

### DSF (`crates/moon-core/src/dsd/dsf.rs`)
- Standard Sony DSF format: **4096-byte per-channel** interleaved blocks with **LSB-first** bit order.
- MSB↔LSB bit reversal using a 256-entry lookup table (LUT).
- Final partial block is padded with the neutral DSD silence byte (`0x69`) to prevent DC pops.
- Full **ID3v2.3** metadata trailer support, including *in-place* updates (`update_dsf_metadata_in_place`) that update the metadata pointer and total file size without rewriting audio samples.

### DFF & DST Decoder (`crates/moon-core/src/dsd/dff.rs`, `dst.rs`)
- Supports Philips DSDIFF (`.dff`) files both uncompressed (`DSD `) and **DST**-compressed (`DST `, MPEG-4 Audio Lossless Coding for DSD).
- Reads embedded metadata (`DIAR`, `DITI`, and `ID3 ` chunks when present) and preserves it when converting to DSF.
- Pure-Rust DST decoder with zero external C dependencies.

### SACD ISO (`crates/moon-core/src/sacd/mod.rs`)
- Automatic detection of ISO sector geometry:
  - **2048 bytes** (standard ISO, 0-byte header offset).
  - **2064 bytes** (raw sectors with 12-byte header).
- Parses **Scarlet Book** structures:
  - `SACDMTOC` (sector 510): master TOC, year, genre, disc/total disc numbers, and area pointers.
  - `SACDText` (sector 511): album/disc title, artist, and publisher.
  - Stereo (`TWOCHTOC`) and Multichannel (`MULCHTOC`) areas: track lists (`SACDTRL1` / `SACDTRL2`) and per-track titles (`SACDTTxt`).
  - Character set decoding per SACD spec (UTF-8/ASCII, Shift-JIS, UTF-16BE, and Windows-1252).
- Supports uncompressed DSD frames (`3-in-14` and `3-in-16`) as well as **DST**-compressed frames.
- When `create_album_subfolder` is enabled, automatically creates a folder named after the album (appending `(Multicanal)` for multichannel areas) and names each track `NN - Title.ext`.

---

## 4. 64-bit DSP Engine (PCM → DSD, DSD → PCM & PCM → PCM)

All signal processing runs internally in **64-bit floating point (`f64`)** and parallelizes across channels using `rayon`.

### Multi-Stage Upsampling (`crates/moon-core/src/dsp/resampler.rs`)
1. **Family conversion (when `out_rate / in_rate` is not a power of 2, e.g., 48/96/192 kHz → 44.1 kHz-family DSD):**  
   64-tap **Kaiser-sinc** polyphase filter (`beta = 10.0`) with **512 subphases** and linear interpolation, bringing the signal to an intermediate target-family rate (`176.4` or `352.8 kHz`).
2. **High-selectivity ×2 FIR stage (for rates ≤ 192 kHz):**  
   **127-tap FIR** filter (`cutoff = 0.455`, Kaiser window `beta = 10.5`) available in:
   - **Linear phase (`FilterPhase::Linear`):** symmetric impulse response with zero phase distortion.
   - **Minimum phase (`FilterPhase::Minimum`):** derived via FFT cepstrum transformation (`rustfft`), eliminating pre-ringing for tighter transient response.
3. **Intermediate ×2 stages (halfband):**  
   Cascade of 23-tap **halfband** filters (exploiting exact zeros on even taps) up to `352.8 kHz` (DSD64/128) or `705.6 kHz` (DSD256/512).
4. **Final stage to target DSD rate:**  
   Cubic **Hermite** interpolation in `f64` (×4 to ×32), delivering > 125 dB audible-band SNR at ≥ 352.8 kHz with very high throughput.

### Sigma-Delta Modulators (`crates/moon-core/src/dsp/sdm.rs`)
All modulators use a **Unity-STF CRFF (`STF(z) = 1`, `H_inf = 1.45`)** topology:
- Perfectly flat magnitude and phase response (`0.000 dB`, `0.000°`) across the entire audible band.
- Integrators only process the quantization error `(u - y)`, maximizing stability margin.
- Tiny **TPDF dither** (`~1.5e-5`, `xorshift64` PRNG) to eliminate idle tones during silence.
- Unit-circle resonators placing NTF notches inside the audible band (10–20 kHz).

| Modulator | Order | Measured SNR (DSD64, 40 Hz–20 kHz) | Recommended Use |
|---|---|---|---|
| `Clans5th` *(default)* | 5th order (2 resonators: 11.9 & 20.0 kHz) | ~114 dB | Master balance for DSD64 / DSD128 / DSD256 |
| `Crfb7th` | 7th order | ~126 dB | Maximum resolution / lowest noise floor |
| `Fast3rd` | 3rd order (1 resonator: 17.1 kHz) | ~89 dB | Very fast conversion or quick tests |

### SACD Gain & DC Blocker
- **SACD 0 dB level (`gain_db`):** defaults to **`-6.0 dB`** (50% modulation index per the Scarlet Book specification to prevent modulator overload). Also selectable at `-3.0 dB` and `0.0 dB`.
- **DC Blocker (`dc_blocker`):** gentle **5 Hz** high-pass filter applied before modulation to remove DC offsets.

### DSD → PCM Decimation (`crates/moon-core/src/dsp/dsd_to_pcm.rs`)
- Converts DSD64–DSD512 streams to `f64` PCM (44.1 / 48 / 88.2 / 96 / 176.4 / 192 kHz) with standard +6 dB gain compensation and WAV output in 16-bit PCM, 24-bit PCM, or 32-bit float.

---

## 5. Silence Detection, Waveform & Audio Preview

Implemented in `crates/moon-core/src/silence.rs` and exposed visually in `WaveformTrimmer.tsx`:

- **Lightweight DSD analysis:** runs a **CIC-2** filter directly over DSD bits to reject ultrasonic quantization noise (> 25 kHz) and accurately measure audible-band energy.
- **PCM analysis:** computes normalized peaks and RMS in dBFS directly on decoded samples.
- **Configurable parameters (`TrimConfig`):**
  - `mode`: `auto` (threshold-based detection) or `manual` (dragging the cut marker or typing milliseconds).
  - `threshold_db`: silence threshold in dBFS (default `-60.0 dB`).
  - `pre_roll_ms`: safety margin ahead of the music onset (default `40 ms`) so transients are never clipped.
  - `trim_end`: optionally trim trailing silence as well.
  - `fade_in_ms`: `5 ms` micro *fade-in* on PCM outputs to prevent clicks.
- **Audio preview (`generate_audio_preview_base64`):** renders a short base64-encoded WAV snippet starting at the selected cut point (including `.dsf`, `.dff`, and tracks inside `.iso` images) so you can verify the trim by ear.
- **Visual editor:** monochrome HiDPI canvas with **5 s**, **15 s**, and **full track** zoom, dashed dBFS threshold line, shaded discarded region, and animated playhead.

---

## 6. ID3v2.3 Metadata & Cover Art

Implemented in `crates/moon-core/src/metadata.rs` and `MetadataEditor.tsx`:

- Supported fields in `TrackMetadata`:
  - `title`, `artist`, `album`, `album_artist`
  - `track_number`, `total_tracks`, `disc_number`, `total_discs`
  - `year`, `genre`, `composer`, `comment`
  - `cover` (`CoverArt`: `mime_type` + `data_base64`, embedded as front cover `APIC` frame in ID3v2.3)
- Desktop workflow:
  - Load or remove cover art from local image files (PNG/JPEG/WebP).
  - **"Apply album & cover to entire queue"** button to tag full albums in seconds.
  - **"Save to DSF"** button to write tag changes *in-place* to an existing `.dsf` file without reconverting.

---

## 7. Desktop UI & IPC API (Tauri v2)

### UI Layout (`apps/desktop/src/`)
- **Left panel (Queue):** drag-and-drop dropzone for files/ISOs, individual/bulk selection, format badges (DSD/PCM), active trim pill (`-XXX ms`), per-stage progress bar, and cancellation button.
- **Right panel (3-tab Inspector):**
  1. **Trim (`WaveformTrimmer`):** waveform, zoom, threshold, *pre-roll*, audio preview, and apply-to-queue.
  2. **Metadata (`MetadataEditor`):** ID3v2.3 form, cover art, apply-to-queue, and *in-place* DSF save.
  3. **DSP Settings (`DspSettings`):** live **Signal Path** card, output format (DSF/DFF/WAV), DSD rate, filter phase, SDM modulator, SACD gain, DC blocker, WAV options, and output directory.
- **Global state (`store.ts`):** powered by **Zustand** (queue, active track, dark/light theme, DSP configuration, and status notices).

### Tauri Commands (`apps/desktop/src-tauri/src/lib.rs`)

| Command | Parameters | Returns | Description |
|---|---|---|---|
| `inspect_files` | `paths: Vec<String>` | `Vec<TrackSourceInfo>` | Inspects audio files and expands SACD ISO tracks. |
| `analyze_waveform` | `source, window_start_ms, window_end_ms, bins, threshold_db, pre_roll_ms` | `WaveformData` | Computes peaks, RMS, and automatic silence markers. |
| `preview_audio` | `source, start_ms, duration_ms` | `String` (base64 WAV) | Generates an instant preview starting at the cut point. |
| `load_cover_image` | `path: String` | `CoverArt` | Loads a local image as base64 cover art with MIME type. |
| `save_dsf_metadata` | `path: String, metadata: TrackMetadata` | `()` | Writes ID3v2.3 metadata *in-place* to an existing `.dsf`. |
| `start_batch_conversion` | `jobs: Vec<ConversionJob>, config: ConversionConfig` | `Vec<ConversionOutcome>` | Runs batch conversion in parallel using `rayon`. |
| `cancel_conversion` | *(none)* | `()` | Sets the atomic cooperative cancellation flag. |
| `take_opened_files` | *(none)* | `Vec<String>` | Hands over, once, the files the app was opened with. |

**Events emitted to frontend:**
- `conversion-progress` → `ProgressEvent` payload (`track_id`, `stage`, `progress: 0.0..1.0`, `done`, `output_path`, `error`).
- `files-opened` → no payload: another launch of the app (e.g. Moon Player) left files to collect with `take_opened_files`.

### Overwrite Protection
If the output path computed by `resolve_output_path` matches the original source file (for example, trimming a `.dsf` into the same folder), Moon Converter automatically appends the `_moon` suffix (`file_moon.dsf`) so the original is never overwritten.

No other file is replaced either: if the name already exists in the destination folder, or another track in the same batch uses it, the new one is saved as `file (2).dsf`, `file (3).dsf`… A conversion that fails or is cancelled leaves no partial file behind.

---

## 8. Full CLI Reference (`moon-cli`)

Binary: `moon-converter` (`cargo run --release -p moon-cli -- <subcommand>`).

### `inspect <INPUT>`
Inspects any supported audio file or SACD ISO and prints a JSON array of `TrackSourceInfo` objects to stdout (including metadata, duration, sample rate, channels, and fast leading-silence detection for uncompressed DSF/DFF).

### `detect-silence <INPUT>`
Analyzes the first 20 seconds of each track and prints the detected leading silence in milliseconds.
- `--threshold-db <DB>` *(default `-60.0`)*
- `--pre-roll-ms <MS>` *(default `40.0`)*

### `convert <INPUT>`
Converts the file or all tracks inside an SACD ISO.
- `-o, --output-dir <DIR>`: output folder *(defaults to alongside the source file)*.
- `-f, --format <dsf|dff|wav>` *(default `dsf`)*.
- `-r, --dsd-rate <direct|dsd64|dsd128|dsd256|dsd512>` *(default `direct`)*.
- `--phase <linear|minimum>` *(default `linear`)*.
- `--modulator <clans5|crfb7|fast3>` *(default `clans5`)*.
- `--gain-db <DB>` *(default `-6.0`)*.
- `--trim-silence`: enable automatic leading silence trimming.
- `--threshold-db <DB>` *(default `-60.0`)*.
- `--start-ms <MS>`: exact manual start trim in milliseconds (takes precedence over `--trim-silence`).

---

## 9. Recommended Configuration Presets

| Scenario | Format | DSD Rate | Filter | Modulator | Gain |
|---|---|---|---|---|---|
| **DFF (or DST) → tagged DSF** | `DSF` | `Direct` | *(n/a)* | *(n/a)* | *(n/a)* |
| **Lossless SACD ISO extraction** | `DSF` | `Direct` | *(n/a)* | *(n/a)* | *(n/a)* |
| **Balanced FLAC/WAV → DSD64 / DSD128** | `DSF` | `DSD64` or `DSD128` | `Linear Phase` | `5th CLANS` | `-6.0 dB` + DC blocker |
| **Max resolution on DSD128/256 DAC** | `DSF` | `DSD128` or `DSD256` | `Minimum Phase` (transients) or `Linear` | `7th CRFB` | `-6.0 dB` + DC blocker |
| **DSD → WAV for editing / compatibility** | `WAV` | *(n/a)* | *(64-bit decimation)* | *(n/a)* | `88.2` or `176.4 kHz` · `24 bit` |

---

## 10. Development, Testing & Distribution

### Core Commands
```powershell
# Full engine test suite (bit-exactness, FFT SNR, silence & SACD ISO)
cargo test --workspace

# Frontend typechecking and production build
cd apps\desktop
npm run typecheck
npm run build

# Run desktop app in development mode
npm run tauri dev

# Build Windows x64 NSIS installer
npm run tauri build
```

### Windows Distribution
- **NSIS Installer** configured in `apps/desktop/src-tauri/tauri.conf.json` (`installMode: currentUser`, Spanish & English languages, bundles `LICENSE.txt` and `THIRD-PARTY-NOTICES.md`).
- **Microsoft Store (MSIX)** & **Authenticode / SignPath** signing: see [docs/PUBLICACION-WINDOWS.md](PUBLICACION-WINDOWS.md).

### License & Third-Party Notices
- Project license: **MIT** ([LICENSE](../LICENSE), © 2026 Sara Artemisa R.).
- Dependencies and attributions: [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).

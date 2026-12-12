<p align="center">
  <img src="docs/brand/moon-converter-icono.svg" alt="Moon Converter" width="96" height="96" />
</p>

<h1 align="center">Moon Converter</h1>

<p align="center">
  <strong>High-fidelity audio converter (DFF, DSF, PCM to DSD, and native SACD ISO extraction)</strong><br />
  64-bit DSP engine in <strong>Rust</strong> · <strong>Tauri v2 + React 19</strong> desktop app · Fast CLI
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.1.0-0a0a0a?style=flat-square" alt="Version 0.1.0" />
  <img src="https://img.shields.io/badge/rust-2021-0a0a0a?style=flat-square&logo=rust" alt="Rust 2021" />
  <img src="https://img.shields.io/badge/tauri-v2-0a0a0a?style=flat-square&logo=tauri" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/react-19-0a0a0a?style=flat-square&logo=react" alt="React 19" />
  <img src="https://img.shields.io/badge/license-MIT-0a0a0a?style=flat-square" alt="MIT License" />
</p>

<p align="center">
  <a href="README.md">Español</a> · <strong>English</strong>
</p>

---

**Moon Converter** is a high-resolution audio converter written in **Rust** with a minimalist desktop interface based on the monochrome visual identity of **Moon Player** (`#0a0a0a` / `#f3f3f0`, *Source Sans 3* typography). It is built for lossless **DSD** stream conversion, native **SACD ISO** extraction without external binaries, double-precision (`f64`) **PCM-to-DSD** conversion, visual silence trimming with audio preview, and **ID3v2.3** metadata editing with embedded cover art.

> For full technical documentation on the DSP engine, audio containers, Tauri IPC commands, and user guide, see [**docs/DOCUMENTATION.en.md**](docs/DOCUMENTATION.en.md).

---

## Supported Formats

| Input | Output | Processing Mode |
|---|---|---|
| **DSF** (`.dsf`) | **DSF**, **DFF** | Direct **lossless 1-bit** transfer (same DSD rate) |
| **DFF** (`.dff`, raw DSD & **DST** compressed) | **DSF**, **DFF** | **Lossless 1-bit** streaming with pure-Rust MPEG-4 DST decoder |
| **SACD ISO** (`.iso`, Scarlet Book 2048/2064 B) | **DSF**, **DFF** | Native extraction without `sacd_extract.exe` (Stereo 2.0 & Multichannel, DSD & DST) |
| **WAV, FLAC, AIFF, ALAC (`.m4a`), MP3, OGG** | **DSF**, **DFF** | Multi-stage `f64` upsampling + Sigma-Delta modulation (**DSD64 / 128 / 256 / 512**) |
| **DSF, DFF, SACD ISO** | **WAV** (or another DSD rate) | 64-bit DSD → PCM decimation (44.1 to 192 kHz; 16/24-bit PCM or 32-bit float) |
| **WAV, FLAC, AIFF, ALAC, MP3, OGG** | **WAV** | 64-bit Kaiser-sinc polyphase resampling (16/24-bit PCM or 32-bit float) |

---

## Key Features

### 1. Lossless 1-bit Conversion (DFF ↔ DSF) & DST Decoding
- Streaming conversion with LUT-accelerated MSB↔LSB bit reversal.
- Standard 4096-byte channel-interleaved DSF block output with neutral `0x69` silence padding.
- Pure-Rust **MPEG-4 DST** decoder for compressed `.dff` files.
- Metadata preservation and transfer across containers.

### 2. Native SACD ISO Extraction
- Direct reading of **Scarlet Book** ISO images with automatic detection of **2048-byte** (standard) and **2064-byte** (raw with 12-byte header) sector layouts.
- Automatic detection of **Stereo 2.0** and **Multichannel** areas, supporting both uncompressed DSD (`3-in-14`, `3-in-16`) and **DST** frames.
- Automatic metadata import from `SACDMTOC`, `SACDText`, and `SACDTTxt` (album, artist, track titles, track/disc numbers, year, genre, publisher — supporting UTF-8, Shift-JIS, UTF-16BE, and Windows-1252) mapped directly to **ID3v2.3**.
- Optional per-album subfolder creation (with `(Multicanal)` suffix for multichannel areas) and clean `01 - Title.dsf` file naming.

### 3. 64-bit (`f64`) PCM → DSD DSP Engine
- Native decoding of WAV, FLAC, AIFF, ALAC, MP3, and OGG via `symphonia`.
- **Multi-stage `f64` upsampling**:
  - Sample-rate family conversion (48/96/192 kHz ↔ 44.1/88.2/176.4 kHz) via a **Kaiser-sinc** polyphase filter (512 subphases, 64 taps).
  - High-selectivity initial ×2 **127-tap FIR** stage selectable between **Linear Phase** (symmetric impulse, zero phase distortion) and **Minimum Phase** (via FFT cepstrum, zero pre-ringing).
  - Fast 23-tap **halfband** cascade up to 352.8 / 705.6 kHz and cubic **Hermite** interpolation to the target DSD rate (**DSD64, DSD128, DSD256, or DSD512**).
- **Three Unity-STF CRFF Sigma-Delta modulators** (`H_inf = 1.45`, tiny TPDF anti-idle-tone dither, and audible-band resonators):
  - **5th-order CLANS** (~114 dB measured SNR at DSD64) — master balance *(default)*.
  - **7th-order CRFB** (~126 dB measured SNR at DSD64) — lowest noise floor / maximum resolution.
  - **3rd-order Fast** (~89 dB measured SNR at DSD64) — maximum throughput.
- Configurable SACD 0 dB reference level (`-6.0 dB` 50% standard, `-3.0 dB`, `0.0 dB`) and **5 Hz DC blocker** prior to modulation.
- Parallel per-channel and batch processing via `rayon` with safe cooperative cancellation.

### 4. Silence Trimming (Auto & Manual) with Visual Waveform Editor
- Automatic silence detection on PCM and directly on DSD streams via a **CIC-2** filter that rejects ultrasonic quantization noise (> 25 kHz).
- Interactive HiDPI waveform editor with **5 s**, **15 s**, and **full track** zoom levels.
- Adjustable dBFS threshold (default `-60.0 dB`), transient-protecting *pre-roll* margin (default `40 ms`), optional trailing silence trim, and micro *fade-in* on PCM outputs (`5 ms`).
- **Instant audio preview from the cut point**, including `.dsf`, `.dff`, and tracks inside an **SACD ISO**.
- One-click bulk application of trim settings across the entire queue.

### 5. ID3v2.3 Metadata & Cover Art Editor
- Edit title, artist, album artist, album, track/total tracks, disc/total discs, year, genre, composer, comment, and **embedded front cover art**.
- One-click bulk apply of album fields and cover art to the entire queue.
- **Direct *in-place* saving** to existing `.dsf` files without rewriting or altering the DSD audio stream.

### 6. Minimalist Desktop Interface
- **Drag and drop** individual audio files or `.iso` images directly into the window.
- Live **Signal Path** indicator (inspired by Moon Player) showing the exact processing chain for the active track.
- Monochrome **dark and light** themes, queue with individual/bulk selection, real-time per-stage progress, and automatic source-overwrite protection (`_moon` suffix).

---

## Project Structure

```text
moon-converter/
├── Cargo.toml                         # Rust workspace (2021 edition, MIT)
├── crates/
│   ├── moon-core/                     # f64 DSP engine, DSF/DFF/DST, SACD ISO, silence & metadata
│   │   ├── src/dsd/                   # DSF, DFF readers/writers & pure-Rust MPEG-4 DST decoder
│   │   ├── src/dsp/                   # Multi-stage upsampler, 3rd/5th/7th SDM & DSD→PCM
│   │   ├── src/pcm/                   # Symphonia decoder & WAV writer
│   │   ├── src/sacd/                  # Native Scarlet Book SACD ISO reader
│   │   ├── src/metadata.rs            # ID3v2.3 tags & cover art loader
│   │   ├── src/silence.rs             # Waveform analysis, CIC-2 & base64 audio preview
│   │   ├── src/pipeline.rs            # Inspection, routing & conversion orchestration
│   │   └── tests/engine_tests.rs      # Bit-exactness, FFT SNR, silence & SACD ISO tests
│   └── moon-cli/                      # Command-line tool (`moon-converter`)
├── apps/
│   └── desktop/                       # Desktop application (Tauri v2 + React 19 + TypeScript)
│       ├── src/                       # React UI, Zustand, WaveformTrimmer, MetadataEditor, DspSettings
│       ├── src-tauri/                 # Tauri IPC commands, rayon batch runner & NSIS bundling
│       └── scripts/                   # MSIX packaging scripts for Microsoft Store
└── docs/
    ├── DOCUMENTACION.md               # Technical documentation & user guide (Spanish)
    ├── DOCUMENTATION.en.md            # Technical documentation & user guide (English)
    ├── PUBLICACION-WINDOWS.md         # Microsoft Store (MSIX) & Authenticode signing guide
    └── brand/                         # SVG & PNG brand assets
```

---

## Requirements & Building

### Requirements
- **Rust** (stable toolchain; on Windows, MSVC C++ Build Tools)
- **Node.js 20+** and **npm**
- On Windows: WebView2 (pre-installed on Windows 10/11)

### Run the Desktop App in Development
```powershell
cd apps\desktop
npm install
npm run tauri dev
```

### Build the Desktop Installer (Windows NSIS)
```powershell
cd apps\desktop
npm run tauri build
```
The per-user NSIS installer (Spanish & English) is generated in `target\release\bundle\nsis\`. For Microsoft Store `.msix` packaging or SignPath Authenticode signing, see [docs/PUBLICACION-WINDOWS.md](docs/PUBLICACION-WINDOWS.md).

### Build the CLI Only
```powershell
cargo build --release -p moon-cli
```

---

## CLI Usage (`moon-converter`)

```powershell
# 1. Inspect an audio file or SACD ISO image (JSON output)
cargo run --release -p moon-cli -- inspect "album.iso"

# 2. Automatically detect leading silence
cargo run --release -p moon-cli -- detect-silence "track.dsf" --threshold-db -60 --pre-roll-ms 40

# 3. Lossless DFF to DSF conversion with automatic leading silence trim
cargo run --release -p moon-cli -- convert "track.dff" --format dsf --trim-silence

# 4. Convert FLAC/WAV to DSD128 using minimum-phase FIR and 7th-order CRFB modulator
cargo run --release -p moon-cli -- convert "master.flac" --format dsf --dsd-rate dsd128 --phase minimum --modulator crfb7 --gain-db -6.0

# 5. Extract all tracks from an SACD ISO into a target directory
cargo run --release -p moon-cli -- convert "album.iso" --format dsf --output-dir "output"
```

| `convert` Option | Values | Default | Description |
|---|---|---|---|
| `-o, --output-dir <DIR>` | Path | Alongside source | Destination folder |
| `-f, --format <FMT>` | `dsf`, `dff`, `wav` | `dsf` | Output format |
| `-r, --dsd-rate <RATE>` | `direct`, `dsd64`, `dsd128`, `dsd256`, `dsd512` | `direct` | DSD rate (`direct` keeps source DSD rate or defaults to DSD64 from PCM) |
| `--phase <PHASE>` | `linear`, `minimum` | `linear` | Upsampling FIR filter phase |
| `--modulator <MOD>` | `clans5`, `crfb7`, `fast3` | `clans5` | Sigma-Delta modulator |
| `--gain-db <DB>` | Number (dB) | `-6.0` | SACD 0 dB reference gain |
| `--trim-silence` | Flag | `false` | Enable automatic leading silence trim |
| `--threshold-db <DB>` | Number (dBFS) | `-60.0` | Automatic silence detection threshold |
| `--start-ms <MS>` | Milliseconds | *(none)* | Exact manual start trim (overrides `--trim-silence`) |

---

## Automated Tests

The workspace includes integration tests in `crates/moon-core/tests/engine_tests.rs` verifying:
1. **DFF ↔ DSF bit-exactness** round-trips, metadata/cover preservation, and *in-place* DSF tag updates without altering audio samples.
2. **DSP quality (Blackman-Harris FFT SNR in 40 Hz–20 kHz)** across all three modulators (`Fast3rd`, `Clans5th`, `Crfb7th`), linear & minimum phase, and `48 kHz → DSD64` cross-family conversion.
3. **Silence detection & trimming** (auto and manual) for both PCM and DSD (`0x69`).
4. **Lossless SACD ISO reading & extraction** against a full synthetic Scarlet Book image.

```powershell
cargo test --workspace
```

To run frontend typechecking and production build:
```powershell
cd apps\desktop
npm run typecheck
npm run build
```

---

## Additional Documentation

- [**Technical Documentation & User Guide (English)**](docs/DOCUMENTATION.en.md) — detailed architecture, 64-bit DSP pipeline, SACD ISO/DSD containers, Tauri IPC API, and recommended presets.
- [**Documentación técnica y guía de usuario (Español)**](docs/DOCUMENTACION.md) — versión en español de la documentación técnica.
- [**Windows Publishing Guide**](docs/PUBLICACION-WINDOWS.md) — Microsoft Store MSIX packaging and free Authenticode signing (SignPath).
- [**Third-Party Notices**](THIRD-PARTY-NOTICES.md) — Rust and Node.js dependency licenses.

---

## License

Distributed under the **MIT** license. See [LICENSE](LICENSE) for details.  
© 2026 Sara Artemisa R.

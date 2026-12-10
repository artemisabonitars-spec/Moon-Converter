# Moon Converter

Convertidor de audio de alta fidelidad escrito en **Rust** con interfaz de escritorio minimalista (**Tauri v2 + React**) basada en la identidad monocroma de **Moon Player** (`#0a0a0a` / `#f3f3f0`, tipografía *Source Sans 3*).

## Funcionalidades principales

- **DFF ↔ DSF sin pérdida (1-bit directo)**: conversión por streaming con inversión de bits MSB↔LSB optimizada por LUT, bloques DSF de 4096 bytes alineados, relleno estándar `0x69` y soporte para DFF comprimido en **DST** (decodificador MPEG-4 DST puro en Rust).
- **Extracción nativa de SACD ISO → DSF / DFF**: lee directamente imágenes Scarlet Book (sectores de 2048 y 2064 bytes), detecta áreas Estéreo 2.0 y Multicanal, decodifica tanto DSD crudo como DST sin depender de `sacd_extract.exe`, e importa automáticamente álbum, artista, títulos, año y género desde `SACDText` / `SACDTTxt` a etiquetas ID3v2.3.
- **PCM → DSD (DSD64 / DSD128 / DSD256 / DSD512) en 64 bits**:
  - Decodificación nativa de WAV, FLAC, AIFF, ALAC, MP3 y OGG vía `symphonia`.
  - Sobremuestreo multietapa en `f64` (polifásico Kaiser-sinc para cambios de familia 48 kHz ↔ 44.1 kHz, etapa FIR de 127 taps en **fase lineal** o **fase mínima** por cepstrum FFT, cascada halfband e interpolación cúbica de Hermite).
  - Tres moduladores Sigma-Delta Unity-STF CRFF (`H_inf = 1.45`) con resonadores unit-circle en banda audible:
    - **5.º orden CLANS** (~114 dB SNR medido en DSD64, equilibrio maestro).
    - **7.º orden CRFB** (~126 dB SNR medido en DSD64, máxima resolución).
    - **3.º orden rápido** (~89 dB SNR medido en DSD64, máxima velocidad).
  - Ganancia SACD configurable (`-6.0 dB` estándar 50%, `-3.0 dB`, `0.0 dB`) y bloqueo DC de 5 Hz.
  - Procesamiento paralelo por canales y por lotes con `rayon`.
- **Recorte de silencios (automático y manual)**:
  - Detección automática en PCM y directamente sobre DSD mediante filtro CIC-2 que rechaza el ruido ultrasónico > 25 kHz.
  - Editor visual interactivo de forma de onda (zoom de 5 s, 15 s o pista completa), umbral ajustable en dBFS, margen pre-roll para proteger transitorios y **preescucha instantánea desde el punto de corte** incluso para archivos DSF, DFF y pistas SACD ISO.
- **Editor de metadatos ID3v2.3 + portadas**:
  - Edita título, artista, álbum, pista/disco, año, género, compositor, comentario y portada incrustada.
  - Aplicación masiva de datos de álbum/portada a toda la cola y guardado directo in-place en archivos `.dsf` existentes.

## Estructura del proyecto

```text
moon-converter/
├── crates/
│   ├── moon-core/      # Motor DSP 64-bit, DFF/DSF/DST, SACD ISO, silencio y metadatos
│   └── moon-cli/       # CLI rápida (`moon-converter`)
└── apps/
    └── desktop/        # Aplicación de escritorio Tauri v2 + React + TypeScript
```

## Compilar y ejecutar

### Requisitos
- Rust (toolchain estable MSVC en Windows)
- Node.js 20+ y npm

### Ejecutar aplicación de escritorio en desarrollo
```powershell
cd apps\desktop
npm install
npm run tauri dev
```

### Compilar instalador de escritorio
```powershell
cd apps\desktop
npm run tauri build
```

### Usar la CLI
```powershell
cargo run --release -p moon-cli -- inspect "album.iso"
cargo run --release -p moon-cli -- convert "track.dff" --format dsf --trim-silence
cargo run --release -p moon-cli -- convert "master.flac" --format dsf --dsd-rate dsd128 --phase minimum --modulator crfb7
```

### Pruebas automáticas (DSP, bit-exactitud, SACD ISO y silencios)
```powershell
cargo test --workspace
```

## Licencia

Distribuido bajo la **Licencia MIT**. Consulta [LICENSE](LICENSE) y los avisos de dependencias en [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

© 2026 Sara Artemisa R.

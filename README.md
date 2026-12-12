<p align="center">
  <img src="docs/brand/moon-converter-icono.svg" alt="Moon Converter" width="96" height="96" />
</p>

<h1 align="center">Moon Converter</h1>

<p align="center">
  <strong>Convertidor de audio de alta fidelidad (DFF, DSF, PCM a DSD y extracción nativa de SACD ISO)</strong><br />
  Motor DSP de 64 bits en <strong>Rust</strong> · Aplicación de escritorio <strong>Tauri v2 + React 19</strong> · CLI rápida
</p>

<p align="center">
  <img src="https://img.shields.io/badge/version-0.1.0-0a0a0a?style=flat-square" alt="Versión 0.1.0" />
  <img src="https://img.shields.io/badge/rust-2021-0a0a0a?style=flat-square&logo=rust" alt="Rust 2021" />
  <img src="https://img.shields.io/badge/tauri-v2-0a0a0a?style=flat-square&logo=tauri" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/react-19-0a0a0a?style=flat-square&logo=react" alt="React 19" />
  <img src="https://img.shields.io/badge/license-MIT-0a0a0a?style=flat-square" alt="Licencia MIT" />
</p>

<p align="center">
  <strong>Español</strong> · <a href="README.en.md">English</a>
</p>

---

**Moon Converter** es un convertidor de audio de alta resolución escrito en **Rust** con una interfaz de escritorio minimalista basada en la identidad monocroma de **Moon Player** (`#0a0a0a` / `#f3f3f0`, tipografía *Source Sans 3*). Está diseñado para trabajar con flujos **DSD** sin pérdida, extraer imágenes **SACD ISO** sin herramientas externas, convertir **PCM a DSD** en doble precisión (`f64`), recortar silencios con precisión visual y editar etiquetas **ID3v2.3** con portada incrustada.

> Para el detalle técnico completo del motor DSP, contenedores, comandos IPC de Tauri y guía de usuario, consulta [**docs/DOCUMENTACION.md**](docs/DOCUMENTACION.md).

---

## Formatos soportados

| Entrada | Salida | Modo de procesamiento |
|---|---|---|
| **DSF** (`.dsf`) | **DSF**, **DFF** | Transferencia directa **1-bit sin pérdida** (misma tasa DSD) |
| **DFF** (`.dff`, DSD crudo y **DST** comprimido) | **DSF**, **DFF** | Streaming **1-bit sin pérdida** con decodificador MPEG-4 DST puro en Rust |
| **SACD ISO** (`.iso`, Scarlet Book 2048/2064 B) | **DSF**, **DFF** | Extracción nativa sin `sacd_extract.exe` (Estéreo 2.0 y Multicanal, DSD y DST) |
| **WAV, FLAC, AIFF, ALAC (`.m4a`), MP3, OGG** | **DSF**, **DFF** | Sobremuestreo multietapa `f64` + modulación Sigma-Delta (**DSD64 / 128 / 256 / 512**) |
| **DSF, DFF, SACD ISO** | **WAV** (o DSD a otra tasa) | Decimación DSD → PCM en 64 bits (44.1 a 192 kHz; 16/24-bit PCM o 32-bit float) |
| **WAV, FLAC, AIFF, ALAC, MP3, OGG** | **WAV** | Remuestreo polifásico Kaiser-sinc en 64 bits (16/24-bit PCM o 32-bit float) |

---

## Funcionalidades principales

### 1. Conversión 1-bit sin pérdida (DFF ↔ DSF) y decodificación DST
- Conversión por streaming con inversión de bits MSB↔LSB optimizada mediante tabla LUT.
- Escritura de bloques DSF estándar de 4096 bytes alineados por canal con relleno neutro `0x69`.
- Decodificador **MPEG-4 DST** puro en Rust para archivos `.dff` comprimidos.
- Preservación y transferencia de metadatos al pasar entre contenedores.

### 2. Extracción nativa de imágenes SACD ISO
- Lectura directa de imágenes **Scarlet Book** con detección automática de sectores de **2048 bytes** (estándar) y **2064 bytes** (raw con cabecera de 12 bytes).
- Detección automática de áreas **Estéreo 2.0** y **Multicanal**, tanto en DSD crudo (`3-in-14`, `3-in-16`) como en **DST**.
- Importación automática de metadatos desde `SACDMTOC`, `SACDText` y `SACDTTxt` (álbum, artista, títulos, número de pista/disco, año, género y editor, con soporte UTF-8, Shift-JIS, UTF-16BE y Windows-1252) hacia etiquetas **ID3v2.3**.
- Creación opcional de subcarpeta por álbum (con sufijo `(Multicanal)` para áreas multicanal) y nomenclatura limpia `01 - Título.dsf`.

### 3. Motor DSP PCM → DSD en 64 bits (`f64`)
- Decodificación nativa de WAV, FLAC, AIFF, ALAC, MP3 y OGG vía `symphonia`.
- **Sobremuestreo multietapa en `f64`**:
  - Cambio de familia (48/96/192 kHz ↔ 44.1/88.2/176.4 kHz) mediante filtro polifásico **Kaiser-sinc** (512 subfases, 64 taps).
  - Etapa inicial ×2 FIR de **127 taps** seleccionable en **fase lineal** (respuesta simétrica sin distorsión de fase) o **fase mínima** (por cepstrum FFT, sin *pre-ringing*).
  - Cascada rápida de filtros **halfband** de 23 taps hasta 352.8 / 705.6 kHz e interpolación cúbica de **Hermite** hasta la tasa DSD objetivo (**DSD64, DSD128, DSD256 o DSD512**).
- **Tres moduladores Sigma-Delta Unity-STF CRFF** (`H_inf = 1.45`, dither TPDF infinitesimal anti-tonos ociosos y resonadores en banda audible):
  - **5.º orden CLANS** (~114 dB SNR medido en DSD64) — equilibrio maestro *(por defecto)*.
  - **7.º orden CRFB** (~126 dB SNR medido en DSD64) — piso de ruido mínimo / máxima resolución.
  - **3.º orden rápido** (~89 dB SNR medido en DSD64) — máxima velocidad.
- Nivel 0 dB SACD configurable (`-6.0 dB` estándar 50 %, `-3.0 dB`, `0.0 dB`) y **bloqueo DC de 5 Hz** antes de modular.
- Procesamiento paralelo por canales y por lotes con `rayon`, con cancelación segura en cualquier momento.

### 4. Recorte de silencios (automático y manual) con editor de forma de onda
- Detección automática en PCM y directamente sobre DSD mediante filtro **CIC-2** que rechaza el ruido ultrasónico (> 25 kHz).
- Editor visual interactivo en alta resolución (HiDPI) con ventanas de zoom de **5 s**, **15 s** o **pista completa**.
- Umbral ajustable en dBFS (por defecto `-60.0 dB`), margen *pre-roll* para proteger transitorios (por defecto `40 ms`), recorte opcional de silencio final y micro *fade-in* en salidas PCM (`5 ms`).
- **Preescucha instantánea desde el punto de corte**, incluso para pistas `.dsf`, `.dff` y dentro de un **SACD ISO**.
- Aplicación masiva de la configuración de recorte a toda la cola con un clic.

### 5. Editor de metadatos ID3v2.3 y portadas
- Edición de título, artista, artista del álbum, álbum, número/total de pistas, número/total de discos, año, género, compositor, comentario y **portada frontal incrustada**.
- Aplicación masiva de los datos de álbum y portada a toda la cola.
- **Guardado directo *in-place*** en archivos `.dsf` existentes sin reescribir ni alterar el flujo de audio DSD.

### 6. Interfaz de escritorio minimalista
- **Arrastrar y soltar** archivos sueltos o imágenes `.iso` directamente a la ventana.
- Indicador de **Ruta de señal** en vivo (inspirado en Moon Player) que muestra la cadena exacta de procesamiento para la pista activa.
- Tema **oscuro y claro** monocromo, cola con selección individual/masiva, progreso por etapa en tiempo real y protección contra sobrescritura accidental del archivo fuente (sufijo `_moon`).

---

## Estructura del proyecto

```text
moon-converter/
├── Cargo.toml                         # Workspace Rust (edición 2021, MIT)
├── crates/
│   ├── moon-core/                     # Motor DSP f64, DSF/DFF/DST, SACD ISO, silencios y metadatos
│   │   ├── src/dsd/                   # Lectores/escritores DSF, DFF y decodificador MPEG-4 DST
│   │   ├── src/dsp/                   # Sobremuestreo multietapa, SDM 3.º/5.º/7.º y DSD→PCM
│   │   ├── src/pcm/                   # Decodificador Symphonia y escritor WAV
│   │   ├── src/sacd/                  # Lector nativo Scarlet Book SACD ISO
│   │   ├── src/metadata.rs            # ID3v2.3 + carga de portadas
│   │   ├── src/silence.rs             # Análisis de forma de onda, CIC-2 y preescucha base64
│   │   ├── src/pipeline.rs            # Orquestación de inspección, rutas y conversión
│   │   └── tests/engine_tests.rs      # Pruebas de bit-exactitud, SNR FFT, silencios y SACD ISO
│   └── moon-cli/                      # Herramienta de línea de comandos (`moon-converter`)
├── apps/
│   └── desktop/                       # Aplicación de escritorio (Tauri v2 + React 19 + TypeScript)
│       ├── src/                       # UI React, Zustand, WaveformTrimmer, MetadataEditor, DspSettings
│       ├── src-tauri/                 # Comandos IPC Tauri, lote paralelo rayon y empaquetado NSIS
│       └── scripts/                   # Scripts de empaquetado MSIX para Microsoft Store
└── docs/
    ├── DOCUMENTACION.md               # Documentación técnica y guía de usuario completa
    ├── PUBLICACION-WINDOWS.md         # Publicación en Microsoft Store (MSIX) y firma Authenticode
    └── brand/                         # Logotipo e iconos vectoriales y PNG
```

---

## Requisitos y compilación

### Requisitos
- **Rust** (toolchain estable; en Windows, MSVC Build Tools con C++)
- **Node.js 20+** y **npm**
- En Windows: WebView2 (incluido en Windows 10/11)

### Ejecutar la aplicación de escritorio en desarrollo
```powershell
cd apps\desktop
npm install
npm run tauri dev
```

### Compilar el instalador de escritorio (Windows NSIS)
```powershell
cd apps\desktop
npm run tauri build
```
El instalador NSIS (español e inglés, por usuario) se genera en `target\release\bundle\nsis\`. Para empaquetar `.msix` para Microsoft Store o firmar con SignPath, consulta [docs/PUBLICACION-WINDOWS.md](docs/PUBLICACION-WINDOWS.md).

### Compilar solo la CLI
```powershell
cargo build --release -p moon-cli
```

---

## Uso de la CLI (`moon-converter`)

```powershell
# 1. Inspeccionar un archivo de audio o una imagen SACD ISO (salida JSON)
cargo run --release -p moon-cli -- inspect "album.iso"

# 2. Detectar silencio inicial automáticamente
cargo run --release -p moon-cli -- detect-silence "pista.dsf" --threshold-db -60 --pre-roll-ms 40

# 3. Convertir DFF a DSF sin pérdida recortando silencio inicial
cargo run --release -p moon-cli -- convert "track.dff" --format dsf --trim-silence

# 4. Convertir FLAC/WAV a DSD128 con filtro de fase mínima y modulador 7.º orden CRFB
cargo run --release -p moon-cli -- convert "master.flac" --format dsf --dsd-rate dsd128 --phase minimum --modulator crfb7 --gain-db -6.0

# 5. Extraer todas las pistas de un SACD ISO a una carpeta específica
cargo run --release -p moon-cli -- convert "album.iso" --format dsf --output-dir "salida"
```

| Opción de `convert` | Valores | Por defecto | Descripción |
|---|---|---|---|
| `-o, --output-dir <DIR>` | Ruta | Junto al origen | Carpeta de destino |
| `-f, --format <FMT>` | `dsf`, `dff`, `wav` | `dsf` | Formato de salida |
| `-r, --dsd-rate <RATE>` | `direct`, `dsd64`, `dsd128`, `dsd256`, `dsd512` | `direct` | Tasa DSD (`direct` conserva tasa DSD o usa DSD64 desde PCM) |
| `--phase <PHASE>` | `linear`, `minimum` | `linear` | Fase del filtro FIR de sobremuestreo |
| `--modulator <MOD>` | `clans5`, `crfb7`, `fast3` | `clans5` | Modulador Sigma-Delta |
| `--gain-db <DB>` | Número (dB) | `-6.0` | Ganancia / nivel 0 dB SACD |
| `--trim-silence` | Bandera | `false` | Activa recorte automático de silencio inicial |
| `--threshold-db <DB>` | Número (dBFS) | `-60.0` | Umbral para detección automática |
| `--start-ms <MS>` | Milisegundos | *(ninguno)* | Recorte manual exacto de inicio (anula `--trim-silence`) |

---

## Pruebas automáticas

El workspace incluye pruebas de integración en `crates/moon-core/tests/engine_tests.rs` que verifican:
1. **Bit-exactitud DFF ↔ DSF** de ida y vuelta, preservación de metadatos/portada y edición *in-place* en DSF sin alterar muestras.
2. **Calidad DSP (SNR por FFT Blackman-Harris en 40 Hz–20 kHz)** para los tres moduladores (`Fast3rd`, `Clans5th`, `Crfb7th`), fase lineal y mínima, y cambio de familia `48 kHz → DSD64`.
3. **Detección y recorte de silencios** (automático y manual) tanto en PCM como en DSD (`0x69`).
4. **Lectura y extracción sin pérdida de SACD ISO** sobre una imagen Scarlet Book sintética completa.

```powershell
cargo test --workspace
```

Para comprobar tipado y compilación del frontend:
```powershell
cd apps\desktop
npm run typecheck
npm run build
```

---

## Documentación adicional

- [**Documentación técnica y guía de usuario (Español)**](docs/DOCUMENTACION.md) — arquitectura detallada, pipeline DSP 64-bit, formato SACD ISO/DSD, API IPC de Tauri y recomendaciones de uso.
- [**Technical Documentation & User Guide (English)**](docs/DOCUMENTATION.en.md) — English version of the full technical documentation.
- [**Publicación en Windows**](docs/PUBLICACION-WINDOWS.md) — empaquetado MSIX para Microsoft Store y firma Authenticode gratuita (SignPath).
- [**Avisos de terceros**](THIRD-PARTY-NOTICES.md) — licencias de dependencias de Rust y Node.js.

---

## Licencia

Distribuido bajo licencia **MIT**. Consulta el archivo [LICENSE](LICENSE) para más detalles.  
© 2026 Sara Artemisa R.

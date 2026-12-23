# Documentación técnica y guía de usuario — Moon Converter

> **Español** · [English](DOCUMENTATION.en.md)

Esta guía documenta en detalle la arquitectura, el motor DSP de 64 bits, los contenedores de audio, los comandos IPC de escritorio, la CLI y los flujos de trabajo recomendados de **Moon Converter** (`v0.2.0`, licencia MIT).

---

## Índice

1. [Visión general y relación con Moon Player](#1-visión-general-y-relación-con-moon-player)
2. [Arquitectura del workspace](#2-arquitectura-del-workspace)
3. [Contenedores DSD y extracción nativa de SACD ISO](#3-contenedores-dsd-y-extracción-nativa-de-sacd-iso)
4. [Motor DSP de 64 bits (PCM → DSD, DSD → PCM y PCM → PCM)](#4-motor-dsp-de-64-bits-pcm--dsd-dsd--pcm-y-pcm--pcm)
5. [Detección de silencios, forma de onda y preescucha](#5-detección-de-silencios-forma-de-onda-y-preescucha)
6. [Metadatos ID3v2.3 y portadas](#6-metadatos-id3v23-y-portadas)
7. [Interfaz de escritorio y API IPC (Tauri v2)](#7-interfaz-de-escritorio-y-api-ipc-tauri-v2)
8. [Referencia completa de la CLI (`moon-cli`)](#8-referencia-completa-de-la-cli-moon-cli)
9. [Guía práctica de configuración recomendada](#9-guía-práctica-de-configuración-recomendada)
10. [Desarrollo, pruebas y distribución](#10-desarrollo-pruebas-y-distribución)

---

## 1. Visión general y relación con Moon Player

**Moon Converter** es una aplicación independiente creada para resolver las tareas más habituales de archivo y preparación de bibliotecas de alta resolución:

- Pasar colecciones `.dff` (incluyendo **DST** comprimido) a `.dsf` con soporte nativo de etiquetas ID3v2.3 y portadas.
- Extraer imágenes **SACD ISO** directamente a `.dsf` o `.dff` sin depender de binarios externos (`sacd_extract.exe`).
- Convertir archivos PCM (WAV, FLAC, AIFF, ALAC, MP3, OGG) a **DSD64–DSD512** con filtros de doble precisión y moduladores Sigma-Delta de alto rendimiento, o decimar DSD a WAV PCM.
- Recortar silencios iniciales/finales (automática o manualmente) verificando el corte visualmente y al oído antes de convertir.

Comparte la estética monocroma de **Moon Player** (`#0a0a0a` / `#f3f3f0`, tipografía *Source Sans 3* y concepto de «Ruta de señal»), pero vive en su propio repositorio y no modifica ningún archivo de Moon Player.

---

## 2. Arquitectura del workspace

El repositorio es un workspace Cargo de tres miembros:

| Miembro | Ruta | Responsabilidad |
|---|---|---|
| `moon-core` | `crates/moon-core` | Biblioteca pura en Rust: contenedores DSF/DFF/DST, lector SACD ISO, decodificador PCM (`symphonia`), motor DSP `f64`, análisis de silencios/forma de onda, metadatos ID3v2.3 y pipeline de conversión. |
| `moon-cli` | `crates/moon-cli` | Binario `moon-converter` con `clap` para inspección (`inspect`), análisis de silencios (`detect-silence`) y conversión (`convert`). |
| `moon-converter-desktop` | `apps/desktop/src-tauri` + `apps/desktop/src` | Aplicación de escritorio **Tauri v2 + React 19 + TypeScript + Zustand** con conversión por lotes paralela (`rayon`) y progreso en tiempo real. |

### Flujo de datos

```text
Archivos / SACD ISO
        │
        ▼
inspect_path() ──► Vec<TrackSourceInfo> (formato, tasa, canales, metadatos, silencio inicial)
        │
        ├─► analyze_track_waveform()       ──► WaveformData (picos, RMS dBFS, inicio/fin auto)
        ├─► generate_audio_preview_base64()──► WAV corto en base64 para preescucha instantánea
        ├─► update_dsf_metadata_in_place() ──► Escritura directa ID3v2.3 en .dsf sin tocar audio
        └─► convert_track()                ──► Archivo de salida (.dsf / .dff / .wav) + ProgressEvent
```

### Rutas de conversión en `pipeline.rs`

`convert_track` elige automáticamente la ruta óptima según la fuente y el destino:

1. **DFF / DSF / SACD ISO → DSF / DFF a la misma tasa DSD (`dsd_rate = direct` o igual a la fuente):**  
   Camino **100 % sin pérdida (1-bit directo)** en streaming por bloques de 256 KiB/canal. No pasa por PCM ni remuestrea.
2. **Fuente DSD → otra tasa DSD (p. ej. DSD64 → DSD128) o salida WAV:**  
   Decima el flujo DSD a PCM en `f64` (176.4 kHz para remuestreo DSD, o la frecuencia elegida para WAV) con +6 dB de compensación SACD, y después escribe WAV o vuelve a modular a la tasa DSD destino.
3. **Fuente PCM → DSF / DFF:**  
   Decodifica el archivo completo a `f64` planar vía `symphonia`, aplica recorte exacto (y micro *fade-in* si corresponde), sobremuestrea en `f64` y modula con el modulador Sigma-Delta elegido.
4. **Fuente PCM → WAV:**  
   Decodifica a `f64`, aplica recorte, remuestrea con Kaiser-sinc solo si cambia la frecuencia de muestreo y escribe WAV de 16/24 bits entero o 32 bits flotante (`hound`).

---

## 3. Contenedores DSD y extracción nativa de SACD ISO

### DSF (`crates/moon-core/src/dsd/dsf.rs`)
- Formato estándar Sony DSF: bloques intercalados de **4096 bytes por canal** con orden de bits **LSB-first**.
- Conversión MSB↔LSB mediante tabla de búsqueda (LUT) de 256 entradas.
- El último bloque parcial se rellena con el byte neutro de silencio DSD (`0x69`) para evitar saltos de continua.
- Soporte completo de bloque de metadatos **ID3v2.3** al final del archivo, incluyendo actualización *in-place* (`update_dsf_metadata_in_place`) que actualiza el puntero de metadatos y el tamaño total del archivo sin reescribir las muestras de audio.

### DFF y decodificador DST (`crates/moon-core/src/dsd/dff.rs`, `dst.rs`)
- Soporte de archivos Philips DSDIFF (`.dff`) tanto sin comprimir (`DSD `) como comprimidos con **DST** (`DST `, MPEG-4 Audio Lossless Coding for DSD).
- Lectura de metadatos embebidos (chunks `DIAR`, `DITI` e `ID3 ` cuando están presentes) y preservación al convertir a DSF.
- El decodificador DST está implementado en Rust puro, sin librerías C externas.

### SACD ISO (`crates/moon-core/src/sacd/mod.rs`)
- Detección automática del diseño de sectores de la imagen ISO:
  - **2048 bytes** (ISO estándar, offset de cabecera 0).
  - **2064 bytes** (sectores raw con cabecera de 12 bytes).
- Lectura de estructuras **Scarlet Book**:
  - `SACDMTOC` (sector 510): tabla maestra, año, género, número/total de discos y punteros a las áreas.
  - `SACDText` (sector 511): título y artista del álbum/disco y editor.
  - Áreas Estéreo (`TWOCHTOC`) y Multicanal (`MULCHTOC`): lista de pistas (`SACDTRL1` / `SACDTRL2`) y títulos por pista (`SACDTTxt`).
  - Decodificación de juegos de caracteres del estándar SACD (UTF-8/ASCII, Shift-JIS, UTF-16BE y Windows-1252).
- Soporte de tramas DSD sin comprimir (`3-in-14` y `3-in-16`) y comprimidas en **DST**.
- Cuando `create_album_subfolder` está activo, crea automáticamente una carpeta con el nombre del álbum (añadiendo `(Multicanal)` para el área multicanal) y nombra cada pista como `NN - Título.ext`.

---

## 4. Motor DSP de 64 bits (PCM → DSD, DSD → PCM y PCM → PCM)

Todo el procesamiento de señal opera internamente en punto flotante de **64 bits (`f64`)** y paraleliza los canales mediante `rayon`.

### Sobremuestreo multietapa (`crates/moon-core/src/dsp/resampler.rs`)
1. **Cambio de familia (si `out_rate / in_rate` no es potencia de 2, p. ej. 48/96/192 kHz → DSD familia 44.1 kHz):**  
   Filtro polifásico **Kaiser-sinc** de 64 taps (`beta = 10.0`) con tabla de **512 subfases** e interpolación lineal, llevando la señal a una tasa intermedia de la familia destino (`176.4` o `352.8 kHz`).
2. **Etapa ×2 de alta selectividad (para tasas ≤ 192 kHz):**  
   Filtro FIR de **127 taps** (`cutoff = 0.455`, ventana Kaiser `beta = 10.5`) disponible en:
   - **Fase lineal (`FilterPhase::Linear`):** respuesta al impulso simétrica sin distorsión de fase.
   - **Fase mínima (`FilterPhase::Minimum`):** obtenido por transformación cepstral FFT (`rustfft`), eliminando el *pre-ringing* para una respuesta más rápida a transitorios.
3. **Etapas intermedias ×2 (halfband):**  
   Cascada de filtros **halfband** de 23 taps (aprovechando los ceros exactos en taps pares) hasta alcanzar `352.8 kHz` (DSD64/128) o `705.6 kHz` (DSD256/512).
4. **Etapa final hasta la tasa DSD objetivo:**  
   Interpolación cúbica de **Hermite** en `f64` (×4 a ×32), que a ≥ 352.8 kHz ofrece > 125 dB de SNR en banda audible con altísima velocidad.

### Moduladores Sigma-Delta (`crates/moon-core/src/dsp/sdm.rs`)
Todos los moduladores utilizan arquitectura **Unity-STF CRFF (`STF(z) = 1`, `H_inf = 1.45`)**:
- Respuesta de amplitud y fase plana (`0.000 dB`, `0.000°`) en toda la banda audible.
- Los integradores procesan solo el error de cuantización `(u - y)`, maximizando el margen de estabilidad.
- Dither **TPDF infinitesimal** (`~1.5e-5`, PRNG `xorshift64`) para eliminar tonos ociosos (*idle tones*) en silencio absoluto.
- Resonadores *unit-circle* que colocan ceros de la función de transferencia de ruido (NTF) dentro de la banda audible (10–20 kHz).

| Modulador | Orden | SNR medido (DSD64, 40 Hz–20 kHz) | Uso recomendado |
|---|---|---|---|
| `Clans5th` *(por defecto)* | 5.º orden (2 resonadores: 11.9 y 20.0 kHz) | ~114 dB | Equilibrio maestro para DSD64 / DSD128 / DSD256 |
| `Crfb7th` | 7.º orden | ~126 dB | Máxima resolución / menor piso de ruido |
| `Fast3rd` | 3.º orden (1 resonador: 17.1 kHz) | ~89 dB | Conversión muy rápida o pruebas |

### Ganancia SACD y bloqueo DC
- **Nivel 0 dB SACD (`gain_db`):** por defecto **`-6.0 dB`** (índice de modulación del 50 %, conforme al estándar Scarlet Book para evitar sobrecarga del modulador). También seleccionable en `-3.0 dB` y `0.0 dB`.
- **Bloqueo DC (`dc_blocker`):** filtro paso-alto suave de **5 Hz** antes de la modulación para eliminar desplazamientos de continua.

### Decimación DSD → PCM (`crates/moon-core/src/dsp/dsd_to_pcm.rs`)
- Convierte flujos DSD64–DSD512 a PCM `f64` (44.1 / 48 / 88.2 / 96 / 176.4 / 192 kHz) aplicando +6 dB de compensación estándar y escritura WAV en 16 bit PCM, 24 bit PCM o 32 bit float.

---

## 5. Detección de silencios, forma de onda y preescucha

Implementado en `crates/moon-core/src/silence.rs` y expuesto visualmente en `WaveformTrimmer.tsx`:

- **Análisis en DSD sin decodificación pesada:** utiliza un filtro **CIC-2** directamente sobre los bits DSD para rechazar el ruido de cuantización ultrasónico (> 25 kHz) y medir con fidelidad la energía en banda audible.
- **Análisis en PCM:** calcula picos normalizados y RMS en dBFS directamente sobre las muestras decodificadas.
- **Parámetros configurables (`TrimConfig`):**
  - `mode`: `auto` (detección por umbral) o `manual` (arrastrando la línea de corte o editando milisegundos).
  - `threshold_db`: umbral de silencio en dBFS (por defecto `-60.0 dB`).
  - `pre_roll_ms`: margen de seguridad antes del inicio real de la música (por defecto `40 ms`) para no recortar ataques ni transitorios.
  - `trim_end`: opción para recortar también el silencio final.
  - `fade_in_ms`: micro *fade-in* de `5 ms` en salidas PCM para evitar clics.
- **Preescucha (`generate_audio_preview_base64`):** genera un fragmento WAV ligero en base64 a partir del punto de corte seleccionado (también desde `.dsf`, `.dff` y pistas de `.iso`) para confirmar auditivamente que el corte no corta el inicio musical.
- **Editor visual:** canvas HiDPI monocromo con zoom de **5 s**, **15 s** o **pista completa**, guía punteada del umbral dBFS, sombreado de la zona descartada y cabezal de reproducción animado.

---

## 6. Metadatos ID3v2.3 y portadas

Implementado en `crates/moon-core/src/metadata.rs` y `MetadataEditor.tsx`:

- Campos soportados en `TrackMetadata`:
  - `title`, `artist`, `album`, `album_artist`
  - `track_number`, `total_tracks`, `disc_number`, `total_discs`
  - `year`, `genre`, `composer`, `comment`
  - `cover` (`CoverArt`: `mime_type` + `data_base64`, incrustada como carátula frontal `APIC` en ID3v2.3)
- En la interfaz de escritorio:
  - Permite cargar o quitar portada desde archivo de imagen (PNG/JPEG/WebP).
  - Botón **«Aplicar álbum y portada a toda la cola»** para etiquetar discos completos en segundos.
  - Botón **«Guardar en DSF»** para escribir los cambios *in-place* sobre un archivo `.dsf` existente sin reconvertirlo.

---

## 7. Interfaz de escritorio y API IPC (Tauri v2)

### Estructura de la interfaz (`apps/desktop/src/`)
- **Panel izquierdo (Cola):** zona de arrastrar y soltar archivos/ISO, selección individual o global, insignias de formato (DSD/PCM), pastilla de recorte activo (`-XXX ms`), progreso por etapa y botón de cancelación.
- **Panel derecho (Inspector en 3 pestañas):**
  1. **Recorte (`WaveformTrimmer`):** forma de onda, zoom, umbral, *pre-roll*, preescucha y aplicar a toda la cola.
  2. **Metadatos (`MetadataEditor`):** formulario ID3v2.3, portada, aplicar a cola y guardado *in-place* en DSF.
  3. **Ajustes DSP (`DspSettings`):** tarjeta de **Ruta de señal** en vivo, formato de salida (DSF/DFF/WAV), tasa DSD, fase de filtro, modulador SDM, ganancia SACD, DC blocker, parámetros WAV y carpeta destino.
- **Estado global (`store.ts`):** gestionado con **Zustand** (cola, pista activa, tema oscuro/claro, configuración DSP y avisos).

### Comandos Tauri (`apps/desktop/src-tauri/src/lib.rs`)

| Comando | Parámetros | Retorno | Descripción |
|---|---|---|---|
| `inspect_files` | `paths: Vec<String>` | `Vec<TrackSourceInfo>` | Inspecciona archivos y expande pistas de SACD ISO. |
| `analyze_waveform` | `source, window_start_ms, window_end_ms, bins, threshold_db, pre_roll_ms` | `WaveformData` | Calcula picos, RMS y puntos automáticos de silencio. |
| `preview_audio` | `source, start_ms, duration_ms` | `String` (WAV base64) | Genera preescucha instantánea desde el punto de corte. |
| `load_cover_image` | `path: String` | `CoverArt` | Carga una imagen local como portada base64 con MIME. |
| `save_dsf_metadata` | `path: String, metadata: TrackMetadata` | `()` | Escribe metadatos ID3v2.3 *in-place* en un `.dsf`. |
| `start_batch_conversion` | `jobs: Vec<ConversionJob>, config: ConversionConfig` | `Vec<ConversionOutcome>` | Ejecuta la cola en paralelo con `rayon`. |
| `cancel_conversion` | *(ninguno)* | `()` | Activa la bandera atómica de cancelación cooperativa. |
| `take_opened_files` | *(ninguno)* | `Vec<String>` | Entrega una sola vez los archivos con los que se abrió el programa. |

**Eventos emitidos al frontend:**
- `conversion-progress` → payload `ProgressEvent` (`track_id`, `stage`, `progress: 0.0..1.0`, `done`, `output_path`, `error`).
- `files-opened` → sin datos: otra apertura del programa (p. ej. Moon Player) dejó archivos por recoger con `take_opened_files`.

### Protección contra sobrescritura
Si la ruta destino calculada por `resolve_output_path` coincide exactamente con el archivo fuente original (por ejemplo, recortando un `.dsf` en la misma carpeta), Moon Converter añade automáticamente el sufijo `_moon` (`archivo_moon.dsf`) para nunca destruir el original.

Tampoco reemplaza ningún otro archivo: si el nombre ya existe en la carpeta de destino, o lo usa otra pista del mismo lote, guarda la nueva como `archivo (2).dsf`, `archivo (3).dsf`… Una conversión que falla o se cancela no deja ningún archivo a medias.

---

## 8. Referencia completa de la CLI (`moon-cli`)

Binario: `moon-converter` (`cargo run --release -p moon-cli -- <subcomando>`).

### `inspect <INPUT>`
Inspecciona cualquier archivo soportado o SACD ISO y vuelca en stdout un arreglo JSON con todos los objetos `TrackSourceInfo` (incluidos metadatos, duración, tasa, canales y detección rápida de silencio inicial en DSF/DFF sin DST).

### `detect-silence <INPUT>`
Analiza los primeros 20 segundos de cada pista e imprime el silencio inicial detectado en milisegundos.
- `--threshold-db <DB>` *(por defecto `-60.0`)*
- `--pre-roll-ms <MS>` *(por defecto `40.0`)*

### `convert <INPUT>`
Convierte el archivo o todas las pistas de un SACD ISO.
- `-o, --output-dir <DIR>`: carpeta destino *(por defecto junto al archivo original)*.
- `-f, --format <dsf|dff|wav>` *(por defecto `dsf`)*.
- `-r, --dsd-rate <direct|dsd64|dsd128|dsd256|dsd512>` *(por defecto `direct`)*.
- `--phase <linear|minimum>` *(por defecto `linear`)*.
- `--modulator <clans5|crfb7|fast3>` *(por defecto `clans5`)*.
- `--gain-db <DB>` *(por defecto `-6.0`)*.
- `--trim-silence`: activa recorte automático de silencio inicial.
- `--threshold-db <DB>` *(por defecto `-60.0`)*.
- `--start-ms <MS>`: recorte manual exacto de inicio (tiene prioridad sobre `--trim-silence`).

---

## 9. Guía práctica de configuración recomendada

| Escenario | Formato | Tasa DSD | Filtro | Modulador | Ganancia |
|---|---|---|---|---|---|
| **DFF (o DST) → DSF con etiquetas** | `DSF` | `Directo` | *(no aplica)* | *(no aplica)* | *(no aplica)* |
| **Extraer SACD ISO sin pérdida** | `DSF` | `Directo` | *(no aplica)* | *(no aplica)* | *(no aplica)* |
| **FLAC/WAV → DSD64 / DSD128 equilibrado** | `DSF` | `DSD64` o `DSD128` | `Fase lineal` | `5.º CLANS` | `-6.0 dB` + DC blocker |
| **Máxima resolución en DAC DSD128/256** | `DSF` | `DSD128` o `DSD256` | `Fase mínima` (transitorios) o `Lineal` | `7.º CRFB` | `-6.0 dB` + DC blocker |
| **DSD → WAV para edición o compatibilidad** | `WAV` | *(no aplica)* | *(decimación 64-bit)* | *(no aplica)* | `88.2` o `176.4 kHz` · `24 bit` |

---

## 10. Desarrollo, pruebas y distribución

### Comandos principales
```powershell
# Pruebas completas del motor (bit-exactitud, SNR FFT, silencios y SACD ISO)
cargo test --workspace

# Verificación de tipos y compilación del frontend
cd apps\desktop
npm run typecheck
npm run build

# Ejecutar app de escritorio en desarrollo
npm run tauri dev

# Compilar instalador NSIS (Windows x64)
npm run tauri build
```

### Distribución en Windows
- **Instalador NSIS** configurado en `apps/desktop/src-tauri/tauri.conf.json` (`installMode: currentUser`, idiomas español e inglés, incluye `LICENSE.txt` y `THIRD-PARTY-NOTICES.md`).
- **Microsoft Store (MSIX)** y firma **Authenticode / SignPath**: ver [docs/PUBLICACION-WINDOWS.md](PUBLICACION-WINDOWS.md).

### Licencia y avisos de terceros
- Licencia del proyecto: **MIT** ([LICENSE](../LICENSE), © 2026 Sara Artemisa R.).
- Dependencias y atribuciones: [THIRD-PARTY-NOTICES.md](../THIRD-PARTY-NOTICES.md).

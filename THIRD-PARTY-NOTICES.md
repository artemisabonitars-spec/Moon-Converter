# Avisos de software de terceros — Moon Converter

Moon Converter está licenciado bajo la **Licencia MIT** (ver `LICENSE` / `LICENSE.txt`) e incluye o enlaza las siguientes bibliotecas de código abierto:

## Dependencias Rust (`Cargo.toml`)

| Crate | Licencia | Uso |
|---|---|---|
| `tauri` / `tauri-plugin-dialog` / `tauri-plugin-opener` / `tauri-plugin-single-instance` | Apache-2.0 OR MIT | Marco de aplicación de escritorio y diálogos nativos |
| `symphonia` | MPL-2.0 | Decodificación de formatos PCM (WAV, FLAC, AIFF, ALAC, MP3, OGG, AAC) |
| `rustfft` | MIT OR Apache-2.0 | Transformada rápida de Fourier para filtros de fase mínima y pruebas DSP |
| `rayon` | MIT OR Apache-2.0 | Procesamiento paralelo por canal y por lotes |
| `id3` | MIT | Lectura y escritura de etiquetas ID3v2.3 / ID3v2.4 y portadas en DSF/DFF |
| `hound` | Apache-2.0 | Escritura de archivos WAV (16, 24 y 32 bits) |
| `serde` / `serde_json` | MIT OR Apache-2.0 | Serialización de metadatos y comunicación IPC |
| `thiserror` | MIT OR Apache-2.0 | Definición de tipos de error |
| `base64` | MIT OR Apache-2.0 | Codificación de portadas y audio de preescucha |
| `encoding_rs` | (Apache-2.0 OR MIT) AND BSD-3-Clause | Decodificación de cadenas SACDText (ISO-8859-1, Shift-JIS, UTF-16BE) |
| `clap` | MIT OR Apache-2.0 | Interfaz de línea de comandos (`moon-cli`) |

## Dependencias Frontend (`apps/desktop/package.json`)

| Paquete | Licencia | Uso |
|---|---|---|
| `react` / `react-dom` | MIT | Interfaz de usuario |
| `zustand` | MIT | Gestión de estado de la cola y configuración |
| `lucide-react` | ISC | Iconografía minimalista |
| `@fontsource-variable/source-sans-3` | OFL-1.1 | Tipografía *Source Sans 3* |
| `@tauri-apps/api` / `@tauri-apps/plugin-dialog` / `@tauri-apps/plugin-opener` | Apache-2.0 OR MIT | Puente IPC con el backend Tauri |

## Tiempo de ejecución del sistema
- **Microsoft Edge WebView2** (distribuido por Microsoft bajo los términos del SDK de WebView2).

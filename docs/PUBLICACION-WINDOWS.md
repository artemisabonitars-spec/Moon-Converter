# Publicación en Windows sin alertas de SmartScreen

Moon Converter es un proyecto público bajo **Licencia MIT** (`© 2026 Sara Artemisa R.`).
Para distribuirlo en Windows **gratis y sin avisos de Microsoft Defender SmartScreen**, existen dos vías principales ya preparadas en este repositorio:

---

## Opción 1 (Recomendada): Microsoft Store con MSIX (gratis, sin SmartScreen desde el día 1)

Al publicar en **Microsoft Store**, Microsoft firma el paquete `.msix` automáticamente con su certificado de confianza. Esto elimina SmartScreen en cualquier PC con Windows 10/11 desde la primera descarga, ofrece actualizaciones automáticas y además hace disponible la app por `winget`.

### Pasos únicos en Partner Center
1. Crea o entra a tu cuenta individual (gratis) en [Microsoft Partner Center](https://partner.microsoft.com/).
2. Crea una nueva app y reserva el nombre **Moon Converter**.
3. En **Product management → Product identity**, copia dos valores:
   - `Package/Identity/Name` (ej. `12345SaraArtemisaR.MoonConverter`)
   - `Package/Identity/Publisher` (ej. `CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX`)

### Generar el `.msix` listo para la Store
Desde la raíz del repositorio:

```powershell
# 1. Compilar el binario standalone con el frontend incrustado
cd apps\desktop
npm run tauri -- build --no-bundle

# 2. Empaquetar el .msix con tu identidad de Partner Center (sin firma local: la Store lo firma)
cd ..\..
.\apps\desktop\scripts\build-msix.ps1 `
  -IdentityName "TU_IDENTITY_NAME" `
  -Publisher "CN=TU_PUBLISHER_ID" `
  -PublisherDisplayName "Sara Artemisa R." `
  -Version "0.1.0.0"
```

El paquete se genera en `target\release\bundle\msix\MoonConverter_0.1.0.0_x64.msix` con:
- `moon-converter-desktop.exe` (frontend + *Source Sans 3* incrustados)
- `LICENSE.txt` (Licencia MIT) y `THIRD-PARTY-NOTICES.md`
- Todos los recursos visuales requeridos por Microsoft Store (`StoreLogo`, `Square44x44`, `Square71x71`, `Square150x150`, `Square310x310`, `Wide310x150`, `SplashScreen`)

Solo sube ese `.msix` en Partner Center y envía a certificación.

---

## Opción 2: Firma Authenticode gratuita para Open Source (GitHub Releases `.exe`)

Como `Moon-Converter` es un repositorio **público con licencia MIT**, puedes solicitar firma gratuita de código abierto en **[SignPath Foundation](https://signpath.org/)**:

1. Registra `artemisabonitars-spec/Moon-Converter` en SignPath Foundation (gratuito para proyectos OSS públicos con licencia OSI como MIT).
2. Configura un workflow de GitHub Actions que compile el instalador NSIS (`npm run tauri -- build --bundles nsis`) y envíe `Moon Converter_x.y.z_x64-setup.exe` y `moon-converter-desktop.exe` a la acción oficial de SignPath para firmarlos con sello de tiempo SHA-256.
3. Si dispones de un certificado `.pfx` propio en local, también puedes firmar el MSIX directamente con:

```powershell
.\apps\desktop\scripts\build-msix.ps1 -PfxPath "ruta\cert.pfx" -PfxPassword "clave"
```

> **Nota sobre reputación:** Microsoft Store (Opción 1) elimina SmartScreen de inmediato; con un certificado OV/SignPath (Opción 2), Windows construye reputación rápidamente conforme se descarga y firma cada versión de manera constante.

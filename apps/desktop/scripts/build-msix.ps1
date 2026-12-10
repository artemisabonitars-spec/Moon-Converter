<#
.SYNOPSIS
Empaqueta Moon Converter como archivo .msix listo para Microsoft Store (firma gratuita sin SmartScreen)
o para pruebas locales con firma autofirmada (-SelfSign).

.EXAMPLE
# Paquete listo para subir a Microsoft Partner Center (la Store lo firma gratis):
.\apps\desktop\scripts\build-msix.ps1 `
  -IdentityName "12345SaraArtemisaR.MoonConverter" `
  -Publisher "CN=XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX"

.EXAMPLE
# Paquete local de prueba firmado con certificado temporal:
.\apps\desktop\scripts\build-msix.ps1 -SelfSign
#>
[CmdletBinding()]
param(
    [string]$IdentityName = "SaraArtemisaR.MoonConverter",
    [string]$Publisher = "CN=Sara Artemisa R.",
    [string]$PublisherDisplayName = "Sara Artemisa R.",
    [string]$Version = "0.1.0.0",
    [switch]$SelfSign,
    [string]$PfxPath = "",
    [string]$PfxPassword = "",
    [string]$TimestampUrl = "http://timestamp.digicert.com"
)

$ErrorActionPreference = "Stop"

$RepoRoot = Resolve-Path (Join-Path $PSScriptRoot "..\..\..")
$ExePath = Join-Path $RepoRoot "target\release\moon-converter-desktop.exe"
$IconsDir = Join-Path $RepoRoot "apps\desktop\src-tauri\icons"
$TemplatePath = Join-Path $RepoRoot "apps\desktop\packaging\msix\AppxManifest.template.xml"
$OutDir = Join-Path $RepoRoot "target\release\bundle\msix"
$StageDir = Join-Path $OutDir "staging"
$MsixPath = Join-Path $OutDir "MoonConverter_${Version}_x64.msix"

if (-not (Test-Path $ExePath)) {
    throw "No se encontró el binario compilado en $ExePath. Ejecuta primero: npm --prefix apps\desktop run tauri -- build --no-bundle"
}

# Localizar makeappx.exe y signtool.exe en Windows SDK
$SdkBinRoot = "C:\Program Files (x86)\Windows Kits\10\bin"
$MakeAppx = Get-ChildItem -Path $SdkBinRoot -Recurse -Filter "makeappx.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "\\x64\\" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName

if (-not $MakeAppx) {
    throw "No se encontró makeappx.exe en $SdkBinRoot. Instala Windows 10/11 SDK."
}

$SignTool = Get-ChildItem -Path $SdkBinRoot -Recurse -Filter "signtool.exe" -ErrorAction SilentlyContinue |
    Where-Object { $_.FullName -match "\\x64\\" } |
    Sort-Object FullName -Descending |
    Select-Object -First 1 -ExpandProperty FullName

# Preparar carpeta de empaquetado limpia
if (Test-Path $StageDir) { Remove-Item -Recurse -Force $StageDir }
$AssetsDir = Join-Path $StageDir "Assets"
New-Item -ItemType Directory -Force -Path $AssetsDir | Out-Null

# Copiar ejecutable, licencia MIT y avisos de terceros
Copy-Item $ExePath (Join-Path $StageDir "moon-converter-desktop.exe")
Copy-Item (Join-Path $RepoRoot "LICENSE") (Join-Path $StageDir "LICENSE.txt")
Copy-Item (Join-Path $RepoRoot "THIRD-PARTY-NOTICES.md") (Join-Path $StageDir "THIRD-PARTY-NOTICES.md")

# Copiar tiles visuales requeridos por Microsoft Store
$Tiles = @(
    "StoreLogo.png",
    "Square44x44Logo.png",
    "Square71x71Logo.png",
    "Square150x150Logo.png",
    "Square310x310Logo.png",
    "Wide310x150Logo.png",
    "SplashScreen.png"
)
foreach ($tile in $Tiles) {
    $src = Join-Path $IconsDir $tile
    if (-not (Test-Path $src)) {
        throw "Falta el recurso visual MSIX: $src"
    }
    Copy-Item $src (Join-Path $AssetsDir $tile)
}

# Renderizar AppxManifest.xml
$ManifestContent = Get-Content -Raw -Encoding UTF8 $TemplatePath
$ManifestContent = $ManifestContent.Replace("__IDENTITY_NAME__", $IdentityName)
$ManifestContent = $ManifestContent.Replace("__PUBLISHER__", $Publisher)
$ManifestContent = $ManifestContent.Replace("__PUBLISHER_DISPLAY_NAME__", $PublisherDisplayName)
$ManifestContent = $ManifestContent.Replace("__VERSION__", $Version)
[System.IO.File]::WriteAllText((Join-Path $StageDir "AppxManifest.xml"), $ManifestContent, [System.Text.UTF8Encoding]::new($false))

# Empaquetar .msix
if (Test-Path $MsixPath) { Remove-Item -Force $MsixPath }
Write-Host "Empaquetando MSIX con $MakeAppx ..."
& $MakeAppx pack /d $StageDir /p $MsixPath /o
if ($LASTEXITCODE -ne 0) {
    throw "makeappx falló con código $LASTEXITCODE"
}

# Firma opcional con certificado PFX (OV/EV o SignPath) o autofirmado para pruebas locales
if ($PfxPath) {
    if (-not $SignTool) { throw "No se encontró signtool.exe para firmar el MSIX." }
    $signArgs = @("sign", "/fd", "SHA256", "/f", $PfxPath)
    if ($PfxPassword) { $signArgs += @("/p", $PfxPassword) }
    $signArgs += @("/tr", $TimestampUrl, "/td", "SHA256", $MsixPath)
    & $SignTool @signArgs
    if ($LASTEXITCODE -ne 0) { throw "signtool falló con código $LASTEXITCODE" }
} elseif ($SelfSign) {
    if (-not $SignTool) { throw "No se encontró signtool.exe para autofirmar el MSIX." }
    $cert = Get-ChildItem Cert:\CurrentUser\My |
        Where-Object { $_.Subject -eq $Publisher -and $_.EnhancedKeyUsageList.ObjectId -contains "1.3.6.1.5.5.7.3.3" } |
        Select-Object -First 1
    if (-not $cert) {
        $cert = New-SelfSignedCertificate `
            -Type Custom `
            -Subject $Publisher `
            -KeyUsage DigitalSignature `
            -FriendlyName "Moon Converter Dev Test" `
            -CertStoreLocation "Cert:\CurrentUser\My" `
            -TextExtension @("2.5.29.37={text}1.3.6.1.5.5.7.3.3", "2.5.29.19={text}")
    }
    & $SignTool sign /fd SHA256 /sha1 $cert.Thumbprint $MsixPath
    if ($LASTEXITCODE -ne 0) { throw "signtool autofirmado falló con código $LASTEXITCODE" }
    Write-Host "MSIX autofirmado para pruebas locales (thumbprint: $($cert.Thumbprint))."
} else {
    Write-Host "MSIX sin firma local listo para subir a Microsoft Partner Center (la Store lo firma gratis)."
}

$hash = (Get-FileHash -Algorithm SHA256 $MsixPath).Hash
$sizeMb = [Math]::Round((Get-Item $MsixPath).Length / 1MB, 2)
Write-Host ""
Write-Host "MSIX generado correctamente:"
Write-Host "  Archivo : $MsixPath ($sizeMb MB)"
Write-Host "  SHA-256 : $hash"

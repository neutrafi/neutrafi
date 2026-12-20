<#
.SYNOPSIS
    Builds the Windows installer: the effect DLL, the UI, then the NSIS installer.

.DESCRIPTION
    Run on Windows from any folder, with Rust, Node.js (dependencies already
    installed in rust/ui) and the Tauri prerequisites. Steps:
      1. cargo build -p nf-windows-effect --release  (produces NeutrafiEffect.dll)
      2. copy the DLL to rust/apps/desktop/effect/NeutrafiEffect.dll (gitignored)
      3. npm run build in rust/ui
      4. tauri build with tauri.windows.installer.conf.json (NSIS only)

    Plain `cargo check` and CI do not run this script, so they compile without the DLL.

.EXAMPLE
    powershell -ExecutionPolicy Bypass -File rust\scripts\build-windows-installer.ps1
#>
$ErrorActionPreference = 'Stop'

$rust = Split-Path -Parent $PSScriptRoot
$desktop = Join-Path $rust 'apps\desktop'
$ui = Join-Path $rust 'ui'
$dllSource = Join-Path $rust 'target\release\NeutrafiEffect.dll'
$dllStaged = Join-Path $desktop 'effect\NeutrafiEffect.dll'

function Invoke-Checked([string]$what, [scriptblock]$command) {
    & $command
    if ($LASTEXITCODE -ne 0) { throw "$what failed with exit code $LASTEXITCODE" }
}

Push-Location $rust
try {
    $inWorkspace = cargo metadata --no-deps --format-version 1 |
        ConvertFrom-Json |
        ForEach-Object { $_.packages } |
        Where-Object { $_.name -eq 'nf-windows-effect' }
    if (-not $inWorkspace) {
        throw "nf-windows-effect is not in the workspace yet. Its crate comes in a later task; it must build NeutrafiEffect.dll (a cdylib with lib name NeutrafiEffect)."
    }
    Invoke-Checked 'cargo build -p nf-windows-effect' { cargo build -p nf-windows-effect --release --locked }
    if (-not (Test-Path $dllSource)) {
        throw "cargo built nf-windows-effect but $dllSource is missing; the crate must set its lib name to NeutrafiEffect."
    }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path (Split-Path $dllStaged) | Out-Null
Copy-Item -Force -Path $dllSource -Destination $dllStaged

Push-Location $ui
try {
    Invoke-Checked 'npm run build' { npm run build }
} finally {
    Pop-Location
}

Push-Location $desktop
try {
    $tauri = Join-Path $ui 'node_modules\.bin\tauri.cmd'
    if (-not (Test-Path $tauri)) { throw "Tauri CLI not found at $tauri; run npm ci in rust/ui first." }
    Invoke-Checked 'tauri build' { & $tauri build --config tauri.windows.installer.conf.json }
} finally {
    Pop-Location
}

Write-Host "Installer written under $(Join-Path $rust 'target\release\bundle\nsis')"

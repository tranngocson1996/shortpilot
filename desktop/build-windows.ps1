# Build và cài ShortPilot trên Windows (chạy trong PowerShell, tại thư mục repo):
#   powershell -ExecutionPolicy Bypass -File desktop\build-windows.ps1
# Lần đầu tự cài Rust, Visual Studio Build Tools (C++) và tauri-cli (mất 10–20 phút).
# Các lần sau chỉ build phần thay đổi (khoảng 1–3 phút) rồi mở bộ cài.
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

function Have($cmd) { $null -ne (Get-Command $cmd -ErrorAction SilentlyContinue) }

if (-not (Have "cargo")) {
    Write-Host "== Cài Rust (rustup) ==" -ForegroundColor Cyan
    winget install --id Rustlang.Rustup -e --accept-source-agreements --accept-package-agreements
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}
if (-not (Test-Path "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe")) {
    Write-Host "== Cài Visual Studio Build Tools (C++) ==" -ForegroundColor Cyan
    winget install --id Microsoft.VisualStudio.2022.BuildTools -e --accept-source-agreements --accept-package-agreements `
        --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
}
if (-not (cargo tauri --version 2>$null)) {
    Write-Host "== Cài tauri-cli ==" -ForegroundColor Cyan
    cargo install tauri-cli --version "^2" --locked
}

Write-Host "== Lấy code mới nhất ==" -ForegroundColor Cyan
if (Have "git") { git pull --ff-only }

Write-Host "== Build ShortPilot ==" -ForegroundColor Cyan
Push-Location desktop\src-tauri
cargo tauri build --bundles nsis --config tauri.local.conf.json
Pop-Location

$setup = Get-ChildItem target\release\bundle\nsis\*-setup.exe | Sort-Object LastWriteTime -Descending | Select-Object -First 1
Write-Host "Xong: $($setup.FullName)" -ForegroundColor Green
Start-Process $setup.FullName

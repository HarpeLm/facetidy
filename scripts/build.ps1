# Builds the Rust face engine and the Blood app, then packs everything into one file: dist\FaceGrouper.exe
# Needs: Rust (cargo), Blood 0.0.23 (blood) and the models from scripts\get-models.ps1.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$models = Join-Path $root 'models'
foreach ($m in 'face_detection_yunet_2023mar.onnx', 'face_recognition_sface_2021dec.onnx') {
    if (-not (Test-Path (Join-Path $models $m))) { throw "Missing models\$m - run scripts\get-models.ps1 first." }
}
New-Item -ItemType Directory -Force $dist | Out-Null
if (-not $env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR = Join-Path $root 'engine\target' }

Write-Host '1/3  Rust face engine'
Push-Location (Join-Path $root 'engine')
try { cargo build --release; if ($LASTEXITCODE -ne 0) { throw 'The engine did not build.' } } finally { Pop-Location }
Copy-Item (Join-Path $env:CARGO_TARGET_DIR 'release\face-grouper.exe') $dist -Force
# the engine looks for its models in a "models" folder next to itself
New-Item -ItemType Directory -Force (Join-Path $dist 'models') | Out-Null
Copy-Item (Join-Path $models '*.onnx') (Join-Path $dist 'models') -Force

Write-Host '2/3  Blood app'
# "generic" makes a program for any 64-bit PC; leave it out to build for newer processors only (AVX2)
if (-not $env:BLOOD_CPU) { $env:BLOOD_CPU = 'generic' }
Push-Location (Join-Path $root 'app')
try { blood build facegrouper.main -o (Join-Path $dist 'facegrouper-app.exe'); if ($LASTEXITCODE -ne 0) { throw 'The app did not build.' } } finally { Pop-Location }

Write-Host '3/3  One file'
$one = Join-Path $dist 'FaceGrouper.exe'
if (Test-Path $one) { Remove-Item $one }
& (Join-Path $dist 'facegrouper-app.exe') pack $one --engine (Join-Path $dist 'face-grouper.exe') --models (Join-Path $dist 'models') --ui (Join-Path $root 'app\ui.html')
if ($LASTEXITCODE -ne 0) { throw 'Packing failed.' }
Write-Host "Done: $one"

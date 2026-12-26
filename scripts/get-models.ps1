# Downloads the two face models into .\models and checks them against known SHA-256 values.
# The models come from the OpenCV Zoo (https://github.com/opencv/opencv_zoo):
#   YuNet face detector  - MIT licence
#   SFace face recogniser - Apache-2.0 licence
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$dir = Join-Path $root 'models'
New-Item -ItemType Directory -Force $dir | Out-Null
$models = @(
    @{ name = 'face_detection_yunet_2023mar.onnx'
       url  = 'https://github.com/opencv/opencv_zoo/raw/main/models/face_detection_yunet/face_detection_yunet_2023mar.onnx'
       sha  = '8f2383e4dd3cfbb4553ea8718107fc0423210dc964f9f4280604804ed2552fa4' },
    @{ name = 'face_recognition_sface_2021dec.onnx'
       url  = 'https://github.com/opencv/opencv_zoo/raw/main/models/face_recognition_sface/face_recognition_sface_2021dec.onnx'
       sha  = '0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79' }
)
foreach ($m in $models) {
    $file = Join-Path $dir $m.name
    if (-not (Test-Path $file)) {
        Write-Host "Downloading $($m.name) ..."
        Invoke-WebRequest -Uri $m.url -OutFile $file -UseBasicParsing
    }
    $got = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
    if ($got -ne $m.sha) {
        Remove-Item $file
        throw "$($m.name) does not match the expected SHA-256 and was removed. Got $got"
    }
    Write-Host "OK  $($m.name)"
}
Write-Host "Models are ready in $dir"

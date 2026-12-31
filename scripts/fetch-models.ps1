# Download the embedded models into models/ (pinned revision).
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
New-Item -ItemType Directory -Force models | Out-Null
$rev = "ba40e475ebb59484ef5ffbfdd7cb030848525e34"
$base = "https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6/resolve/$rev"
Invoke-WebRequest "$base/shenava-rizeh-v1.6.tzf" -OutFile models/shenava-rizeh-v1.6.tzf
Invoke-WebRequest "$base/silero_vad.onnx" -OutFile models/silero_vad.onnx
Get-ChildItem models

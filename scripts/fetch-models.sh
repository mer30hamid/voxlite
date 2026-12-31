#!/usr/bin/env bash
# Download the embedded models into models/ (pinned revisions).
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p models
REV=ba40e475ebb59484ef5ffbfdd7cb030848525e34
BASE="https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6/resolve/$REV"
curl -fsSL -o models/shenava-rizeh-v1.6.tzf "$BASE/shenava-rizeh-v1.6.tzf"
curl -fsSL -o models/silero_vad.onnx "$BASE/silero_vad.onnx"
ls -lh models/

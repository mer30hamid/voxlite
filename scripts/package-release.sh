#!/bin/bash
# Package one platform release bundle.
#
# Usage: scripts/package-release.sh <platform> <version> <library> <models-dir>
#   platform   linux-x86_64 | linux-aarch64 | windows-x86_64 |
#              macos-arm64 | macos-x86_64 | android-aarch64
#   version    release tag, e.g. v1.0.0
#   library    built libtinyasr.so / libtinyasr.dylib / tinyasr.dll
#   models-dir folder holding shenava-rizeh-v1.6.tzf, en-fa.tzf.gz,
#              silero_vad.onnx.gz
#
# Creates dist/tinyasr-farsi-api-<version>-<platform>.tar.gz (zip on
# Windows) plus a .sha256 checksum file next to it. The bundle is
# self-contained: server script, library, models, launcher, licenses.
# The user only needs Python 3.11+ and ffmpeg.
set -euo pipefail

platform="${1:?platform required}"
version="${2:?version required}"
library="${3:?library path required}"
models_dir="${4:?models dir required}"

root="$(cd "$(dirname "$0")/.." && pwd)"
name="tinyasr-farsi-api-${version}-${platform}"
bundle="$root/dist/$name"

[ -s "$library" ] || { echo "package-release: library missing: $library" >&2; exit 1; }
for f in shenava-rizeh-v1.6.tzf en-fa.tzf.gz silero_vad.onnx.gz; do
    [ -s "$models_dir/$f" ] || { echo "package-release: model missing: $models_dir/$f" >&2; exit 1; }
done

rm -rf "$bundle"
mkdir -p "$bundle/lib" "$bundle/models"

cp "$root/tinyasr_farsi_api.py" "$bundle/"
cp "$root/README.md" "$root/LICENSE" "$root/THIRD_PARTY_NOTICES.md" "$bundle/"
cp "$library" "$bundle/lib/"
cp "$models_dir/shenava-rizeh-v1.6.tzf" "$models_dir/en-fa.tzf.gz" \
   "$models_dir/silero_vad.onnx.gz" "$bundle/models/"

if [ "$platform" = "windows-x86_64" ]; then
    cp "$root/run.bat" "$bundle/"
    archive="$root/dist/$name.zip"
    rm -f "$archive"
    (cd "$root/dist" && python3 -m zipfile -c "$name.zip" "$name")
else
    cp "$root/run.sh" "$bundle/"
    chmod +x "$bundle/run.sh"
    archive="$root/dist/$name.tar.gz"
    rm -f "$archive"
    tar -czf "$archive" -C "$root/dist" "$name"
fi

# Checksum with a bare filename, so `sha256sum -c` works in dist/.
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$root/dist" && sha256sum "$(basename "$archive")" > "$(basename "$archive").sha256")
else
    (cd "$root/dist" && shasum -a 256 "$(basename "$archive")" > "$(basename "$archive").sha256")
fi

rm -rf "$bundle"
ls -lh "$archive" "$archive.sha256"
cat "$archive.sha256"

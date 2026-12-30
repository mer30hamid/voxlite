#!/bin/sh
# Start tinyasr-farsi-api from a release bundle (Linux, macOS, Termux).
# Needs python3 and ffmpeg in PATH. No Rust, no build.
set -eu
cd "$(dirname "$0")"
for lib in lib/libtinyasr.so lib/libtinyasr.dylib; do
    if [ -f "$lib" ]; then
        TINYASR_LIB="$PWD/$lib"
        break
    fi
done
[ -n "${TINYASR_LIB:-}" ] || { echo "run.sh: no libtinyasr library in ./lib" >&2; exit 1; }
export TINYASR_LIB
export MODEL_DIR="${MODEL_DIR:-$PWD/models}"
exec python3 tinyasr_farsi_api.py "$@"

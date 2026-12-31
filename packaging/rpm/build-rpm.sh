#!/usr/bin/env bash
# Usage: build-rpm.sh <binary> <version> <arch: x86_64|aarch64> <out-dir>
# Needs nfpm on PATH (https://nfpm.goreleaser.com).
set -euo pipefail
BIN=$(readlink -f "$1"); VERSION=$2; ARCH=$3; OUT=$4
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$OUT"
cd "$ROOT"
CFG=$(mktemp)
trap 'rm -f "$CFG"' EXIT
sed -e "s|\${BIN}|$BIN|g" -e "s|\${VERSION}|$VERSION|g" \
    -e "s|\${ARCH}|$ARCH|g" packaging/rpm/nfpm.yaml > "$CFG"
nfpm package --config "$CFG" --packager rpm \
  --target "$OUT/voxlite_${VERSION}_${ARCH}.rpm"

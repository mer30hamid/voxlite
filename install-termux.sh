#!/data/data/com.termux/files/usr/bin/bash
# tinyasr-farsi-api — Termux installer (Android, arm64)
#
# Downloads the prebuilt android-aarch64 release bundle from GitHub
# (library + models + server), verifies its SHA256 checksum, and
# creates a `tinyasr-fa` launcher. No Rust, no compiler, no build
# on the phone: only Python and ffmpeg are installed.
#
# Pin a version instead of taking the latest release with:
#   TINYASR_FARSI_VERSION=v1.0.0 bash install-termux.sh
set -euo pipefail

REPO="mer30hamid/tinyasr-farsi-api"
APP_DIR="$HOME/tinyasr-farsi-api"
VERSION="${TINYASR_FARSI_VERSION:-}"

die() {
    echo "install-termux: $*" >&2
    exit 1
}

[ -n "${PREFIX:-}" ] || die "PREFIX is not set; run this inside Termux."
command -v pkg >/dev/null 2>&1 || die "pkg not found; run this inside Termux."

arch="$(uname -m)"
[ "$arch" = "aarch64" ] || die "this installer needs an arm64 phone (uname -m says: $arch)"

echo "==> Installing packages (python, ffmpeg, curl, tar)"
pkg install -y python ffmpeg curl tar

if [ -z "$VERSION" ]; then
    echo "==> Finding the latest release"
    VERSION="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
        | sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)"
    [ -n "$VERSION" ] || die "could not find the latest release tag"
fi
echo "==> Release: $VERSION"

asset="tinyasr-farsi-api-${VERSION}-android-aarch64.tar.gz"
base="https://github.com/$REPO/releases/download/$VERSION"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "==> Downloading $asset"
curl -fsSL "$base/$asset" -o "$tmp/$asset"
curl -fsSL "$base/$asset.sha256" -o "$tmp/$asset.sha256"

echo "==> Verifying SHA256"
(cd "$tmp" && sha256sum -c "$asset.sha256") \
    || die "checksum mismatch; refusing to install"

echo "==> Installing to $APP_DIR"
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR"
tar -xzf "$tmp/$asset" -C "$APP_DIR" --strip-components=1

[ -s "$APP_DIR/lib/libtinyasr.so" ] || die "bundle has no lib/libtinyasr.so"
[ -s "$APP_DIR/models/shenava-rizeh-v1.6.tzf" ] || die "bundle has no models/shenava-rizeh-v1.6.tzf"

echo "==> Checking the library loads in Termux Python"
python3 -c "import ctypes, sys; ctypes.CDLL(sys.argv[1])" \
    "$APP_DIR/lib/libtinyasr.so" \
    || die "libtinyasr.so does not load in this Python; see the error above"

echo "==> Writing the tinyasr-fa launcher"
cat > "$PREFIX/bin/tinyasr-fa" <<EOF
#!/data/data/com.termux/files/usr/bin/bash
exec "$APP_DIR/run.sh" "\$@"
EOF
chmod +x "$PREFIX/bin/tinyasr-fa" "$APP_DIR/run.sh"

cat <<'DONE'

Done. Start the server with:

    tinyasr-fa

It listens on http://127.0.0.1:8767 (model: tinyasr-fa).
Point your Android dictation client at http://127.0.0.1:8767/v1
with model tinyasr-fa and a dummy API key such as sk-local.

Keep Termux alive while it runs: termux-wake-lock or tmux, and set
Termux battery usage to Unrestricted.
DONE

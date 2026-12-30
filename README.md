# tinyasr-farsi-api

An OpenAI-compatible Persian (Farsi) speech-to-text API server built on
[tinyasr](https://github.com/dkaraush/tinyasr), using the
[Shenava Rizeh v1.6](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6)
Persian model (`shenava-rizeh-v1.6.tzf`) — a fine-tune of the tinyasr
Persian model with much better poetry and literary Persian, on top of
the same everyday-speech accuracy. It runs locally on your CPU. No
cloud, no GPU, no API key, and the whole model is about 34 MB.

The server loads the Shenava Rizeh model once, keeps it in RAM, and
exposes one endpoint, `POST /v1/audio/transcriptions`. Any dictation
client that can talk to that endpoint can use it, and the transcript is
typed into the focused app by the client.

```
You speak (Persian)
        |
        v
+----------------------+   Audio (auto normalize)   +------------------+
|  Dictation client    | -------------------------> | tinyasr-farsi-api|
|  VocaLinux           |                            | Shenava Rizeh    |
|  OpenWhispr          | <------------------------- | CPU, ~34 MB      |
|  TapWisper, curl     |     {"text": "..."}        +------------------+
+----------------------+
        |
        v
Text is typed into the focused app (dictation clients)
```

All incoming audio is normalized with ffmpeg to 16 kHz mono before
transcription, so WAV, MP3, M4A, Opus, WebM and video files all work.
Everything runs on your own machine; audio never leaves `127.0.0.1`
unless you point a client at a LAN address yourself.

## Features

- Persian dictation in any app, through VocaLinux or any
  OpenAI-compatible client
- Tiny: the Shenava Rizeh v1.6 Persian model is ~34 MB, the VAD model
  ~2 MB; no separate model download in the container image, it is
  baked in
- Fast on CPU: in testing, a 31.7-second Persian sample transcribed in
  about 1.1 seconds (RTF ~0.034) on a modest VM, and dictation felt
  instant on a desktop
- Punctuation and correct Persian half-spaces (نیم‌فاصله) in the output
- Optional Persian+English model (`en-fa`) in the same image; switch
  with one environment variable, no rebuild
- Local only: binds to `127.0.0.1`, no account, no telemetry, no cloud
- Python standard library only — no numpy, no sherpa-onnx, no pip
  installs; inference goes through tinyasr's C API
- Hardened container: read-only filesystem, all Linux capabilities
  dropped, `no-new-privileges`

## Tested dictation clients

| Client | Platform | Status |
| --- | --- | --- |
| VocaLinux (Remote API engine) | Linux | ✅ Tested |
| OpenWhispr (BYOK mode) | Windows, macOS, Linux | Same contract, not tested yet |
| TapWisper (self-hosted endpoint) | Windows, macOS | Same contract, not tested yet |
| WM Keyboard (Transcription server) | Android | Same contract, not tested yet |
| Any other OpenAI-compatible client | - | Not tested |

If you test another client, please open an issue and say what worked or
what did not.

## Quick start (release bundle, no build)

**Most users should start here.** Every release publishes a
self-contained bundle per platform — server, prebuilt library and
models — built by GitHub Actions from a pinned tinyasr commit. You do
not need Rust and you do not build anything. You only need Python 3.11+
and ffmpeg in your PATH.

1. Download the bundle for your platform from the
   [Releases page](https://github.com/mer30hamid/tinyasr-farsi-api/releases):
   `linux-x86_64`, `linux-aarch64`, `windows-x86_64`, `macos-arm64`,
   `macos-x86_64`, or `android-aarch64` (Termux, see below). Each
   bundle has a `.sha256` checksum file next to it.
2. Extract it and start the server:

   ```bash
   tar -xzf tinyasr-farsi-api-*-linux-x86_64.tar.gz
   cd tinyasr-farsi-api-*-linux-x86_64
   ./run.sh
   ```

   On Windows, extract the `.zip` and run `run.bat`.

3. Check that it is up, then connect your dictation client as below:

   ```bash
   curl http://127.0.0.1:8767/
   ```

## Quick start (container)

You need Docker or Podman with Compose. There is no model to download
and no `.env` to write:

```bash
git clone https://github.com/mer30hamid/tinyasr-farsi-api
cd tinyasr-farsi-api
docker compose up -d --build
```

With Podman, use `podman-compose up -d --build`. Note that
`podman compose` (with a space) may delegate to an installed
`docker-compose`, which talks to the Docker socket and fails with a
permission error on a Podman-only system; `podman-compose` (with a
hyphen) is the native tool.

The first build takes a few minutes: it compiles the tinyasr library
from a pinned commit and fetches the Shenava Rizeh Persian model, the
Persian+English model and the VAD model. Later starts are instant; the
model loads in about half a second.

Check that it is up:

```bash
curl http://127.0.0.1:8767/
```

Expected response:

```json
{"status": "ok", "service": "TinyASR Farsi ASR", "model": "tinyasr-fa", "languages": ["fa"]}
```

Or send an audio file:

```bash
curl -X POST http://127.0.0.1:8767/v1/audio/transcriptions \
  -F file=@test.wav -F language=fa-IR
```

```json
{"text": "سلام، این یک آزمایش است."}
```

## Connect a client

### VocaLinux (Linux) ✅ Tested

1. Start the server (above) and leave it running.
2. Open VocaLinux **Settings** and select the **Remote API** recognition
   engine. Or start it from the terminal:

   ```bash
   vocalinux --engine remote_api
   ```

3. In the Remote API settings, enter:

   | Setting | Value |
   | --- | --- |
   | Server URL | `http://127.0.0.1:8767` |
   | Endpoint | `/v1/audio/transcriptions` |
   | Model | `tinyasr-fa` |

   The model name is only a label for VocaLinux. This server always
   transcribes with the loaded tinyasr model and ignores the `model`
   field in requests.

4. Dictate as usual: hold your VocaLinux dictation key, speak Persian,
   and release. The transcript is typed into the focused window.

### Other OpenAI-compatible clients

Point the client at base URL `http://127.0.0.1:8767/v1`, model
`tinyasr-fa`, and a blank or dummy API key such as `sk-local`. The
server does not check keys. Turn off any AI cleanup/rewording and
real-time streaming in the client: this server only does
`POST /v1/audio/transcriptions`, with no chat or realtime endpoint.

If the client runs on a different machine from the server, `127.0.0.1`
on that machine is not the server. Set `ASR_HOST=0.0.0.0` in `.env`,
open port `8767` on the server's firewall, and point the client at the
server's LAN address, for example `http://192.168.1.10:8767/v1`. Only
do this on a trusted LAN. The server has no authentication.

## Build from source

Only needed if you want to build the library yourself; the release
bundles above already contain it prebuilt for every platform.

You need Python 3.11+, ffmpeg, and a Rust toolchain. Fetch only the
VAD model, not the models for all 75 languages, and download the
Shenava Rizeh v1.6 Persian model next to it:

```bash
git clone --depth 1 --filter=blob:none --sparse https://github.com/dkaraush/tinyasr.git
cd tinyasr
git sparse-checkout set --no-cone '/src/' '/include/' '/Cargo.toml' \
  '/models/silero_vad.onnx.gz'
curl -fsSL -o models/shenava-rizeh-v1.6.tzf \
  https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6/resolve/ba40e475ebb59484ef5ffbfdd7cb030848525e34/shenava-rizeh-v1.6.tzf
cargo rustc --release --lib --features c-api --crate-type cdylib
```

Then run the server from this repository, pointing it at that build.
Replace `/path/to/tinyasr-farsi-api` below with the real path of this
repository on your machine:

```bash
TINYASR_LIB=$PWD/target/release/libtinyasr.so MODEL_DIR=$PWD/models \
  python3 /path/to/tinyasr-farsi-api/tinyasr_farsi_api.py
```

## Run on Android with Termux

> Status: the installer is prepared but not yet tested on a phone.
> Reports welcome.

1. Install Termux from F-Droid, not from Google Play. The Play Store
   build is outdated.
2. In Termux, run the installer:

   ```bash
   curl -fsSL https://raw.githubusercontent.com/mer30hamid/tinyasr-farsi-api/main/install-termux.sh | bash
   ```

   The installer downloads the prebuilt `android-aarch64` release
   bundle, verifies its SHA256 checksum, installs only Python and
   ffmpeg, and creates a `tinyasr-fa` launcher. No Rust, no compiler,
   no build on the phone, no Docker. Arm64 phones only.
3. Start the server:

   ```bash
   tinyasr-fa
   ```

   It listens on `http://127.0.0.1:8767`, the same address as on
   desktop, so an Android dictation client on the same phone points at
   `http://127.0.0.1:8767/v1` with model `tinyasr-fa`.
4. Keep Termux alive while the server runs: use `termux-wake-lock` or
   tmux, and set Termux battery usage to Unrestricted so Android does
   not stop it in the background.

## Persian + English in one model

The container image and every release bundle also contain the `en-fa`
model. It recognizes both Persian
and English, chosen per request with the `language` field, at the cost
of slightly less accurate Persian. To use it, copy `.env.example` to
`.env`, set:

```bash
ASR_MODEL_FILE=en-fa.tzf.gz
ASR_LANGUAGES=fa,en
ASR_MODEL_ID=tinyasr-fa-en
```

and restart the container. No rebuild needed. For Persian-only
dictation, the default Shenava Rizeh model is the better choice.

## Configuration

Settings come from environment variables. In the container, copy
`.env.example` to `.env` and change only what you need; with no `.env`
at all, the defaults below are used.

| Setting | Default | Meaning |
| --- | --- | --- |
| `ASR_HOST` | `127.0.0.1` | Bind address (localhost only) |
| `ASR_PORT` | `8767` | HTTP port |
| `ASR_MODEL_FILE` | `shenava-rizeh-v1.6.tzf` | Model file: `shenava-rizeh-v1.6.tzf` or `en-fa.tzf.gz` |
| `ASR_MODEL_ID` | `tinyasr-fa` | Model name clients see (a label) |
| `ASR_LANGUAGE` | `fa` | Language when a request sends none |
| `ASR_LANGUAGES` | `fa` | Languages the loaded model may serve |
| `ASR_THREADS` | `4` | tinyasr decoding threads |
| `ASR_BEAM` | `0` | Beam width; 0 = library default (4), 1 = greedy |
| `ASR_PROMPT` | *(empty)* | Context words for every request (names, technical terms) |
| `ASR_MAX_UPLOAD_MB` | `50` | Largest audio upload accepted, in MB |
| `LOG_LEVEL` | `INFO` | Server log level |

Outside the container, `TINYASR_LIB` (default
`/usr/local/lib/libtinyasr.so`) and `MODEL_DIR` (default `/models`)
point at your own library build and model folder.

## API reference

### `GET /`

Health check, also used by the Compose healthcheck.

```json
{"status": "ok", "service": "TinyASR Farsi ASR", "model": "tinyasr-fa", "languages": ["fa"]}
```

### `GET /v1/models`

OpenAI-compatible model list with the single local model.

### `POST /v1/audio/transcriptions`

Multipart form fields:

| Field | Required | Meaning |
| --- | --- | --- |
| `file` | yes | Audio or video file, any ffmpeg-decodable format |
| `language` | no | `fa`, `fa-IR`, or `en` with the `en-fa` model |
| `prompt` | no | Context words the model should prefer (names, terms) |
| `response_format` | no | `json` (default), `text`, or `verbose_json` |
| `model` | no | Ignored; the loaded model is always used |

Responses:

- `json`: `{"text": "<transcript>"}`
- `text`: the transcript as plain text
- `verbose_json`: transcript plus duration and per-word timestamps
- Failure: `400` with `{"error": "<reason>"}`, for example invalid
  audio, a missing file field, an unsupported language, or an upload
  over the size limit. Unknown paths return `404`.

## Limitations

- One language per request. With the default `fa` model, English speech
  is transcribed as Persian sounds, not English text. Use the `en-fa`
  model and send `language=en` for English.
- No streaming endpoint: the client records, then sends the whole
  clip. For dictation-length clips this is effectively instant.
- No authentication. Keep it on `127.0.0.1` or a trusted LAN.
- Proper names and rare technical terms can be misheard, as with any
  ASR model. `ASR_PROMPT` / the `prompt` field helps the model prefer
  the words you give it.

## Acknowledgements

- [Shenava Rizeh v1.6](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6)
  by Reza2kn: the default Persian model (`shenava-rizeh-v1.6.tzf`),
  GPL-3.0-or-later. A fine-tune of the tinyasr Persian model on Ganjoor
  poetry recitation and everyday speech.
- [tinyasr](https://github.com/dkaraush/tinyasr) by dkaraush: the
  recognition engine and the optional `en-fa` model, Apache-2.0. Also
  on Hugging Face as
  [TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR).
  The models were trained primarily on YODAS v3 (ESPnet, CC BY 3.0).
- [Silero VAD](https://github.com/snakers4/silero-vad), MIT, as
  distributed with tinyasr.
- See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for details.

## License

MIT for this project's own code. See [LICENSE](LICENSE). The bundled
Shenava Rizeh model is GPL-3.0-or-later and the tinyasr library and
`en-fa` model remain under their own licenses, listed above and in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

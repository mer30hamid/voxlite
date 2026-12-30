# Third-party notices

This project is a small API server around other people's work. The
container image and the Termux installer fetch and bundle the following:

## tinyasr

- Project: https://github.com/dkaraush/tinyasr
- Also on Hugging Face: https://huggingface.co/TelegramMessenger/TinyASR
- What is used: the Rust recognition library (built as `libtinyasr.so`)
  and the quantized INT4 Persian+English model `en-fa.tzf.gz`.
- License: Apache License 2.0. The full license text is in the tinyasr
  repository and is copied into the container image at
  `/usr/local/share/doc/tinyasr/LICENSE`.
- The models were trained primarily on YODAS v3 (ESPnet, CC BY 3.0).

## Shenava Rizeh v1.6

- Project: https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6
- What is used: `shenava-rizeh-v1.6.tzf`, the default Persian model,
  downloaded at a pinned revision during the container build and the
  release workflow.
- License: GPL-3.0-or-later, as stated on the model card. It is a
  fine-tune of the tinyasr Persian model (trained primarily on YODAS
  v3, CC BY 3.0) with Ganjoor poetry recitation data.

## Silero VAD

- Project: https://github.com/snakers4/silero-vad
- What is used: `silero_vad.onnx.gz`, as distributed with tinyasr.
- License: MIT.

## FFmpeg

- Project: https://ffmpeg.org
- What is used: the `ffmpeg` binary from the Debian packages in the
  container image, to decode and normalize uploaded audio.
- License: LGPL/GPL depending on build options; see the Debian package.

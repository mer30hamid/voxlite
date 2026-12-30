# Third-party notices

This project is a small API server around other people's work. The
container image and the Termux installer fetch and bundle the following:

## tinyasr

- Project: https://github.com/dkaraush/tinyasr
- Also on Hugging Face: https://huggingface.co/TelegramMessenger/TinyASR
- What is used: the Rust recognition library (built as `libtinyasr.so`)
  and the quantized INT4 models `fa.tzf.gz` and `en-fa.tzf.gz`.
- License: Apache License 2.0. The full license text is in the tinyasr
  repository and is copied into the container image at
  `/usr/local/share/doc/tinyasr/LICENSE`.
- The models were trained primarily on YODAS v3 (ESPnet, CC BY 3.0).

## Silero VAD

- Project: https://github.com/snakers4/silero-vad
- What is used: `silero_vad.onnx.gz`, as distributed with tinyasr.
- License: MIT.

## FFmpeg

- Project: https://ffmpeg.org
- What is used: the `ffmpeg` binary from the Debian packages in the
  container image, to decode and normalize uploaded audio.
- License: LGPL/GPL depending on build options; see the Debian package.

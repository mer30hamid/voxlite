# Third-party notices

## Shenava Rizeh v1.6

- Project: https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6
- What is used: `shenava-rizeh-v1.6.tzf`, the Persian model, embedded
  into the binary at build time from a pinned revision.
- License: GPL-3.0-or-later, as stated on the model card. A fine-tune
  of the tinyasr Persian model (trained primarily on YODAS v3,
  CC BY 3.0) with Ganjoor poetry recitation data.

## tinyasr

- Project: https://github.com/dkaraush/tinyasr
- What is used: the Rust recognition library, vendored as a sparse
  copy under `vendor/tinyasr/` at the commit recorded in
  `vendor/tinyasr/UPSTREAM_COMMIT.txt`.
- License: Apache License 2.0 (see `vendor/tinyasr/LICENSE`).

## tinytranslate

- Project: https://github.com/dkaraush/tinytranslate
- What is used: the Rust offline translation library, vendored as a
  sparse copy under `vendor/tinytranslate/`. Translation model packs
  are not bundled; the user downloads them from the tinytranslate
  repository when enabling translation, or installs them manually.
- License: Apache License 2.0, including the model files (see
  `vendor/tinytranslate/LICENSE`).

## Silero VAD

- Project: https://github.com/snakers4/silero-vad
- What is used: `silero_vad.onnx`, embedded into the binary.
- License: MIT.

## Rust crates

tiny_http, serde_json, hound and flate2, under their respective MIT/Apache
licenses, fetched by Cargo at build time.

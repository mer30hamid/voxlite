# tinyasr-farsi-api — self-contained image.
#
# Stage 1 builds libtinyasr.so from a pinned tinyasr commit and fetches
# only the Persian model, the Persian+English model and the VAD model
# (sparse checkout — not the models for all 75 languages).
# Stage 2 is a slim Python runtime with ffmpeg. The model is baked into
# the image (~67 MB for both models), so there is no model download and
# no volume mount to configure: `docker compose up -d --build` is enough.
#
# Both stages are glibc (Debian slim): the Rust library built in stage 1
# loads in stage 2. Do not switch stage 2 to Alpine/musl without also
# rebuilding the library against musl.

FROM rust:1-slim AS builder

ARG TINYASR_COMMIT=c2e03f26442ab2e4b9e14c3919a85eede2f86d84

RUN apt-get update \
    && apt-get install -y --no-install-recommends git ca-certificates \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /build
RUN git clone --filter=blob:none --sparse https://github.com/dkaraush/tinyasr.git \
    && cd tinyasr \
    && git checkout -q "$TINYASR_COMMIT" \
    && git sparse-checkout set --no-cone '/src/' '/include/' '/Cargo.toml' \
        '/LICENSE' '/models/fa.tzf.gz' '/models/en-fa.tzf.gz' \
        '/models/silero_vad.onnx.gz'

WORKDIR /build/tinyasr
RUN cargo rustc --release --lib --features c-api --crate-type cdylib \
    && ls -lh target/release/libtinyasr.so models/

FROM python:3.11-slim

ENV PYTHONDONTWRITEBYTECODE=1 \
    PYTHONUNBUFFERED=1 \
    TINYASR_LIB=/usr/local/lib/libtinyasr.so \
    MODEL_DIR=/models

WORKDIR /app

# ffmpeg decodes and normalizes uploaded audio to 16 kHz mono.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ffmpeg \
    && rm -rf /var/lib/apt/lists/*

COPY --from=builder /build/tinyasr/target/release/libtinyasr.so /usr/local/lib/
COPY --from=builder /build/tinyasr/models/ /models/
COPY --from=builder /build/tinyasr/LICENSE /usr/local/share/doc/tinyasr/LICENSE
COPY tinyasr_farsi_api.py .

# Fail the build, not the first request, if the library cannot load
# in this runtime (wrong libc/architecture would show up here).
RUN python3 -c "import ctypes; ctypes.CDLL('/usr/local/lib/libtinyasr.so')" \
    && ls -lh /models/

EXPOSE 8767

CMD ["python", "-u", "tinyasr_farsi_api.py"]

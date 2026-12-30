#!/usr/bin/env python3
"""OpenAI-compatible TinyASR Persian (Farsi) API server.

Any dictation client that can POST to an OpenAI-compatible transcription
endpoint can use it: VocaLinux (Remote API), OpenWhispr, TapWisper,
WM Keyboard, curl, ...

    GET  /                            health check
    GET  /v1/models                   model list
    POST /v1/audio/transcriptions     multipart: file, [language], [prompt],
                                      [response_format=json|text|verbose_json]

The model is loaded ONCE at startup and kept in RAM. Inference goes through
the tinyasr C API (libtinyasr.so from dkaraush/tinyasr).
Python standard library only: no numpy, no sherpa-onnx, no pip installs.
ffmpeg normalizes any uploaded audio to 16 kHz mono float32.

In the container image the library and the model are already in place, so
no environment variable is required. Outside the container, point
TINYASR_LIB and MODEL_DIR at your own build.

Environment:
    TINYASR_LIB     path to libtinyasr.so
                    (default: /usr/local/lib/libtinyasr.so, the container path)
    MODEL_DIR       folder with the .tzf.gz model + silero_vad.onnx.gz
                    (default: /models, the container path)
    ASR_MODEL_FILE  model file inside MODEL_DIR
                    (default: shenava-rizeh-v1.6.tzf, the Shenava Rizeh
                    v1.6 Persian model; use en-fa.tzf.gz for
                    Persian+English in one model)
    ASR_LANGUAGE    default language: fa (default) or en
    ASR_LANGUAGES   languages this model may serve, comma list
                    (default: fa; set fa,en with en-fa.tzf.gz)
    ASR_HOST        bind address (default 127.0.0.1)
    ASR_PORT        port (default 8767)
    ASR_THREADS     tinyasr threads (default 4; 1 = single thread)
    ASR_BEAM        beam width (default 0 = library default, 4;
                    1 = greedy, fastest)
    ASR_PROMPT      context words applied to every request (names and
                    technical terms the model should prefer). A per-request
                    "prompt" field overrides it.
    ASR_MAX_UPLOAD_MB  upload limit (default 50)
    LOG_LEVEL       default INFO
"""

import ctypes as C
import gzip
import json
import logging
import os
import subprocess
import threading
import time
from array import array
from email import policy
from email.parser import BytesParser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SAMPLE_RATE = 16000
MODEL_ID = os.environ.get("ASR_MODEL_ID", "tinyasr-fa")


def _int_env(name, default):
    try:
        return int(os.environ.get(name, default))
    except (TypeError, ValueError):
        return default


HOST = os.environ.get("ASR_HOST", "127.0.0.1")
PORT = _int_env("ASR_PORT", 8767)
THREADS = _int_env("ASR_THREADS", 4)
BEAM = _int_env("ASR_BEAM", 0)
MAX_UPLOAD_BYTES = _int_env("ASR_MAX_UPLOAD_MB", 50) * 1024 * 1024
DEFAULT_LANGUAGE = os.environ.get("ASR_LANGUAGE", "fa").lower()
LANGUAGES = {
    lang.strip().lower()
    for lang in os.environ.get("ASR_LANGUAGES", DEFAULT_LANGUAGE).split(",")
    if lang.strip()
}
MODEL_DIR = Path(os.environ.get("MODEL_DIR", "/models"))
MODEL_FILE = os.environ.get("ASR_MODEL_FILE", "shenava-rizeh-v1.6.tzf")
LIB_PATH = os.environ.get("TINYASR_LIB", "/usr/local/lib/libtinyasr.so")
DEFAULT_PROMPT = os.environ.get("ASR_PROMPT", "").strip() or None

logging.basicConfig(
    level=getattr(logging, os.environ.get("LOG_LEVEL", "INFO").upper(), logging.INFO),
    format="%(asctime)s %(levelname)s: %(message)s",
)


def _read_model(name):
    path = MODEL_DIR / name
    data = path.read_bytes()
    return gzip.decompress(data) if name.endswith(".gz") else data


class Recognizer:
    """One loaded tinyasr model. Not thread-safe: call under the lock."""

    def __init__(self):
        if not Path(LIB_PATH).is_file():
            raise SystemExit(
                f"tinyasr library not found: {LIB_PATH}\n"
                "In the container image it is built in. Outside the "
                "container, build it first:\n"
                "  git clone https://github.com/dkaraush/tinyasr\n"
                "  cd tinyasr && cargo rustc --release --lib "
                "--features c-api --crate-type cdylib\n"
                "  TINYASR_LIB=$PWD/target/release/libtinyasr.so "
                "MODEL_DIR=$PWD/models python3 tinyasr_farsi_api.py"
            )
        lib = C.CDLL(LIB_PATH)
        p, s, n = C.c_void_p, C.c_char_p, C.c_size_t
        signatures = [
            ("load", p, [s, n, s, n, s, n]),
            ("free", None, [p]),
            ("set_threads", None, [p, C.c_uint32]),
            ("file_new", p, [p, s, C.c_uint32, s, n]),
            ("file_push", None, [p, C.POINTER(C.c_float), n]),
            ("file_finish", None, [p]),
            ("file_next", s, [p]),
            ("file_free", None, [p]),
        ]
        for name, restype, argtypes in signatures:
            fn = getattr(lib, "tinyasr_" + name)
            fn.restype, fn.argtypes = restype, argtypes
        # Optional: context biasing for names / technical words (OpenAI
        # "prompt" field). Older builds may not export it.
        self._set_context = getattr(lib, "tinyasr_file_set_context", None)
        if self._set_context is not None:
            self._set_context.restype = None
            self._set_context.argtypes = [p, s, s, s, C.c_float]
        self.lib = lib

        logging.info("Loading %s from %s ...", MODEL_FILE, MODEL_DIR)
        started = time.perf_counter()
        asr = _read_model(MODEL_FILE)
        vad = _read_model("silero_vad.onnx.gz")
        err = C.create_string_buffer(512)
        self.models = lib.tinyasr_load(asr, len(asr), vad, len(vad), err, len(err))
        if not self.models:
            raise SystemExit(f"tinyasr_load failed: {err.value.decode(errors='replace')}")
        if THREADS > 1:
            lib.tinyasr_set_threads(self.models, THREADS)
        logging.info(
            "Model loaded in %.2fs (languages: %s, threads: %d)",
            time.perf_counter() - started,
            ",".join(sorted(LANGUAGES)),
            THREADS,
        )

    def transcribe(self, samples, language, prompt=None):
        """samples: array('f') 16 kHz mono in [-1, 1]. Returns word dicts."""
        err = C.create_string_buffer(512)
        handle = self.lib.tinyasr_file_new(
            self.models, language.encode(), BEAM, err, len(err)
        )
        if not handle:
            raise ValueError(err.value.decode(errors="replace"))
        try:
            if prompt and self._set_context is not None:
                self._set_context(handle, prompt.encode(), None, None, 0.0)
            if samples:
                buf = (C.c_float * len(samples)).from_buffer(samples)
                self.lib.tinyasr_file_push(handle, buf, len(samples))
            self.lib.tinyasr_file_finish(handle)
            words = []
            while (sentence := self.lib.tinyasr_file_next(handle)) is not None:
                words.extend(json.loads(sentence))
            return words
        finally:
            self.lib.tinyasr_file_free(handle)


recognizer = Recognizer()
recognizer_lock = threading.Lock()


def words_to_text(words):
    """Honor the join flag: join=true means no space before this word
    (Persian half-spaces and punctuation). Joining everything with
    spaces would lose this."""
    out = ""
    for word in words:
        text = word.get("text", "")
        if not text:
            continue
        if out and not word.get("join") and not out.endswith("\n"):
            out += " "
        out += text
    return out.strip()


def decode_audio(audio_bytes):
    """Any ffmpeg-decodable audio -> array('f') 16 kHz mono."""
    try:
        proc = subprocess.run(
            [
                "ffmpeg", "-v", "error", "-nostdin", "-i", "pipe:0",
                "-map", "0:a:0", "-vn", "-sn", "-dn",
                "-ac", "1", "-ar", str(SAMPLE_RATE), "-f", "f32le", "-",
            ],
            input=audio_bytes,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=120,
        )
    except FileNotFoundError:
        raise RuntimeError("FFmpeg not found. Install FFmpeg and add it to PATH.")
    except subprocess.TimeoutExpired:
        raise ValueError("Audio conversion timed out.")
    if proc.returncode != 0:
        detail = proc.stderr.decode("utf-8", errors="replace").strip()
        raise ValueError(f"Unsupported or invalid audio format: {detail[:1000]}")
    samples = array("f")
    samples.frombytes(proc.stdout[: len(proc.stdout) // 4 * 4])
    return samples


def normalize_language(value):
    lang = (value or DEFAULT_LANGUAGE).strip().lower().replace("_", "-")
    lang = lang.split("-")[0]  # fa-IR -> fa, en-US -> en
    if lang not in LANGUAGES:
        raise ValueError(
            f"Language '{value}' is not served by this model "
            f"(available: {', '.join(sorted(LANGUAGES))}). "
            "Load en-fa.tzf.gz with ASR_LANGUAGES=fa,en for both."
        )
    return lang


def transcribe(audio_bytes, language, prompt=None):
    samples = decode_audio(audio_bytes)
    duration = len(samples) / SAMPLE_RATE
    if not samples:
        return [], duration
    started = time.perf_counter()
    with recognizer_lock:
        words = recognizer.transcribe(samples, language, prompt)
    elapsed = time.perf_counter() - started
    logging.info(
        "Transcribed %.2fs audio (%s) in %.2fs (RTF %.3f): %s",
        duration, language, elapsed,
        elapsed / duration if duration else 0,
        words_to_text(words),
    )
    return words, duration


def extract_fields(content_type, body):
    headers = f"Content-Type: {content_type}\r\nMIME-Version: 1.0\r\n\r\n".encode()
    message = BytesParser(policy=policy.default).parsebytes(headers + body)
    fields = {}
    for part in message.iter_parts():
        if part.get_content_disposition() != "form-data":
            continue
        name = part.get_param("name", header="content-disposition")
        payload = part.get_payload(decode=True)
        if name == "file":
            fields["file"] = payload
        elif name and payload is not None:
            fields[name] = payload.decode("utf-8", errors="replace").strip()
    if "file" not in fields:
        raise ValueError("Multipart request does not contain a file field.")
    return fields


class Handler(BaseHTTPRequestHandler):
    def send_json(self, status, data):
        payload = json.dumps(data, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def send_text(self, status, text):
        payload = text.encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "text/plain; charset=utf-8")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        path = self.path.split("?", 1)[0]
        if path == "/":
            self.send_json(200, {
                "status": "ok",
                "service": "TinyASR Farsi ASR",
                "model": MODEL_ID,
                "languages": sorted(LANGUAGES),
            })
        elif path == "/v1/models":
            self.send_json(200, {
                "object": "list",
                "data": [{
                    "id": MODEL_ID, "object": "model",
                    "created": int(time.time()), "owned_by": "local",
                }],
            })
        elif path == f"/v1/models/{MODEL_ID}":
            self.send_json(200, {
                "id": MODEL_ID, "object": "model",
                "created": int(time.time()), "owned_by": "local",
            })
        else:
            self.send_json(404, {"error": {
                "message": "Not found",
                "type": "invalid_request_error",
                "code": "not_found",
            }})

    def do_POST(self):
        if self.path.split("?", 1)[0] != "/v1/audio/transcriptions":
            self.send_json(404, {"error": "Unknown endpoint"})
            return
        try:
            length = int(self.headers.get("Content-Length", "0"))
            if length <= 0 or length > MAX_UPLOAD_BYTES + 1024 * 1024:
                raise ValueError("Request size exceeds the allowed limit.")
            fields = extract_fields(
                self.headers.get("Content-Type", ""), self.rfile.read(length)
            )
            if len(fields["file"]) > MAX_UPLOAD_BYTES:
                raise ValueError("Audio file exceeds the upload limit.")
            language = normalize_language(fields.get("language"))
            words, duration = transcribe(
                fields["file"], language,
                fields.get("prompt") or DEFAULT_PROMPT,
            )
            text = words_to_text(words)
            response_format = fields.get("response_format", "json").lower()
            if response_format == "text":
                self.send_text(200, text)
            elif response_format == "verbose_json":
                self.send_json(200, {
                    "task": "transcribe",
                    "language": language,
                    "duration": round(duration, 2),
                    "text": text,
                    "words": [
                        {"word": w["text"], "start": w["start"], "end": w["end"]}
                        for w in words if w.get("text", "").strip()
                    ],
                })
            else:
                self.send_json(200, {"text": text})
        except Exception as exc:
            logging.exception("Transcription request failed")
            self.send_json(400, {"error": str(exc)})

    def log_message(self, fmt, *args):
        logging.info("HTTP: " + fmt, *args)


if __name__ == "__main__":
    server = ThreadingHTTPServer((HOST, PORT), Handler)
    print(f"\nTinyASR API listening on http://{HOST}:{PORT} (model {MODEL_ID})")
    print("Press Ctrl+C to stop.\n")
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        print("\nStopping server...")
        server.shutdown()

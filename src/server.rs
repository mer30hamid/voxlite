//! HTTP server: the OpenAI-compatible transcription contract.
//!
//!   GET  /                            health check
//!   GET  /v1/models                   model list (label: voxlite-fa)
//!   POST /v1/audio/transcriptions     multipart: file (WAV), optional
//!                                     language (fa / fa-IR), prompt,
//!                                     response_format json|text|verbose_json

use crate::config::Config;
use crate::log::Logger;
use crate::wav;
use serde_json::json;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

pub const MODEL_ID: &str = "voxlite-fa";

pub struct App {
    pub models: tinyasr::Models,
    pub cfg: Config,
    pub log: Logger,
    infer_lock: Mutex<()>,
}

impl App {
    pub fn new(models: tinyasr::Models, cfg: Config, log: Logger) -> App {
        App { models, cfg, log, infer_lock: Mutex::new(()) }
    }

    fn transcribe(&self, pcm: &[f32], prompt: &str) -> Result<Vec<tinyasr::Word>, String> {
        let _guard = self.infer_lock.lock().unwrap();
        let mut t = tinyasr::Transcription::new(&self.models, "fa", self.cfg.beam.max(1))?;
        if !prompt.trim().is_empty() {
            t.set_context(&[(prompt, 1.0)], 0.0);
        }
        t.push(pcm);
        t.finish();
        Ok(t.collect::<Vec<Vec<tinyasr::Word>>>().into_iter().flatten().collect())
    }
}

fn words_to_text(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for w in words {
        if !out.is_empty() && !w.join {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out.trim().to_string()
}

fn respond_json(req: Request, status: u16, value: serde_json::Value) {
    let body = value.to_string();
    let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json; charset=utf-8"[..]).unwrap();
    let _ = req.respond(Response::from_string(body).with_status_code(StatusCode(status)).with_header(header));
}

fn respond_text(req: Request, status: u16, body: String) {
    let header = Header::from_bytes(&b"Content-Type"[..], &b"text/plain; charset=utf-8"[..]).unwrap();
    let _ = req.respond(Response::from_string(body).with_status_code(StatusCode(status)).with_header(header));
}

fn error_json(req: Request, status: u16, msg: &str) {
    respond_json(req, status, json!({ "error": msg }));
}

struct Part {
    name: String,
    #[allow(dead_code)]
    filename: Option<String>,
    data: Vec<u8>,
}

/// Minimal multipart/form-data parser: enough for dictation clients.
fn parse_multipart(body: &[u8], boundary: &str) -> Result<Vec<Part>, String> {
    let delim = format!("--{boundary}").into_bytes();
    let mut parts = Vec::new();
    let mut pos = find(body, &delim).ok_or("multipart boundary not found")?;
    loop {
        pos += delim.len();
        if body[pos..].starts_with(b"--") {
            break;
        }
        if body[pos..].starts_with(b"\r\n") {
            pos += 2;
        } else if body[pos..].starts_with(b"\n") {
            pos += 1;
        }
        let header_end = find(&body[pos..], b"\r\n\r\n")
            .map(|i| (pos + i, 4))
            .or_else(|| find(&body[pos..], b"\n\n").map(|i| (pos + i, 2)))
            .ok_or("malformed multipart part")?;
        let headers = String::from_utf8_lossy(&body[pos..header_end.0]).to_string();
        let data_start = header_end.0 + header_end.1;
        let next = find(&body[data_start..], &delim).ok_or("unterminated multipart part")?;
        let mut data_end = data_start + next;
        if data_end >= 2 && &body[data_end - 2..data_end] == b"\r\n" {
            data_end -= 2;
        } else if data_end >= 1 && body[data_end - 1] == b'\n' {
            data_end -= 1;
        }
        let mut name = String::new();
        let mut filename = None;
        for line in headers.lines() {
            if line.to_ascii_lowercase().starts_with("content-disposition:") {
                for kv in line.split(';').skip(1) {
                    let kv = kv.trim();
                    if let Some(v) = kv.strip_prefix("name=") {
                        name = v.trim_matches('"').to_string();
                    } else if let Some(v) = kv.strip_prefix("filename=") {
                        filename = Some(v.trim_matches('"').to_string());
                    }
                }
            }
        }
        parts.push(Part { name, filename, data: body[data_start..data_end].to_vec() });
        pos = data_start + next;
    }
    Ok(parts)
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn handle_transcribe(app: &App, mut req: Request) {
    let started = Instant::now();
    let content_type = req
        .headers()
        .iter()
        .find(|h| h.field.as_str().to_ascii_lowercase() == "content-type")
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default();
    let boundary = content_type
        .split(';')
        .find_map(|p| p.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"').to_string());
    let Some(boundary) = boundary else {
        return error_json(req, 400, "expected multipart/form-data with a boundary");
    };
    let max_bytes = app.cfg.max_upload_mb * 1024 * 1024;
    let mut body = Vec::new();
    if req.as_reader().take((max_bytes + 1) as u64).read_to_end(&mut body).is_err() {
        return error_json(req, 400, "could not read request body");
    }
    if body.len() > max_bytes {
        return error_json(req, 413, "upload too large");
    }
    let parts = match parse_multipart(&body, &boundary) {
        Ok(p) => p,
        Err(e) => return error_json(req, 400, &e),
    };
    let field = |name: &str| {
        parts
            .iter()
            .find(|p| p.name == name)
            .map(|p| String::from_utf8_lossy(&p.data).trim().to_string())
    };
    let Some(file) = parts.iter().find(|p| p.name == "file") else {
        return error_json(req, 400, "missing 'file' field");
    };
    if let Some(lang) = field("language") {
        let l = lang.to_ascii_lowercase();
        if !(l.is_empty() || l == "fa" || l == "fa-ir" || l == "fa_ir" || l == "persian" || l == "farsi") {
            return error_json(req, 400, "this server transcribes Persian only (language=fa)");
        }
    }
    let format = field("response_format").unwrap_or_else(|| "json".into());
    let prompt = field("prompt").filter(|p| !p.is_empty()).unwrap_or_else(|| app.cfg.prompt.clone());

    let pcm = match wav::decode_wav(&file.data) {
        Ok(p) => p,
        Err(e) => return error_json(req, 400, &e),
    };
    let duration = pcm.len() as f32 / wav::TARGET_RATE as f32;
    app.log.debug(&format!("transcribe: {:.2}s audio, format={format}", duration));
    let words = match app.transcribe(&pcm, &prompt) {
        Ok(w) => w,
        Err(e) => {
            app.log.error(&format!("transcription failed: {e}"));
            return error_json(req, 500, "transcription failed");
        }
    };
    let text = words_to_text(&words);
    let elapsed = started.elapsed().as_secs_f32();
    app.log.info(&format!(
        "Transcribed {duration:.2}s audio (fa) in {elapsed:.2}s (RTF {:.3}): {}",
        if duration > 0.0 { elapsed / duration } else { 0.0 },
        text.chars().take(80).collect::<String>()
    ));
    match format.as_str() {
        "text" => respond_text(req, 200, text),
        "verbose_json" => respond_json(
            req,
            200,
            json!({
                "task": "transcribe",
                "language": "fa",
                "duration": duration,
                "text": text,
                "words": words.iter().map(|w| json!({
                    "word": w.text, "start": w.start, "end": w.end
                })).collect::<Vec<_>>(),
            }),
        ),
        _ => respond_json(req, 200, json!({ "text": text })),
    }
}

fn handle(app: &App, req: Request) {
    let url = req.url().split('?').next().unwrap_or("/").to_string();
    app.log.debug(&format!("{} {}", req.method(), url));
    match (req.method(), url.as_str()) {
        (Method::Get, "/") => respond_json(
            req,
            200,
            json!({
                "status": "ok",
                "service": "Voxlite",
                "model": MODEL_ID,
                "languages": ["fa"],
            }),
        ),
        (Method::Get, "/v1/models") => respond_json(
            req,
            200,
            json!({
                "object": "list",
                "data": [{ "id": MODEL_ID, "object": "model", "owned_by": "local" }],
            }),
        ),
        (Method::Post, "/v1/audio/transcriptions") => handle_transcribe(app, req),
        _ => error_json(req, 404, "not found"),
    }
}

/// Bind and serve forever. Returns Err with a clear message if the port is
/// taken (which is also the single-instance guard: a second copy exits).
pub fn serve(app: Arc<App>) -> Result<(), String> {
    let addr = format!("{}:{}", app.cfg.host, app.cfg.port);
    let server = Server::http(&addr).map_err(|e| {
        format!(
            "could not listen on {addr}: {e}. \
             Is voxlite already running?"
        )
    })?;
    app.log.info(&format!(
        "Voxlite listening on http://{addr} (model {MODEL_ID}, Shenava Rizeh v1.6)"
    ));
    for req in server.incoming_requests() {
        let app = Arc::clone(&app);
        std::thread::spawn(move || handle(&app, req));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_parse() {
        let body = b"--abc\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nfa\r\n--abc\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFdata\r\n--abc--\r\n";
        let parts = parse_multipart(body, "abc").unwrap();
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].name, "language");
        assert_eq!(parts[1].data, b"RIFFdata");
    }
}

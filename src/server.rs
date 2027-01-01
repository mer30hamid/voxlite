//! HTTP server: the OpenAI-compatible transcription contract.
//!
//!   GET  /                            health check
//!   GET  /v1/models                   model list (label: voxlite-fa)
//!   POST /v1/audio/transcriptions     multipart: file (WAV), optional
//!                                     language (fa / fa-IR), prompt,
//!                                     response_format json|text|verbose_json

use crate::config::{self, Config, LogLevel};
use crate::log::Logger;
use crate::wav;
use serde_json::json;
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

pub const MODEL_ID: &str = "voxlite-fa";

pub struct App {
    pub models: std::collections::HashMap<String, tinyasr::Models>,
    pub model_names: Vec<(String, String, bool)>,
    pub translators: std::collections::HashMap<String, tinytranslate::Translator>,
    pub cfg: Config,
    pub log: Logger,
    infer_lock: Mutex<()>,
    pub started: Instant,
}

impl App {
    pub fn new(models: std::collections::HashMap<String, tinyasr::Models>, model_names: Vec<(String, String, bool)>, translators: std::collections::HashMap<String, tinytranslate::Translator>, cfg: Config, log: Logger) -> App {
        App { models, model_names, translators, cfg, log, infer_lock: Mutex::new(()), started: Instant::now() }
    }

    pub fn langs(&self) -> Vec<String> {
        let mut v: Vec<String> = self.models.keys().cloned().collect();
        v.sort();
        v
    }

    fn transcribe(&self, model_lang: &str, lang: &str, pcm: &[f32], prompt: &str) -> Result<Vec<tinyasr::Word>, String> {
        let _guard = self.infer_lock.lock().unwrap();
        let models = self.models.get(model_lang).ok_or_else(|| format!("language '{lang}' is not installed"))?;
        let mut t = tinyasr::Transcription::new(models, lang, self.cfg.beam.max(1))?;
        if !prompt.trim().is_empty() {
            t.set_context(&[(prompt, 1.0)], 1.3);
        }
        t.push(pcm);
        t.finish();
        Ok(t.collect::<Vec<Vec<tinyasr::Word>>>().into_iter().flatten().collect())
    }
}

fn is_lang_code(s: &str) -> bool {
    // Common ISO codes that appear in multi-language model names;
    // region suffixes like ir/us/gb are not in this list on purpose
    // for the fa-ir case, handled by the caller checking installed models.
    matches!(s, "fa"|"en"|"ar"|"tr"|"de"|"fr"|"es"|"ru"|"it"|"pt"|"nl"|"pl"|"uk"|"hi"|"ur"|"zh"|"ja"|"ko"|"sv"|"da"|"fi"|"cs"|"el"|"he"|"id"|"vi"|"ta"|"te"|"kn"|"ml")
}

pub fn normalize_lang(raw: &str, default: &str) -> String {
    let l = raw.trim().to_ascii_lowercase().replace('_', "-");
    if l.is_empty() {
        return default.to_string();
    }
    match l.as_str() {
        "persian" | "farsi" => "fa".into(),
        "english" => "en".into(),
        // Multi-language models keep their full code (en-fa,
        // ta-te-kn-ml); a region suffix on a single language is dropped
        // (fa-ir -> fa, en-us -> en).
        _ => {
            let parts: Vec<&str> = l.split('-').collect();
            if parts.len() > 2 || (parts.len() == 2 && parts[1].len() == 2 && parts[0] != parts[1] && is_lang_code(parts[1])) {
                l.clone()
            } else {
                parts[0].to_string()
            }
        }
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
    let lang_raw = field("language").unwrap_or_default();
    let mut lang = normalize_lang(&lang_raw, &app.cfg.default_language);
    if lang.contains('-') {
        // The engine transcribes in exactly one language; a
        // multi-language code picks the default if it is among them.
        let parts: Vec<&str> = lang.split('-').collect();
        lang = if parts.contains(&app.cfg.default_language.as_str()) {
            app.cfg.default_language.clone()
        } else {
            parts[0].to_string()
        };
    }
    // A multi-language model (en-fa) serves each of its languages; the
    // engine still needs the single requested language.
    let model_lang = if app.models.contains_key(&lang) {
        lang.clone()
    } else if let Some(found) = app.models.keys().find(|k| k.split('-').any(|p| p == lang)) {
        found.clone()
    } else {
        lang.clone()
    };
    if !app.models.contains_key(&model_lang) {
        let installed: Vec<&String> = app.models.keys().collect();
        return error_json(req, 400, &format!("language '{lang}' is not installed (installed: {installed:?}). Add it in the settings page."));
    }
    let format = field("response_format").unwrap_or_else(|| "json".into());
    let prompt = field("prompt").filter(|p| !p.is_empty()).unwrap_or_else(|| app.cfg.prompt.clone());

    let pcm = match wav::decode_wav(&file.data) {
        Ok(p) => p,
        Err(e) => return error_json(req, 400, &e),
    };
    let duration = pcm.len() as f32 / wav::TARGET_RATE as f32;
    app.log.debug(&format!("transcribe: {:.2}s audio, format={format}", duration));
    let words = match app.transcribe(&model_lang, &lang, &pcm, &prompt) {
        Ok(w) => w,
        Err(e) => {
            app.log.error(&format!("transcription failed: {e}"));
            return error_json(req, 500, "transcription failed");
        }
    };
    let mut text = words_to_text(&words);
    for (wrong, right) in &app.cfg.replacements {
        text = text.replace(wrong.as_str(), right.as_str());
    }
    if let Some(tr) = app.translators.get(&model_lang) {
        text = tr.translate(&text, false);
    }
    let elapsed = started.elapsed().as_secs_f32();
    app.log.info(&format!(
        "Transcribed {duration:.2}s audio ({lang}) in {elapsed:.2}s (RTF {:.3}): {}",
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
                "language": lang,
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


fn is_loopback(req: &Request) -> bool {
    req.remote_addr().map(|a| a.ip().is_loopback()).unwrap_or(false)
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn ram_usage() -> String {
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:") {
                    if let Some(kb) = rest.split_whitespace().next().and_then(|v| v.parse::<u64>().ok()) {
                        return format!("{} MB", kb / 1024);
                    }
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let mut counters: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        counters.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) } != 0 {
            return format!("{} MB", counters.WorkingSetSize / (1024 * 1024));
        }
    }
    "-".to_string()
}

fn settings_page(cfg: &Config, notice: Option<&str>, uptime_secs: u64, langs: &[String], model_names: &[(String, String, bool)]) -> String {
    let sel = |v: &str| if cfg.log_level.as_str() == v { " selected" } else { "" };
    let notice_html = notice
        .map(|n| format!("<p class=notice id=notice data-port={}>{}</p>", cfg.port, html_escape(n)))
        .unwrap_or_default();
    let uptime = if uptime_secs < 60 {
        format!("{uptime_secs} ثانیه")
    } else if uptime_secs < 3600 {
        format!("{} دقیقه", uptime_secs / 60)
    } else {
        format!("{} ساعت و {} دقیقه", uptime_secs / 3600, (uptime_secs % 3600) / 60)
    };
    let lang_name = |code: &str| -> String {
        if code == "fa" { return "فارسی".into(); }
        LANGUAGE_CHOICES.iter().find(|(c, _)| *c == code)
            .map(|(_, n)| n.to_string()).unwrap_or_else(|| code.to_string())
    };
    let rows: String = model_names.iter().map(|(l, n, active)| {
        let status = if *active { "✅ فعال" } else { "غیرفعال" };
        let activate = if *active { String::new() } else {
            format!("<form method=\"post\" action=\"/settings/model/activate\" style=\"display:inline\"><input type=\"hidden\" name=\"language\" value=\"{l}\"><input type=\"hidden\" name=\"name\" value=\"{n}\"> <button type=\"submit\" class=\"secondary\">فعال کن</button></form>")
        };
        let delete = if n == "shenava-rizeh-v1.6" { String::new() } else {
            format!("<form method=\"post\" action=\"/settings/model/delete\" style=\"display:inline\"><input type=\"hidden\" name=\"language\" value=\"{l}\"><input type=\"hidden\" name=\"name\" value=\"{n}\"> <button type=\"submit\" class=\"secondary\">حذف</button></form>")
        };
        let src = l.split('-').next().unwrap_or(l);
        let current = cfg.translate_to.iter().find(|(a, _)| a == src).map(|(_, b)| b.as_str()).unwrap_or("");
        let mut opts = format!("<option value=\"\">{}</option>", crate::i18n::t(&cfg.ui_language, "translate_off"));
        for (code, name) in TRANSLATE_TARGETS {
            if *code == src { continue; }
            let sel = if *code == current { " selected" } else { "" };
            opts.push_str(&format!("<option value=\"{code}\"{sel}>{name}</option>"));
        }
        let translate_cell = if *active {
            format!("<select class=\"translateSel\" data-src=\"{src}\">{opts}</select>")
        } else { "-".to_string() };
        format!("<tr><td><b>{n}</b></td><td>{} ({l})</td><td>{status}</td><td>{translate_cell}</td><td>{activate} {delete}</td></tr>", lang_name(l))
    }).collect();
    let (s_col_model, s_col_lang, s_col_status, s_col_translate, s_col_actions) = (
        crate::i18n::t(&cfg.ui_language, "col_model"), crate::i18n::t(&cfg.ui_language, "col_lang"),
        crate::i18n::t(&cfg.ui_language, "col_status"), crate::i18n::t(&cfg.ui_language, "col_translate"),
        crate::i18n::t(&cfg.ui_language, "col_actions"));
    let installed_html = format!("<table class=\"models\"><thead><tr><th>{s_col_model}</th><th>{s_col_lang}</th><th>{s_col_status}</th><th>{s_col_translate}</th><th>{s_col_actions}</th></tr></thead><tbody>{rows}</tbody></table><p><small>برای هر زبان فقط یک مدل فعال است؛ مدل‌های دیگر همان زبان غیرفعال‌اند تا وقتی خودت فعالشان کنی.</small></p>");
    let mut choices_html: String = ["en-fa", "ta-te-kn-ml"].iter()
        .filter(|c| !langs.iter().any(|l| l == *c))
        .map(|c| format!("<option value=\"{c}\">"))
        .collect();
    choices_html += &LANGUAGE_CHOICES.iter()
        .filter(|(c, _)| !langs.iter().any(|l| l == c))
        .map(|(c, _n)| format!("<option value=\"{c}\">"))
        .collect::<String>();
    let chips_html: String = LANGUAGE_CHOICES.iter()
        .map(|(c, n)| format!("<button type=\"button\" class=\"chip\" data-code=\"{c}\">{n}</button>"))
        .collect();
    let test_lang_html: String = langs.iter().map(|l| {
        let sel = if *l == cfg.default_language { " selected" } else { "" };
        format!("<option value=\"{l}\"{sel}>{}</option>", lang_name(l))
    }).collect();
    let default_lang_html: String = langs.iter().map(|l| {
        let sel = if *l == cfg.default_language { " selected" } else { "" };
        format!("<option value=\"{l}\"{sel}>{}</option>", lang_name(l))
    }).collect();
    let ui_lang_html: String = crate::i18n::LANGUAGES.iter().map(|(c, n)| {
        let sel = if *c == cfg.ui_language { " selected" } else { "" };
        format!("<option value=\"{c}\"{sel}>{} {n}</option>", if *c == "en" { "🇬🇧" } else { "🇮🇷" })
    }).collect();
    format!(
        r#"<!doctype html>
<html lang="{page_lang}" dir="{page_dir}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{s_title}</title>
<style>
body{{font-family:system-ui,sans-serif;max-width:760px;margin:2rem auto;padding:0 1rem;line-height:1.9;color:#1a1a1a}}
h1{{display:flex;align-items:center;gap:.6rem}}
.dot{{width:14px;height:14px;border-radius:50%;background:#2ea86b;display:inline-block;box-shadow:0 0 0 4px #2ea86b33}}
.card{{border:1px solid #ddd;border-radius:.8rem;padding:1rem 1.2rem;margin:1rem 0}}
label{{display:block;margin-top:1rem;font-weight:600}}
input,select,textarea{{width:100%;padding:.5rem;font-size:1rem;box-sizing:border-box}}
button{{margin-top:1.4rem;padding:.6rem 1.6rem;font-size:1rem;cursor:pointer;border-radius:.5rem;border:1px solid #2ea86b;background:#2ea86b;color:#fff}}
button.secondary{{background:#fff;color:#2ea86b}}
button:disabled{{opacity:.5;cursor:wait}}
details{{border:1px solid #ddd;border-radius:.8rem;padding:.6rem 1.2rem;margin:.6rem 0}}
summary{{cursor:pointer;font-weight:700}}
.chips{{display:flex;flex-wrap:wrap;gap:.4rem;margin:.6rem 0}}
.chip{{border:1px solid #bbb;background:#fff;color:#333;border-radius:999px;padding:.25rem .9rem;cursor:pointer;font-size:.95rem;margin:0}}
.chip.on{{background:#2ea86b;border-color:#2ea86b;color:#fff}}
code{{background:#f0f0f0;padding:.1rem .4rem;border-radius:.3rem;direction:ltr;display:inline-block}}
.notice{{background:#e6f4ea;padding:.5rem 1rem;border-radius:.5rem}}
small{{color:#666;display:block;margin-top:.3rem}}
#result{{white-space:pre-wrap;background:#f6f6f6;border-radius:.5rem;padding:.8rem;min-height:2.5rem}}
.langbar{{display:flex;align-items:center;gap:.8rem;margin:.5rem 0 1rem}}
.langbar label{{margin:0;white-space:nowrap}}
.langbar select{{width:auto}}
table.models{{width:100%;border-collapse:collapse;font-size:.95rem}}
table.models th,table.models td{{border-bottom:1px solid #e3e3e3;padding:.45rem .4rem;text-align:start;vertical-align:middle}}
table.models button{{margin:0;padding:.25rem .8rem;font-size:.9rem}}
.tabs{{display:flex;gap:.4rem;margin:1rem 0 0;border-bottom:2px solid #e3e3e3}}
.tab{{background:none;border:none;color:#555;margin:0;padding:.6rem 1.1rem;font-size:1rem;cursor:pointer;border-radius:.5rem .5rem 0 0}}
.tab.on{{color:#1a7a4a;font-weight:700;box-shadow:inset 0 -3px #2ea86b}}
.rec{{background:#d33!important;border-color:#d33!important}}
</style></head><body>
<h1><img src="data:image/png;base64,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" alt="" width="40" height="40" style="border-radius:9px"> Voxlite <small>v{version}</small> <button type="button" id="updateBtn" class="secondary" style="font-size:.85rem;padding:.3rem .9rem">{s_check_update}</button> <span id="updateResult"></span></h1>
<form method="post" action="/settings" class="langbar">
<label>🌐 زبان رابط کاربری (Select language)</label>
<select name="ui_language" onchange="this.form.submit()">{ui_lang_html}</select>
</form>
<div class="card">
<b>{s_server_ok}</b><br>
{s_model_line} {port} {s_uptime} {uptime} · {s_ram} {ram}
</div>
{notice_html}
<nav class="tabs">
<button type="button" data-tab="settings" class="tab on">⚙️ {s_tab_settings}</button>
<button type="button" data-tab="test" class="tab">🎙 {s_tab_test}</button>
<button type="button" data-tab="help" class="tab">📖 {s_tab_help}</button>
<button type="button" data-tab="about" class="tab">ℹ️ {s_tab_about}</button>
</nav>
<section id="tab-settings" class="panel">
<div class="card">
<h2>{s_langs_title}</h2>
<p>{s_installed}</p>
{installed_html}
<form method="post" action="/settings/model/add" enctype="multipart/form-data">
<label>{s_add_model}</label>
<p><small>{s_add_desc} <a href="https://github.com/dkaraush/tinyasr">{s_add_desc2}</a> {s_add_desc3}</small></p>
<label>{s_lang_code}</label>
<input name="language" id="langValue" placeholder="{s_lang_code_ph}" required>
<small>{s_lang_code_help}</small>
<div class="chips" id="langChips">{chips_html}</div>
<input type="file" name="file" accept=".tzf,.gz" required>
<button type="submit">{s_install_model}</button>
</form>
</div>
<form method="post" action="/settings">
<label>{s_host}</label>
<input name="host" value="{host}">
<small>{s_host_help}</small>
<label>{s_port}</label>
<input name="port" type="number" min="1" max="65535" value="{port}">
<label>{s_log_level}</label>
<select name="log_level">
<option value="info"{sel_info}>{s_log_info}</option>
<option value="debug"{sel_debug}>{s_log_debug}</option>
<option value="off"{sel_off}>{s_log_off}</option>
</select>
<label>{s_threads}</label>
<input name="threads" type="number" min="1" max="64" value="{threads}">
<label>{s_beam}</label>
<input name="beam" type="number" min="1" max="16" value="{beam}">
<label>{s_prompt}</label>
<input name="prompt" value="{prompt}">
<small>{s_prompt_help}</small>
<label>{s_replacements}</label>
<textarea name="replacements" rows="3" placeholder="زاکر = ذاکر">{replacements}</textarea>
<small>{s_replacements_help}</small>
<label>{s_default_lang}</label>
<select name="default_language">{default_lang_html}</select>
<small>{s_default_lang_help}</small>
<button type="submit">{s_save}</button>
</form>
<p><small>{s_save_note}</small></p>

</section>
<section id="tab-test" class="panel" hidden>
<div class="card">
<h2>{s_test_title}</h2>
<p>{s_test_desc}</p>
<label>{s_test_lang}</label>
<select id="testLang">{test_lang_html}</select>
<button id="recBtn" type="button">{s_rec_start}</button>
<p id="status"><small>{s_ready}</small></p>
<div id="result"></div>
</div>
</section>
<section id="tab-help" class="panel" hidden>
{help_html}
</section>
<section id="tab-about" class="panel" hidden>
<div class="card">
<h2>Voxlite v{version}</h2>
<p>{s_about_desc}</p>
<p><b>{s_about_links}</b></p>
<ul>
<li><a href="https://github.com/mer30hamid/voxlite">Voxlite on GitHub</a></li>
<li><a href="https://github.com/dkaraush/tinyasr">tinyasr</a> — {s_about_asr} (<a href="https://huggingface.co/TelegramMessenger/TinyASR/tree/main/models">{s_about_models}</a>)</li>
<li><a href="https://github.com/dkaraush/tinytranslate">tinytranslate</a> — {s_about_translate} (<a href="https://github.com/dkaraush/tinytranslate/tree/main/models">{s_about_models}</a>)</li>
<li><a href="https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6">Shenava Rizeh 1.6</a> — {s_about_shenava}</li>
</ul>
<p><b>{s_about_license}</b></p>
<p>{s_about_license_text}</p>
</div>
</section>
<script>
document.querySelectorAll('.tab').forEach(b=>b.onclick=()=>{{
  document.querySelectorAll('.tab').forEach(x=>x.classList.toggle('on',x===b));
  document.querySelectorAll('.panel').forEach(p=>p.hidden=p.id!=='tab-'+b.dataset.tab);
  localStorage.setItem('voxlite-tab',b.dataset.tab);
}});
const savedTab=localStorage.getItem('voxlite-tab');
if(savedTab){{const b=document.querySelector('.tab[data-tab="'+savedTab+'"]');if(b)b.click();}}
document.querySelectorAll('.translateSel').forEach(sel=>sel.onchange=async()=>{{
  const src=sel.dataset.src, dst=sel.value;
  const installed = await (await fetch('/settings/translate/installed?src='+src+'&dst='+dst)).text();
  if(dst && installed!=='yes'){{
    if(!confirm('{s_translate_confirm}'.replace('{{dst}}', sel.options[sel.selectedIndex].text))) {{ location.reload(); return; }}
  }}
  sel.disabled = true;
  const note = document.createElement('span');
  note.textContent = ' ⏳ {s_translate_downloading}';
  sel.after(note);
  const r = await fetch('/settings/translate/set', {{method:'POST', headers:{{'Content-Type':'application/x-www-form-urlencoded'}}, body:'src='+src+'&dst='+dst}});
  alert(await r.text());
  location.reload();
}});
document.getElementById('updateBtn').onclick=async()=>{{
  const el=document.getElementById('updateResult');
  el.textContent='⏳';
  try{{
    const r=await fetch('https://api.github.com/repos/mer30hamid/voxlite/releases/latest');
    const j=await r.json();
    const latest=(j.tag_name||'').replace(/^v/,'');
    const cur='{version}';
    const newer=latest.split('.').map(Number).join(',')>cur.split('.').map(Number).join(',');
    el.innerHTML = newer
      ? '<a href="'+j.html_url+'" target="_blank">{s_update_available} v'+latest+'</a>'
      : '{s_update_latest}';
  }}catch(e){{ el.textContent='{s_update_failed}'; }}
}};
const noticeEl=document.getElementById('notice');
if(noticeEl&&noticeEl.textContent.includes('{s_restarting}')){{
  const target='http://127.0.0.1:'+noticeEl.dataset.port;
  // Wait for the old server to go down first, then for the new one,
  // so we never navigate into the restart gap and hit an error page.
  let wentDown=false;const started=Date.now();
  const poll=setInterval(async()=>{{
    try{{
      await fetch(target+'/',{{mode:'no-cors',cache:'no-store'}});
      if(wentDown||Date.now()-started>4000){{clearInterval(poll);location.href=target+'/settings';}}
    }}catch(e){{wentDown=true;}}
  }},500);
}}
const chipsBox=document.getElementById('langChips');
if(chipsBox){{
  const input=document.getElementById('langValue');
  const codes=()=>input.value.split('-').map(s=>s.trim().toLowerCase()).filter(Boolean);
  const syncChips=()=>{{
    const cur=codes();
    chipsBox.querySelectorAll('.chip').forEach(el=>el.classList.toggle('on',cur.includes(el.dataset.code)));
  }};
  chipsBox.querySelectorAll('.chip').forEach(el=>el.onclick=()=>{{
    let cur=codes();
    if(cur.includes(el.dataset.code))cur=cur.filter(c=>c!==el.dataset.code);
    else cur.push(el.dataset.code);
    input.value=cur.join('-');
    syncChips();
  }});
  input.oninput=syncChips;
}}
const btn=document.getElementById('recBtn'),st=document.getElementById('status'),res=document.getElementById('result');
let recorder=null,chunks=[];
function wavBlob(buffer){{
  const rate=16000,src=buffer.getChannelData(0),ratio=buffer.sampleRate/rate;
  const len=Math.floor(src.length/ratio),pcm=new Int16Array(len);
  for(let i=0;i<len;i++){{const v=Math.max(-1,Math.min(1,src[Math.floor(i*ratio)]));pcm[i]=v<0?v*32768:v*32767;}}
  const buf=new ArrayBuffer(44+pcm.length*2),v=new DataView(buf);
  const wstr=(o,s)=>{{for(let i=0;i<s.length;i++)v.setUint8(o+i,s.charCodeAt(i));}};
  wstr(0,'RIFF');v.setUint32(4,36+pcm.length*2,true);wstr(8,'WAVEfmt ');
  v.setUint32(16,16,true);v.setUint16(20,1,true);v.setUint16(22,1,true);
  v.setUint32(24,rate,true);v.setUint32(28,rate*2,true);v.setUint16(32,2,true);v.setUint16(34,16,true);
  wstr(36,'data');v.setUint32(40,pcm.length*2,true);
  pcm.forEach((s,i)=>v.setInt16(44+i*2,s,true));
  return new Blob([buf],{{type:'audio/wav'}});
}}
btn.onclick=async()=>{{
  if(recorder&&recorder.state==='recording'){{recorder.stop();return;}}
  try{{
    const stream=await navigator.mediaDevices.getUserMedia({{audio:true}});
    chunks=[];recorder=new MediaRecorder(stream);
    recorder.ondataavailable=e=>chunks.push(e.data);
    recorder.onstop=async()=>{{
      stream.getTracks().forEach(t=>t.stop());
      btn.textContent='{s_rec_start}';btn.classList.remove('rec');btn.disabled=true;
      st.textContent='{s_transcribing}';
      try{{
        const raw=await new Blob(chunks).arrayBuffer();
        const ctx=new (window.AudioContext||window.webkitAudioContext)();
        const audio=await ctx.decodeAudioData(raw);
        const form=new FormData();
        form.append('file',wavBlob(audio),'test.wav');
        form.append('language',document.getElementById('testLang').value);
        const r=await fetch('/v1/audio/transcriptions',{{method:'POST',body:form}});
        const j=await r.json();
        res.textContent=j.text||JSON.stringify(j);
        st.textContent='{s_done}';
      }}catch(e){{st.textContent='{s_error}'+e.message;}}
      btn.disabled=false;
    }};
    recorder.start();
    btn.textContent='{s_rec_stop}';btn.classList.add('rec');
    st.textContent='{s_listening}';
  }}catch(e){{st.textContent='{s_mic_denied}'+e.message;}}
}};
</script>
</body></html>"#,
        host = html_escape(&cfg.host),
        port = cfg.port,
        uptime = uptime,
        ram = ram_usage(),
        sel_info = sel("info"),
        sel_debug = sel("debug"),
        sel_off = sel("off"),
        threads = cfg.threads,
        beam = cfg.beam,
        prompt = html_escape(&cfg.prompt),
        replacements = html_escape(&cfg.replacements.iter().map(|(a, b)| format!("{a} = {b}")).collect::<Vec<_>>().join("\n")),
        installed_html = installed_html,
        chips_html = chips_html,
        test_lang_html = test_lang_html,
        default_lang_html = default_lang_html,
        s_title = crate::i18n::t(&cfg.ui_language, "title"),
        s_server_ok = crate::i18n::t(&cfg.ui_language, "server_ok"),
        s_model_line = crate::i18n::t(&cfg.ui_language, "model_line"),
        s_uptime = crate::i18n::t(&cfg.ui_language, "uptime"),
        s_ram = crate::i18n::t(&cfg.ui_language, "ram"),
        s_test_title = crate::i18n::t(&cfg.ui_language, "test_title"),
        s_test_desc = crate::i18n::t(&cfg.ui_language, "test_desc"),
        s_test_lang = crate::i18n::t(&cfg.ui_language, "test_lang"),
        s_rec_start = crate::i18n::t(&cfg.ui_language, "rec_start"),
        s_ready = crate::i18n::t(&cfg.ui_language, "ready"),
        s_langs_title = crate::i18n::t(&cfg.ui_language, "langs_title"),
        s_installed = crate::i18n::t(&cfg.ui_language, "installed"),
        s_add_model = crate::i18n::t(&cfg.ui_language, "add_model"),
        s_add_desc = crate::i18n::t(&cfg.ui_language, "add_desc"),
        s_add_desc2 = crate::i18n::t(&cfg.ui_language, "add_desc2"),
        s_add_desc3 = crate::i18n::t(&cfg.ui_language, "add_desc3"),
        s_lang_code = crate::i18n::t(&cfg.ui_language, "lang_code"),
        s_lang_code_ph = crate::i18n::t(&cfg.ui_language, "lang_code_ph"),
        s_lang_code_help = crate::i18n::t(&cfg.ui_language, "lang_code_help"),
        s_install_model = crate::i18n::t(&cfg.ui_language, "install_model"),
        s_host = crate::i18n::t(&cfg.ui_language, "host"),
        s_host_help = crate::i18n::t(&cfg.ui_language, "host_help"),
        s_port = crate::i18n::t(&cfg.ui_language, "port"),
        s_log_level = crate::i18n::t(&cfg.ui_language, "log_level"),
        s_log_info = crate::i18n::t(&cfg.ui_language, "log_info"),
        s_log_debug = crate::i18n::t(&cfg.ui_language, "log_debug"),
        s_log_off = crate::i18n::t(&cfg.ui_language, "log_off"),
        s_threads = crate::i18n::t(&cfg.ui_language, "threads"),
        s_beam = crate::i18n::t(&cfg.ui_language, "beam"),
        s_prompt = crate::i18n::t(&cfg.ui_language, "prompt"),
        s_prompt_help = crate::i18n::t(&cfg.ui_language, "prompt_help"),
        s_default_lang = crate::i18n::t(&cfg.ui_language, "default_lang"),
        s_default_lang_help = crate::i18n::t(&cfg.ui_language, "default_lang_help"),
        s_replacements = crate::i18n::t(&cfg.ui_language, "replacements"),
        s_replacements_help = crate::i18n::t(&cfg.ui_language, "replacements_help"),
        s_tab_settings = crate::i18n::t(&cfg.ui_language, "tab_settings"),
        s_tab_test = crate::i18n::t(&cfg.ui_language, "tab_test"),
        s_tab_help = crate::i18n::t(&cfg.ui_language, "tab_help"),
        s_translate_confirm = crate::i18n::t(&cfg.ui_language, "translate_confirm"),
        s_translate_downloading = crate::i18n::t(&cfg.ui_language, "translate_downloading"),
        s_tab_about = crate::i18n::t(&cfg.ui_language, "tab_about"),
        s_about_desc = crate::i18n::t(&cfg.ui_language, "about_desc"),
        s_about_links = crate::i18n::t(&cfg.ui_language, "about_links"),
        s_about_asr = crate::i18n::t(&cfg.ui_language, "about_asr"),
        s_about_translate = crate::i18n::t(&cfg.ui_language, "about_translate"),
        s_about_models = crate::i18n::t(&cfg.ui_language, "about_models"),
        s_about_shenava = crate::i18n::t(&cfg.ui_language, "about_shenava"),
        s_about_license = crate::i18n::t(&cfg.ui_language, "about_license"),
        s_about_license_text = crate::i18n::t(&cfg.ui_language, "about_license_text"),
        s_check_update = crate::i18n::t(&cfg.ui_language, "check_update"),
        s_update_available = crate::i18n::t(&cfg.ui_language, "update_available"),
        s_update_latest = crate::i18n::t(&cfg.ui_language, "update_latest"),
        s_update_failed = crate::i18n::t(&cfg.ui_language, "update_failed"),
        s_save = crate::i18n::t(&cfg.ui_language, "save"),
        s_save_note = crate::i18n::t(&cfg.ui_language, "save_note"),
        s_transcribing = crate::i18n::t(&cfg.ui_language, "transcribing"),
        s_done = crate::i18n::t(&cfg.ui_language, "done"),
        s_error = crate::i18n::t(&cfg.ui_language, "error"),
        s_rec_stop = crate::i18n::t(&cfg.ui_language, "rec_stop"),
        s_listening = crate::i18n::t(&cfg.ui_language, "listening"),
        s_mic_denied = crate::i18n::t(&cfg.ui_language, "mic_denied"),
        s_restarting = crate::i18n::t(&cfg.ui_language, "restarting"),
        ui_lang_html = ui_lang_html,
        help_html = crate::i18n::t(&cfg.ui_language, "help_html").replace("{port}", &cfg.port.to_string()),
        version = env!("CARGO_PKG_VERSION"),
        page_lang = cfg.ui_language,
        page_dir = if cfg.ui_language=="en" {"ltr"} else {"rtl"},
    )
}

fn respond_html(req: Request, status: u16, body: String) {
    let header = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
    let _ = req.respond(Response::from_string(body).with_status_code(StatusCode(status)).with_header(header));
}

fn handle_settings(app: &App, req: Request, notice: Option<&str>) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let mut owned: Option<String> = None;
    if notice.is_none() {
        if let Some(dir) = app.cfg.config_path.as_ref().and_then(|p| p.parent()) {
            let marker = dir.join(".fallback-notice");
            if marker.exists() {
                let _ = std::fs::remove_file(&marker);
                owned = Some("تنظیمات قبلی جواب نداد و سرور بالا نیامد؛ خودم برگشتم به تنظیمات سالم قبلی.".into());
            }
        }
    }
    respond_html(req, 200, settings_page(&app.cfg, notice.or(owned.as_deref()), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
}

fn url_decode(s: &str) -> String {
    let bytes = s.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or(""), 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Restart so saved settings apply, without the user doing anything.
/// Under systemd, exiting with a failure code makes the unit restart us
/// (Restart=on-failure) with the new config. Elsewhere (Windows, manual
/// runs) we spawn our replacement first, then exit; the new copy retries
/// the port bind while we release it.
fn restart_self(app: &App) {
    app.log.info("Restarting to apply saved settings");
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(400));
        if std::env::var_os("INVOCATION_ID").is_some() {
            std::process::exit(1);
        }
        if let Ok(exe) = std::env::current_exe() {
            let args: Vec<String> = std::env::args().skip(1).collect();
            let mut cmd = std::process::Command::new(exe);
            cmd.args(&args);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let _ = cmd.spawn();
        }
        std::process::exit(0);
    });
}

fn handle_settings_save(app: &App, mut req: Request) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let mut body = String::new();
    if req.as_reader().take(64 * 1024).read_to_string(&mut body).is_err() {
        return error_json(req, 400, "could not read the form");
    }
    let mut cfg = app.cfg.clone();
    for pair in body.split('&') {
        let Some((k, v)) = pair.split_once('=') else { continue };
        let v = url_decode(v);
        match k {
            "host" if !v.trim().is_empty() => cfg.host = v.trim().to_string(),
            "port" => match v.parse::<u16>() {
                Ok(p) if p > 0 => cfg.port = p,
                _ => return handle_settings(app, req, Some("{s_port} نامعتبر است.")),
            },
            "log_level" => {
                if let Some(l) = LogLevel::parse(&v) {
                    cfg.log_level = l;
                }
            }
            "threads" => {
                if let Ok(n) = v.parse::<usize>() {
                    cfg.threads = n.clamp(1, 64);
                }
            }
            "beam" => {
                if let Ok(n) = v.parse::<usize>() {
                    cfg.beam = n.clamp(1, 16);
                }
            }
            "prompt" => cfg.prompt = v,
            "default_language" => cfg.default_language = normalize_lang(&v, "fa"),
            "replacements" => cfg.replacements = config::parse_replacements(&v),
            "ui_language" => {
                if crate::i18n::LANGUAGES.iter().any(|(c, _)| *c == v) {
                    cfg.ui_language = v.clone();
                }
            }
            _ => {}
        }
    }
    // Layer 1: if host/port changed, prove the new address is free
    // before saving, so the user can never lock themselves out.
    if cfg.host != app.cfg.host || cfg.port != app.cfg.port {
        let addr = format!("{}:{}", cfg.host, cfg.port);
        if std::net::TcpListener::bind(&addr).is_err() {
            return respond_html(req, 200, settings_page(&cfg, Some(&format!("آدرس {addr} اشغال است یا معتبر نیست. یک پورت دیگر انتخاب کنید؛ چیزی ذخیره نشد.")), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
        }
    }
    // Layer 2: keep the last working config for automatic fallback.
    config::save_backup(&app.cfg);
    match config::save(&cfg) {
        Ok(path) => {
            app.log.info(&format!("Settings saved to {}", path.display()));
            respond_html(req, 200, settings_page(&cfg, Some("ذخیره شد، دارم خودم را راه‌اندازی مجدد می‌کنم…"), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
            restart_self(app);
        }
        Err(e) => respond_html(req, 500, settings_page(&cfg, Some(&format!("خطا در ذخیره: {e}")), app.started.elapsed().as_secs(), &app.langs(), &app.model_names)),
    }
}


const TRANSLATE_TARGETS: &[(&str, &str)] = &[
    ("en", "English"), ("ar", "العربية"), ("tr", "Türkçe"), ("de", "Deutsch"),
    ("fr", "Français"), ("es", "Español"), ("ru", "Русский"), ("it", "Italiano"),
    ("pt", "Português"), ("nl", "Nederlands"), ("fa", "فارسی"),
];

const LANGUAGE_CHOICES: &[(&str, &str)] = &[
    ("fa", "فارسی"), ("en", "انگلیسی (English)"), ("ar", "عربی (العربية)"), ("tr", "ترکی (Türkçe)"),
    ("de", "آلمانی (Deutsch)"), ("fr", "فرانسوی (Français)"), ("es", "اسپانیایی (Español)"),
    ("ru", "روسی (Русский)"), ("it", "ایتالیایی (Italiano)"), ("pt", "پرتغالی (Português)"),
    ("nl", "هلندی (Nederlands)"), ("pl", "لهستانی (Polski)"), ("uk", "اوکراینی (Українська)"),
    ("hi", "هندی (हिन्दी)"), ("ur", "اردو"), ("zh", "چینی (中文)"), ("ja", "ژاپنی (日本語)"),
    ("ko", "کره‌ای (한국어)"), ("sv", "سوئدی (Svenska)"), ("da", "دانمارکی (Dansk)"),
    ("fi", "فنلاندی (Suomi)"), ("cs", "چکی (Čeština)"), ("el", "یونانی (Ελληνικά)"),
    ("he", "عبری (עברית)"), ("id", "اندونزیایی (Indonesia)"), ("vi", "ویتنامی (Tiếng Việt)"),
];

fn handle_model_add(app: &App, mut req: Request) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let content_type = req.headers().iter()
        .find(|h| h.field.as_str().to_ascii_lowercase() == "content-type")
        .map(|h| h.value.as_str().to_string()).unwrap_or_default();
    let boundary = content_type.split(';')
        .find_map(|p| p.trim().strip_prefix("boundary="))
        .map(|b| b.trim_matches('"').to_string());
    let Some(boundary) = boundary else {
        return error_json(req, 400, "expected multipart/form-data");
    };
    let mut body = Vec::new();
    if req.as_reader().take(200 * 1024 * 1024).read_to_end(&mut body).is_err() {
        return error_json(req, 400, "could not read upload");
    }
    let parts = match parse_multipart(&body, &boundary) {
        Ok(p) => p,
        Err(e) => return error_json(req, 400, &e),
    };
    let field = |name: &str| parts.iter().find(|p| p.name == name)
        .map(|p| String::from_utf8_lossy(&p.data).trim().to_string());
    let lang = normalize_lang(&field("language").unwrap_or_default(), "");
    let valid_code = !lang.is_empty() && lang.len() <= 20
        && lang.split('-').all(|p| (2..=3).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphabetic()));
    if !valid_code {
        return handle_settings(app, req, Some("زبان مدل را انتخاب کنید."));
    }
    let Some(file) = parts.iter().find(|p| p.name == "file" && !p.data.is_empty()) else {
        return handle_settings(app, req, Some("فایل مدل را انتخاب کنید."));
    };
    // Accept raw .tzf or gzipped .tzf.gz (as upstream ships them).
    let bytes: Vec<u8> = if file.data.starts_with(&[0x1f, 0x8b]) {
        use std::io::Read as _;
        let mut out = Vec::new();
        match flate2::read::GzDecoder::new(&file.data[..]).read_to_end(&mut out) {
            Ok(_) => out,
            Err(_) => return handle_settings(app, req, Some("فایل مدل خوانا نیست (gzip خراب است).")),
        }
    } else {
        file.data.clone()
    };
    // Validate before installing: it must load as a tinyasr model.
    if let Err(e) = tinyasr::Models::load(tinyasr::Files { asr: &bytes, vad: crate::VAD }) {
        app.log.error(&format!("rejected uploaded model for {lang}: {e}"));
        return handle_settings(app, req, Some("این فایل مدل معتبر tinyasr نیست؛ چیزی نصب نشد."));
    }
    let Some(dir) = config::models_dir() else {
        return handle_settings(app, req, Some("پوشه‌ی مدل‌ها پیدا نشد."));
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return handle_settings(app, req, Some("ساختن پوشه‌ی مدل‌ها ممکن نشد."));
    }
    let raw_name = file.filename.clone().unwrap_or_else(|| format!("{lang}.tzf"));
    let stem = raw_name.rsplit(['/', '\\']).next().unwrap_or(&raw_name)
        .trim_end_matches(".gz").trim_end_matches(".tzf");
    let name: String = stem.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { '-' }).collect();
    let name = if name.is_empty() { lang.clone() } else { name };
    let dest = dir.join(format!("{lang}__{name}.tzf"));
    if std::fs::write(&dest, &bytes).is_err() {
        return handle_settings(app, req, Some("نوشتن فایل مدل ممکن نشد."));
    }
    app.log.info(&format!("Installed language model {lang} ({name}, {} bytes)", bytes.len()));
    let mut new_cfg = app.cfg.clone();
    new_cfg.active_models.retain(|(l, _)| l != &lang);
    new_cfg.active_models.push((lang.clone(), name.clone()));
    let _ = config::save(&new_cfg);
    respond_html(req, 200, settings_page(&app.cfg, Some(&format!("مدل زبان «{lang}» نصب شد، دارم خودم را راه‌اندازی مجدد می‌کنم…")), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
    restart_self(app);
}

fn translate_packs_present(src: &str, dst: &str) -> bool {
    if dst.is_empty() { return true; }
    let Some(dir) = config::translate_dir() else { return false };
    ["core".to_string(), src.to_string(), format!("{src}_in"), dst.to_string(), format!("{dst}_out")]
        .iter().all(|n| dir.join(format!("{n}.ttpack")).exists())
}

fn handle_translate_installed(app: &App, req: Request) {
    let _ = app;
    let url = req.url().to_string();
    let get = |k: &str| url.split(['?', '&']).find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap_or("").to_string();
    let yes = translate_packs_present(&get("src"), &get("dst"));
    let _ = req.respond(Response::from_string(if yes { "yes" } else { "no" }));
}

fn handle_translate_set(app: &App, mut req: Request) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let mut body = String::new();
    let _ = req.as_reader().take(4096).read_to_string(&mut body);
    let get = |k: &str| body.split('&').find_map(|p| p.strip_prefix(&format!("{k}=")))
        .map(|v| url_decode(v)).unwrap_or_default();
    let (src, dst) = (get("src"), get("dst"));
    let fa = app.cfg.ui_language == "fa";
    if !dst.is_empty() && !translate_packs_present(&src, &dst) {
        // User explicitly confirmed the download in the settings page.
        let Some(dir) = config::translate_dir() else {
            let _ = req.respond(Response::from_string("error"));
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        for name in ["core".to_string(), src.clone(), format!("{src}_in"), dst.clone(), format!("{dst}_out")] {
            let dest = dir.join(format!("{name}.ttpack"));
            if dest.exists() { continue; }
            let url = format!("https://raw.githubusercontent.com/dkaraush/tinytranslate/main/models/{name}.ttpack.gz");
            app.log.info(&format!("Downloading translation pack {name}"));
            let out = std::process::Command::new("curl").args(["-sL", &url]).output();
            let bytes = match out { Ok(o) if o.status.success() && o.stdout.len() > 1000 => o.stdout,
                _ => { let _ = req.respond(Response::from_string(
                    if fa { "دانلود مدل ترجمه ناموفق بود؛ اتصال اینترنت را بررسی کن." }
                    else { "Downloading the translation model failed; check your internet connection." }));
                    return; } };
            use std::io::Read as _;
            let mut raw = Vec::new();
            if flate2::read::GzDecoder::new(&bytes[..]).read_to_end(&mut raw).is_err() {
                let _ = req.respond(Response::from_string("error"));
                return;
            }
            let _ = std::fs::write(&dest, raw);
        }
    }
    let mut cfg = app.cfg.clone();
    cfg.translate_to.retain(|(a, _)| a != &src);
    if !dst.is_empty() { cfg.translate_to.push((src.clone(), dst.clone())); }
    let _ = config::save(&cfg);
    app.log.info(&format!("Translation for {src}: {}", if dst.is_empty() { "off" } else { &dst }));
    let msg = if dst.is_empty() {
        if fa { "ترجمه خاموش شد." } else { "Translation turned off." }
    } else if fa { "مدل ترجمه نصب شد؛ از این به بعد دیکته به زبان مقصد ترجمه می‌شود." }
    else { "Translation model installed; dictation will now be translated." };
    let _ = req.respond(Response::from_string(msg));
    restart_self(app);
}

fn handle_model_activate(app: &App, mut req: Request) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let mut body = String::new();
    let _ = req.as_reader().take(4096).read_to_string(&mut body);
    let get = |k: &str| body.split('&').find_map(|p| p.strip_prefix(&format!("{k}=")))
        .map(|v| url_decode(v)).unwrap_or_default();
    let (lang, name) = (get("language"), get("name"));
    let mut cfg = app.cfg.clone();
    cfg.active_models.retain(|(l, _)| l != &lang);
    cfg.active_models.push((lang.clone(), name.clone()));
    let _ = config::save(&cfg);
    app.log.info(&format!("Active model for {lang}: {name}"));
    respond_html(req, 200, settings_page(&cfg, Some("مدل فعال عوض شد، دارم خودم را راه‌اندازی مجدد می‌کنم…"), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
    restart_self(app);
}

fn handle_model_delete(app: &App, mut req: Request) {
    if !is_loopback(&req) {
        return error_json(req, 403, "settings are only available from this computer");
    }
    let mut body = String::new();
    let _ = req.as_reader().take(4096).read_to_string(&mut body);
    let lang = body.split('&').find_map(|p| p.strip_prefix("language="))
        .map(|v| normalize_lang(&url_decode(v), "")).unwrap_or_default();
    if lang.is_empty() {
        return handle_settings(app, req, Some("زبان مدل مشخص نیست."));
    }
    let name = body.split('&').find_map(|p| p.strip_prefix("name="))
        .map(|v| url_decode(v)).unwrap_or_default();
    if let Some(dir) = config::models_dir() {
        let _ = std::fs::remove_file(dir.join(format!("{lang}__{name}.tzf")));
        let _ = std::fs::remove_file(dir.join(format!("{lang}.tzf")));
    }
    app.log.info(&format!("Removed language model {lang}"));
    respond_html(req, 200, settings_page(&app.cfg, Some(&format!("مدل زبان «{lang}» حذف شد، دارم خودم را راه‌اندازی مجدد می‌کنم…")), app.started.elapsed().as_secs(), &app.langs(), &app.model_names));
    restart_self(app);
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
                "languages": app.models.keys().collect::<Vec<_>>(),
            }),
        ),
        (Method::Get, "/v1/models") => respond_json(
            req,
            200,
            json!({
                "object": "list",
                "data": app.models.keys().map(|l| json!({ "id": format!("voxlite-{l}"), "object": "model", "owned_by": "local" })).collect::<Vec<_>>(),
            }),
        ),
        (Method::Post, "/v1/audio/transcriptions") => handle_transcribe(app, req),
        (Method::Get, "/settings") => handle_settings(app, req, None),
        (Method::Post, "/settings") => handle_settings_save(app, req),
        (Method::Post, "/settings/model/add") => handle_model_add(app, req),
        (Method::Post, "/settings/model/delete") => handle_model_delete(app, req),
        (Method::Post, "/settings/model/activate") => handle_model_activate(app, req),
        (Method::Get, "/settings/translate/installed") => handle_translate_installed(app, req),
        (Method::Post, "/settings/translate/set") => handle_translate_set(app, req),
        _ => error_json(req, 404, "not found"),
    }
}

/// Bind and serve forever. Returns Err with a clear message if the port is
/// taken (which is also the single-instance guard: a second copy exits).
pub fn serve(app: Arc<App>) -> Result<(), String> {
    let addr = format!("{}:{}", app.cfg.host, app.cfg.port);
    // Retry briefly: after a settings-save restart, the old copy may
    // still be releasing the port.
    let mut last_err = String::new();
    let mut server = None;
    for _ in 0..25 {
        match Server::http(&addr) {
            Ok(s) => {
                server = Some(s);
                break;
            }
            Err(e) => {
                last_err = e.to_string();
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }
    }
    let server = match server {
        Some(s) => s,
        None => {
            // Layer 2: settings broke startup; fall back to the last
            // working config and restart once with it.
            if std::env::var_os("VOXLITE_FALLBACK").is_none()
                && config::restore_backup(&app.cfg)
            {
                app.log.error(&format!(
                    "could not listen on {addr}: {last_err}. Restoring the previous settings and restarting."
                ));
                if let Some(dir) = app.cfg.config_path.as_ref().and_then(|p| p.parent()) {
                    let _ = std::fs::write(dir.join(".fallback-notice"), "1");
                }
                std::env::set_var("VOXLITE_FALLBACK", "1");
                restart_self(&app);
                std::thread::sleep(std::time::Duration::from_secs(10));
            }
            return Err(format!(
                "could not listen on {addr}: {last_err}. Is voxlite already running?"
            ));
        }
    };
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

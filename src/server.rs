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
    pub cfg: Config,
    pub log: Logger,
    infer_lock: Mutex<()>,
    pub started: Instant,
}

impl App {
    pub fn new(models: std::collections::HashMap<String, tinyasr::Models>, cfg: Config, log: Logger) -> App {
        App { models, cfg, log, infer_lock: Mutex::new(()), started: Instant::now() }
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
    let text = words_to_text(&words);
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

fn settings_page(cfg: &Config, notice: Option<&str>, uptime_secs: u64, langs: &[String]) -> String {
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
    let installed_html: String = langs.iter().map(|l| {
        if l == "fa" {
            format!("<li>{} ({}) — داخلی</li>", lang_name(l), l)
        } else {
            format!("<li>{} ({}) <form method=\"post\" action=\"/settings/model/delete\" style=\"display:inline\"><input type=\"hidden\" name=\"language\" value=\"{}\"> <button type=\"submit\" class=\"secondary\">حذف</button></form></li>", lang_name(l), l, l)
        }
    }).collect();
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
    format!(
        r#"<!doctype html>
<html lang="fa" dir="rtl"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>تنظیمات Voxlite</title>
<style>
body{{font-family:system-ui,sans-serif;max-width:520px;margin:2rem auto;padding:0 1rem;line-height:1.9;color:#1a1a1a}}
h1{{display:flex;align-items:center;gap:.6rem}}
.dot{{width:14px;height:14px;border-radius:50%;background:#2ea86b;display:inline-block;box-shadow:0 0 0 4px #2ea86b33}}
.card{{border:1px solid #ddd;border-radius:.8rem;padding:1rem 1.2rem;margin:1rem 0}}
label{{display:block;margin-top:1rem;font-weight:600}}
input,select{{width:100%;padding:.5rem;font-size:1rem;box-sizing:border-box}}
button{{margin-top:1rem;padding:.6rem 1.6rem;font-size:1rem;cursor:pointer;border-radius:.5rem;border:1px solid #2ea86b;background:#2ea86b;color:#fff}}
button.secondary{{background:#fff;color:#2ea86b}}
button:disabled{{opacity:.5;cursor:wait}}
details{{border:1px solid #ddd;border-radius:.8rem;padding:.6rem 1.2rem;margin:.6rem 0}}
summary{{cursor:pointer;font-weight:700}}
.chips{{display:flex;flex-wrap:wrap;gap:.4rem;margin:.6rem 0}}
.chip{{border:1px solid #bbb;background:#fff;color:#333;border-radius:999px;padding:.25rem .9rem;cursor:pointer;font-size:.95rem;margin:0}}
.chip.on{{background:#2ea86b;border-color:#2ea86b;color:#fff}}
code{{background:#f0f0f0;padding:.1rem .4rem;border-radius:.3rem;direction:ltr;display:inline-block}}
.notice{{background:#e6f4ea;padding:.5rem 1rem;border-radius:.5rem}}
small{{color:#666}}
#result{{white-space:pre-wrap;background:#f6f6f6;border-radius:.5rem;padding:.8rem;min-height:2.5rem}}
.rec{{background:#d33!important;border-color:#d33!important}}
</style></head><body>
<h1><span class="dot"></span> Voxlite</h1>
<div class="card">
<b>سرور بالاست و حالش خوبه</b><br>
مدل: voxlite-fa (شنوا ریزه ۱٫۶) · پورت: {port} · مدت روشن بودن: {uptime}
</div>
<div class="card">
<h2>تست دیکته</h2>
<p>دکمه رو بزن، حرف بزن، دوباره بزن تا متن رو ببینی. نیازی به هیچ برنامه‌ی دیگه‌ای نیست.</p>
<label>زبان تست</label>
<select id="testLang">{test_lang_html}</select>
<button id="recBtn" type="button">🎙 شروع ضبط</button>
<p id="status"><small>آماده‌ام.</small></p>
<div id="result"></div>
</div>
{notice_html}
<div class="card">
<h2>زبان‌ها</h2>
<p>زبان‌های نصب‌شده:</p>
<ul>{installed_html}</ul>
<form method="post" action="/settings/model/add" enctype="multipart/form-data">
<label>افزودن مدل زبان دیگر</label>
<p><small>فایل مدل زبان موردنظرت را از <a href="https://github.com/dkaraush/tinyasr">مخزن tinyasr</a> دانلود کن (مدل آماده‌ی ۷۵ زبان دارد)، یا هر مدل سازگار دیگری که پیدا کردی. بعد اینجا زبانش را مشخص کن و فایل را انتخاب کن؛ بقیه‌اش با من.</small></p>
<label>کد زبان مدل</label>
<input name="language" id="langValue" placeholder="مثلاً en یا en-fa یا ta-te-kn-ml" required>
<small>کد زبان‌ها را با خط تیره جدا کن، دقیقاً همان‌طور که روی اسم فایل مدل است. صحت کد با خودت است. یا از برچسب‌های زیر انتخاب کن تا خودم برایت بنویسم:</small>
<div class="chips" id="langChips">{chips_html}</div>
<input type="file" name="file" accept=".tzf,.gz" required>
<button type="submit">نصب مدل</button>
</form>
</div>
<form method="post" action="/settings">
<label>آدرس گوش دادن (host)</label>
<input name="host" value="{host}">
<small>پیش‌فرض 127.0.0.1 است. 0.0.0.0 یعنی دسترسی از شبکه؛ احراز هویت ندارد، مراقب باشید.</small>
<label>پورت</label>
<input name="port" type="number" min="1" max="65535" value="{port}">
<label>سطح لاگ</label>
<select name="log_level">
<option value="info"{sel_info}>info — معمولی</option>
<option value="debug"{sel_debug}>debug — جزئیات بیشتر</option>
<option value="off"{sel_off}>off — بدون لاگ</option>
</select>
<label>تعداد ترد پردازش</label>
<input name="threads" type="number" min="1" max="64" value="{threads}">
<label>عرض بیم (beam)</label>
<input name="beam" type="number" min="1" max="16" value="{beam}">
<label>کلمات خاص (prompt)</label>
<input name="prompt" value="{prompt}">
<small>اسم‌ها و کلمات خاصی که زیاد می‌گویی را با فاصله یا ویرگول جدا کن، مثلاً: ذاکر، وکالینوکس، شنوا. مدل را به شنیدن همین‌ها حساس می‌کند.</small>
<label>زبان پیش‌فرض</label>
<select name="default_language">{default_lang_html}</select>
<small>وقتی برنامه‌ی دیکته زبان مشخص نمی‌کند، این زبان استفاده می‌شود.</small>
<button type="submit">ذخیره تنظیمات</button>
</form>
<p><small>با زدن ذخیره، Voxlite خودش راه‌اندازی مجدد می‌شود و این صفحه برمی‌گردد.</small></p>

<h2>راهنما</h2>
<details>
<summary>Voxlite چیه؟ چطور کار می‌کنه؟</summary>
<p>Voxlite موتور تبدیل گفتار فارسی به متنه که ساکت در پس‌زمینه‌ی کامپیوترت اجرا می‌شه. خودش تایپ نمی‌کنه؛ برنامه‌ی دیکته صدات رو برای Voxlite می‌فرسته، Voxlite متن رو برمی‌گردونه و برنامه‌ی دیکته اون رو تایپ می‌کنه. همه‌چیز روی کامپیوتر خودته، صدات به اینترنت نمی‌ره.</p>
</details>
<details>
<summary>اتصال VocaLinux (لینوکس)</summary>
<ol>
<li>تنظیمات VocaLinux رو باز کن و موتور تشخیص رو بذار روی <b>Remote API</b>.</li>
<li>آدرس سرور: <code>http://127.0.0.1:{port}</code></li>
<li>مسیر (Endpoint): <code>/v1/audio/transcriptions</code></li>
<li>نام مدل: <code>voxlite-fa</code></li>
<li>ذخیره کن، کلید دیکته رو نگه دار، فارسی حرف بزن، رها کن. متن تایپ می‌شه.</li>
</ol>
</details>
<details>
<summary>اتصال OpenWhispr (ویندوز، مک، لینوکس)</summary>
<ol>
<li>برو به <b>Settings → Speech-to-Text / Transcription</b>.</li>
<li>ارائه‌دهنده رو بذار روی <b>OpenAI (BYOK)</b>. نه Local Whisper، نه NVIDIA.</li>
<li>آدرس پایه (Base URL): <code>http://127.0.0.1:{port}/v1</code></li>
<li>نام مدل: <code>voxlite-fa</code></li>
<li>کلید API رو خالی بذار یا یه چیز الکی مثل <code>sk-local</code> بنویس؛ Voxlite کلید چک نمی‌کنه.</li>
<li>ذخیره کن و با میانبر دیکته حرف بزن.</li>
</ol>
</details>
<details>
<summary>اتصال TapWisper (ویندوز، مک)</summary>
<ol>
<li>در تنظیمات TapWisper گزینه‌ی <b>self-hosted endpoint</b> رو انتخاب کن.</li>
<li>آدرس: <code>http://127.0.0.1:{port}/v1</code></li>
<li>نام مدل: <code>voxlite-fa</code> و کلید API خالی یا الکی.</li>
<li>ذخیره کن و دیکته کن.</li>
</ol>
</details>
<details>
<summary>برنامه‌های دیگه چطور؟</summary>
<p>هر برنامه‌ای که API سازگار با OpenAI داشته باشه با همین تنظیمات وصل می‌شه: آدرس <code>http://127.0.0.1:{port}/v1</code>، مدل <code>voxlite-fa</code>، کلید خالی یا الکی.</p>
</details>
<details>
<summary>هر تنظیم یعنی چی؟</summary>
<ul>
<li><b>آدرس گوش دادن (host):</b> پیش‌فرض <code>127.0.0.1</code> یعنی فقط خود این کامپیوتر. دستش نزن مگر بدونی چیکار می‌کنی.</li>
<li><b>پورت:</b> شماره‌ی درِ ورود سرور، پیش‌فرض 8767. فقط وقتی عوضش کن که با برنامه‌ی دیگه‌ای تداخل داشته باشه؛ بعدش باید پورت جدید رو در برنامه‌ی دیکته هم عوض کنی.</li>
<li><b>سطح لاگ:</b> چقدر Voxlite از کارش یادداشت برداره. <code>off</code> یعنی هیچی.</li>
<li><b>تعداد ترد:</b> چند هسته‌ی پردازنده برای رونویسی کار کنن. بیشتر یعنی سریع‌تر ولی مصرف بیشتر.</li>
<li><b>عرض بیم:</b> دقت در برابر سرعت. پیش‌فرض ۴ خوبه.</li>
<li><b>کلمات خاص:</b> اسم‌ها و کلماتی که زیاد می‌گی و اشتباه شنیده می‌شن رو اینجا بنویس تا بهتر بشنوه.</li>
</ul>
</details>
<details>
<summary>اگه کار نکرد چیکار کنم؟</summary>
<ul>
<li><b>این صفحه باز نمی‌شه:</b> یعنی سرور بالا نیست. روی آیکن Voxlite در لیست برنامه‌ها کلیک کن؛ خودش سرور رو بالا میاره و صفحه رو باز می‌کنه.</li>
<li><b>تست دیکته صدا نمی‌گیره:</b> مرورگر اجازه‌ی میکروفون می‌خواد. وقتی پرسید «اجازه می‌دم» رو بزن. اگه قبلاً ردش کردی، از تنظیمات سایت در مرورگر اجازه رو برگردون.</li>
<li><b>برنامه‌ی دیکته وصل نمی‌شه:</b> آدرس و پورت رو با همین صفحه مقایسه کن؛ مخصوصاً اگه پورت رو عوض کردی، در برنامه‌ی دیکته هم باید عوض بشه.</li>
<li><b>پورت اشغاله:</b> یعنی برنامه‌ی دیگه‌ای از اون پورت استفاده می‌کنه. یه پورت دیگه انتخاب کن، مثلاً 8770.</li>
</ul>
<p>مشکلت حل نشد؟ در <a href="https://github.com/mer30hamid/voxlite/issues">گیت‌هاب Voxlite</a> گزارشش کن.</p>
</details>

<script>
const noticeEl=document.getElementById('notice');
if(noticeEl&&noticeEl.textContent.includes('راه‌اندازی مجدد')){{
  const target='http://127.0.0.1:'+noticeEl.dataset.port;
  const poll=setInterval(async()=>{{try{{await fetch(target+'/',{{mode:'no-cors'}});clearInterval(poll);location.href=target+'/settings';}}catch(e){{}}}},700);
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
      btn.textContent='🎙 شروع ضبط';btn.classList.remove('rec');btn.disabled=true;
      st.textContent='دارم رونویسی می‌کنم…';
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
        st.textContent='تمام شد.';
      }}catch(e){{st.textContent='خطا: '+e.message;}}
      btn.disabled=false;
    }};
    recorder.start();
    btn.textContent='⏹ پایان ضبط';btn.classList.add('rec');
    st.textContent='دارم گوش می‌دم، حرف بزن…';
  }}catch(e){{st.textContent='دسترسی به میکروفون داده نشد: '+e.message;}}
}};
</script>
</body></html>"#,
        host = html_escape(&cfg.host),
        port = cfg.port,
        uptime = uptime,
        sel_info = sel("info"),
        sel_debug = sel("debug"),
        sel_off = sel("off"),
        threads = cfg.threads,
        beam = cfg.beam,
        prompt = html_escape(&cfg.prompt),
        installed_html = installed_html,
        chips_html = chips_html,
        test_lang_html = test_lang_html,
        default_lang_html = default_lang_html,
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
    respond_html(req, 200, settings_page(&app.cfg, notice.or(owned.as_deref()), app.started.elapsed().as_secs(), &app.langs()));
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
                _ => return handle_settings(app, req, Some("پورت نامعتبر است.")),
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
            _ => {}
        }
    }
    // Layer 1: if host/port changed, prove the new address is free
    // before saving, so the user can never lock themselves out.
    if cfg.host != app.cfg.host || cfg.port != app.cfg.port {
        let addr = format!("{}:{}", cfg.host, cfg.port);
        if std::net::TcpListener::bind(&addr).is_err() {
            return respond_html(req, 200, settings_page(&cfg, Some(&format!("آدرس {addr} اشغال است یا معتبر نیست. یک پورت دیگر انتخاب کنید؛ چیزی ذخیره نشد.")), app.started.elapsed().as_secs(), &app.langs()));
        }
    }
    // Layer 2: keep the last working config for automatic fallback.
    config::save_backup(&app.cfg);
    match config::save(&cfg) {
        Ok(path) => {
            app.log.info(&format!("Settings saved to {}", path.display()));
            respond_html(req, 200, settings_page(&cfg, Some("ذخیره شد، دارم خودم را راه‌اندازی مجدد می‌کنم…"), app.started.elapsed().as_secs(), &app.langs()));
            restart_self(app);
        }
        Err(e) => respond_html(req, 500, settings_page(&cfg, Some(&format!("خطا در ذخیره: {e}")), app.started.elapsed().as_secs(), &app.langs())),
    }
}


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
    if !valid_code || lang == "fa" {
        return handle_settings(app, req, Some("زبان مدل را انتخاب کنید. فارسی از قبل نصب است."));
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
    // Same set of languages in another order is the same model.
    let mut wanted: Vec<&str> = lang.split('-').collect();
    wanted.sort_unstable();
    if app.models.keys().any(|k| {
        let mut have: Vec<&str> = k.split('-').collect();
        have.sort_unstable();
        have == wanted
    }) {
        return handle_settings(app, req, Some("مدلی با همین زبان‌ها قبلاً نصب شده است."));
    }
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
    let dest = dir.join(format!("{lang}.tzf"));
    if std::fs::write(&dest, &bytes).is_err() {
        return handle_settings(app, req, Some("نوشتن فایل مدل ممکن نشد."));
    }
    app.log.info(&format!("Installed language model {lang} ({} bytes)", bytes.len()));
    respond_html(req, 200, settings_page(&app.cfg, Some(&format!("مدل زبان «{lang}» نصب شد، دارم خودم را راه‌اندازی مجدد می‌کنم…")), app.started.elapsed().as_secs(), &app.langs()));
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
    if lang.is_empty() || lang == "fa" {
        return handle_settings(app, req, Some("مدل فارسی داخلی است و حذف نمی‌شود."));
    }
    if let Some(dir) = config::models_dir() {
        let _ = std::fs::remove_file(dir.join(format!("{lang}.tzf")));
    }
    app.log.info(&format!("Removed language model {lang}"));
    respond_html(req, 200, settings_page(&app.cfg, Some(&format!("مدل زبان «{lang}» حذف شد، دارم خودم را راه‌اندازی مجدد می‌کنم…")), app.started.elapsed().as_secs(), &app.langs()));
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

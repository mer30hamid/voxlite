//! voxlite — Persian speech-to-text API server.
//!
//! One small native binary: the Shenava Rizeh v1.6 model and the Silero
//! VAD are embedded, tinyasr is a direct dependency. No Python, no
//! ffmpeg, no container. Runs as a CLI/server program on Linux and
//! Windows; desktop autostart and installers come from the packaging.
//!
//! Usage:
//!   voxlite [--host 127.0.0.1] [--port 8767]
//!                     [--log-level info|debug|off] [--threads 4]
//!                     [--config path] [--prompt "words"]
//!   voxlite --help | --version

mod config;
mod i18n;
mod log;
mod server;
#[cfg(feature = "ui")]
mod tray;
mod wav;

use config::{Config, LogLevel};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

static MODEL: &[u8] = include_bytes!("../models/shenava-rizeh-v1.6.tzf");
pub(crate) static VAD: &[u8] = include_bytes!("../models/silero_vad.onnx");

const HELP: &str = "\
voxlite — Persian speech-to-text API server (Shenava Rizeh v1.6)

Usage:
  voxlite [options]

Options:
  --host <addr>        Bind address (default 127.0.0.1; use 0.0.0.0 on a
                       trusted LAN or behind your own reverse proxy —
                       there is no authentication)
  --port <port>        Port (default 8767)
  --log-level <level>  info (default), debug, or off
  --log-file <path>    Log file path, or 'off' for stderr only
  --threads <n>        Decoding threads (default 4)
  --beam <n>           Beam width (default 4, 1 = greedy)
  --prompt <words>     Context words for every request
  --config <path>      Config file (default: per-user config dir)
  --tray               Run only the system-tray icon (desktop); starts
                       the server first if it is not already running
  --settings           Open the settings page in the browser
  --help               This help
  --version            Version

API:
  GET  /                            health check
  GET  /v1/models                   model list (voxlite-fa)
  POST /v1/audio/transcriptions     multipart WAV file -> {\"text\": ...}
";

fn parse_args(cfg: &mut Config, args: &[String]) -> Result<Option<String>, String> {
    let mut i = 0;
    let mut config_path: Option<PathBuf> = None;
    // First pass: --config / --help / --version, so the file loads before
    // the other flags override it.
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => return Ok(Some(HELP.to_string())),
            "--version" | "-V" => {
                return Ok(Some(format!("voxlite {}", env!("CARGO_PKG_VERSION"))))
            }
            "--config" => {
                i += 1;
                config_path = Some(PathBuf::from(
                    args.get(i).ok_or("--config needs a path")?,
                ));
            }
            _ => {}
        }
        i += 1;
    }
    let path = config_path.or_else(config::default_config_path);
    cfg.config_path = path.clone();
    if let Some(p) = &path {
        if let Ok(text) = std::fs::read_to_string(p) {
            config::apply_file(cfg, &text)?;
        }
    }
    // Second pass: flags override the file.
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        let mut value = |name: &str| -> Result<String, String> {
            i += 1;
            args.get(i).cloned().ok_or_else(|| format!("{name} needs a value"))
        };
        match arg {
            "--host" => cfg.host = value("--host")?,
            "--port" => {
                cfg.port = value("--port")?.parse().map_err(|_| "bad --port".to_string())?
            }
            "--log-level" => {
                let v = value("--log-level")?;
                cfg.log_level =
                    LogLevel::parse(&v).ok_or("log level must be info, debug or off")?;
            }
            "--log-file" => {
                let v = value("--log-file")?;
                cfg.log_file = if v == "off" { None } else { Some(PathBuf::from(v)) };
            }
            "--threads" => {
                cfg.threads = value("--threads")?.parse().map_err(|_| "bad --threads".to_string())?
            }
            "--beam" => {
                cfg.beam = value("--beam")?.parse().map_err(|_| "bad --beam".to_string())?
            }
            "--prompt" => cfg.prompt = value("--prompt")?,
            "--config" => {
                i += 1;
            }
            "--background" | "--tray" | "--settings" => {
                // Handled in main(); accepted here.
            }
            other => return Err(format!("unknown argument: {other} (try --help)")),
        }
        i += 1;
    }
    Ok(None)
}

/// On Windows, --background relaunches without a console window (for
/// autostart at login) and the launcher exits. Elsewhere it is a no-op:
/// systemd / the shell handle backgrounding.
fn relaunch_background(args: &[String]) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if args.iter().any(|a| a == "--background")
            && std::env::var_os("VOXLITE_BACKGROUND").is_none()
        {
            if let Ok(exe) = std::env::current_exe() {
                let rest: Vec<&String> = args.iter().filter(|a| *a != "--background").collect();
                let _ = std::process::Command::new(exe)
                    .args(rest)
                    .env("VOXLITE_BACKGROUND", "1")
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
                return true;
            }
        }
    }
    #[cfg(not(windows))]
    let _ = args;
    false
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if relaunch_background(&args) {
        return ExitCode::SUCCESS;
    }
    let mut cfg = Config::default();
    cfg.log_file = config::default_log_path();
    match parse_args(&mut cfg, &args) {
        Ok(Some(text)) => {
            println!("{text}");
            return ExitCode::SUCCESS;
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    }

    if args.iter().any(|a| a == "--settings") {
        #[cfg(feature = "ui")]
        {
            tray::open_settings_page(&cfg);
            return ExitCode::SUCCESS;
        }
        #[cfg(not(feature = "ui"))]
        {
            eprintln!("error: this build has no settings launcher (built without the ui feature)");
            return ExitCode::FAILURE;
        }
    }
    if args.iter().any(|a| a == "--tray") {
        #[cfg(feature = "ui")]
        {
            return match tray::run(cfg) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("error: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        #[cfg(not(feature = "ui"))]
        {
            eprintln!("error: this build has no tray icon (built without the ui feature)");
            return ExitCode::FAILURE;
        }
    }

    let log = log::Logger::new(cfg.log_level, cfg.log_file.clone());
    if cfg.log_level != LogLevel::Off {
        if let Some(p) = log.path() {
            log.debug(&format!("log file: {}", p.display()));
        }
    }
    let started = Instant::now();
    let mut models = match tinyasr::Models::load(tinyasr::Files { asr: MODEL, vad: VAD }) {
        Ok(m) => m,
        Err(e) => {
            log.error(&format!("could not load the embedded model: {e}"));
            return ExitCode::FAILURE;
        }
    };
    models.set_threads(cfg.threads.max(1));
    let mut all_models = std::collections::HashMap::new();
    all_models.insert("fa".to_string(), models);
    // User-added language models: <lang>.tzf in the models directory.
    if let Some(dir) = config::models_dir() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(lang) = path.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()) else { continue };
                if path.extension().and_then(|e| e.to_str()) != Some("tzf") || lang == "fa" {
                    continue;
                }
                match std::fs::read(&path) {
                    Ok(bytes) => match tinyasr::Models::load(tinyasr::Files { asr: &bytes, vad: VAD }) {
                        Ok(mut m) => {
                            m.set_threads(cfg.threads.max(1));
                            log.info(&format!("Loaded language model: {lang}"));
                            all_models.insert(lang, m);
                        }
                        Err(e) => log.error(&format!("skipping model {}: {e}", path.display())),
                    },
                    Err(e) => log.error(&format!("skipping model {}: {e}", path.display())),
                }
            }
        }
    }
    let langs: Vec<&String> = all_models.keys().collect();
    log.info(&format!(
        "Models loaded in {:.2}s (languages: {:?}, threads: {})",
        started.elapsed().as_secs_f32(),
        langs,
        cfg.threads
    ));

    let app = Arc::new(server::App::new(all_models, cfg, log));
    match server::serve(app) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

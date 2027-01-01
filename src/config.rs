//! Settings: a small `key = value` config file, overridden by CLI flags.
//!
//! Config file location:
//!   Linux:   $XDG_CONFIG_HOME/voxlite/config.toml
//!            (or ~/.config/voxlite/config.toml)
//!   Windows: %APPDATA%\voxlite\config.toml
//!
//! Example:
//!   host = "127.0.0.1"
//!   port = 8767
//!   log_level = "info"   # info | debug | off
//!   threads = 4
//!   beam = 4
//!   prompt = ""

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogLevel {
    Off,
    Info,
    Debug,
}

impl LogLevel {
    pub fn as_str(&self) -> &'static str {
        match self {
            LogLevel::Off => "off",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
        }
    }

    pub fn parse(s: &str) -> Option<LogLevel> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "none" => Some(LogLevel::Off),
            "info" => Some(LogLevel::Info),
            "debug" => Some(LogLevel::Debug),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub log_level: LogLevel,
    pub log_file: Option<PathBuf>,
    pub threads: usize,
    pub beam: usize,
    pub prompt: String,
    pub max_upload_mb: usize,
    pub config_path: Option<PathBuf>,
    pub default_language: String,
    pub ui_language: String,
    pub replacements: Vec<(String, String)>,
    pub active_models: Vec<(String, String)>,
    pub translate_to: Vec<(String, String)>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            host: "127.0.0.1".into(),
            port: 8767,
            log_level: LogLevel::Info,
            log_file: None,
            threads: 4,
            beam: 4,
            prompt: String::new(),
            max_upload_mb: 50,
            config_path: None,
            default_language: "fa".into(),
            ui_language: "fa".into(),
            replacements: Vec::new(),
            active_models: Vec::new(),
            translate_to: Vec::new(),
        }
    }
}

pub fn config_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("voxlite"))
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("XDG_CONFIG_HOME") {
            if !p.is_empty() {
                return Some(PathBuf::from(p).join("voxlite"));
            }
        }
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config/voxlite"))
    }
}

pub fn default_config_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("config.toml"))
}

pub fn default_log_path() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join("voxlite").join("voxlite.log"))
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("XDG_STATE_HOME") {
            if !p.is_empty() {
                return Some(PathBuf::from(p).join("voxlite").join("voxlite.log"));
            }
        }
        std::env::var_os("HOME")
            .map(|p| PathBuf::from(p).join(".local/state/voxlite/voxlite.log"))
    }
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && ((v.starts_with('"') && v.ends_with('"')) || (v.starts_with('\'') && v.ends_with('\''))) {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Apply `key = value` lines from a config file. Unknown keys are ignored
/// with a warning on stderr; malformed values are an error.
pub fn apply_file(cfg: &mut Config, text: &str) -> Result<(), String> {
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            return Err(format!("config line {}: expected key = value", i + 1));
        };
        let key = key.trim();
        // Strip a trailing comment outside quotes (simple approach).
        let value = value.trim();
        let value = match value.find(" #") {
            Some(pos) if !value.starts_with('"') => value[..pos].trim(),
            _ => value,
        };
        match key {
            "host" => cfg.host = unquote(value),
            "port" => {
                cfg.port = value.parse().map_err(|_| format!("config line {}: bad port", i + 1))?
            }
            "log_level" => {
                cfg.log_level = LogLevel::parse(&unquote(value))
                    .ok_or_else(|| format!("config line {}: log_level must be info, debug or off", i + 1))?
            }
            "log_file" => {
                let v = unquote(value);
                cfg.log_file = if v.is_empty() || v == "off" { None } else { Some(PathBuf::from(v)) };
            }
            "threads" => {
                cfg.threads = value.parse().map_err(|_| format!("config line {}: bad threads", i + 1))?
            }
            "beam" => cfg.beam = value.parse().map_err(|_| format!("config line {}: bad beam", i + 1))?,
            "prompt" => cfg.prompt = unquote(value),
            "default_language" => cfg.default_language = unquote(value),
            "ui_language" => cfg.ui_language = unquote(value),
            "replacements" => cfg.replacements = parse_replacements(&unquote(value)),
            "active_models" => cfg.active_models = parse_replacements(&unquote(value)),
            "translate_to" => cfg.translate_to = parse_replacements(&unquote(value)),
            "max_upload_mb" => {
                cfg.max_upload_mb = value
                    .parse()
                    .map_err(|_| format!("config line {}: bad max_upload_mb", i + 1))?
            }
            other => eprintln!("warning: ignoring unknown config key '{other}'"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config() {
        let mut cfg = Config::default();
        apply_file(
            &mut cfg,
            "# comment\nhost = \"0.0.0.0\"\nport = 9000\nlog_level = \"debug\"\nthreads = 2\nprompt = \"ذاکر\"\n",
        )
        .unwrap();
        assert_eq!(cfg.host, "0.0.0.0");
        assert_eq!(cfg.port, 9000);
        assert_eq!(cfg.log_level, LogLevel::Debug);
        assert_eq!(cfg.threads, 2);
        assert_eq!(cfg.prompt, "ذاکر");
    }

    #[test]
    fn log_off() {
        let mut cfg = Config::default();
        apply_file(&mut cfg, "log_level = off\nlog_file = off\n").unwrap();
        assert_eq!(cfg.log_level, LogLevel::Off);
        assert!(cfg.log_file.is_none());
    }
}

/// Serialize back to the `key = value` file format.
pub fn to_file_text(cfg: &Config) -> String {
    format!(
        "host = \"{}\"\nport = {}\nlog_level = \"{}\"\nthreads = {}\nbeam = {}\nprompt = \"{}\"\ndefault_language = \"{}\"\nui_language = \"{}\"\nreplacements = \"{}\"\nactive_models = \"{}\"\ntranslate_to = \"{}\"\n",
        cfg.host,
        cfg.port,
        cfg.log_level.as_str(),
        cfg.threads,
        cfg.beam,
        cfg.prompt.replace('\\', "\\\\").replace('"', "\\\""),
        cfg.default_language,
        cfg.ui_language,
        cfg.replacements.iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join("; ").replace('\\', "\\\\").replace('"', "\\\""),
        cfg.active_models.iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join("; "),
        cfg.translate_to.iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>().join("; "),
    )
}

/// Write the config file, creating its directory if needed.
pub fn save(cfg: &Config) -> Result<PathBuf, String> {
    let path = cfg
        .config_path
        .clone()
        .or_else(default_config_path)
        .ok_or("could not determine the config file location")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    }
    std::fs::write(&path, to_file_text(cfg))
        .map_err(|e| format!("could not write {}: {e}", path.display()))?;
    Ok(path)
}

pub fn backup_path(cfg: &Config) -> Option<PathBuf> {
    cfg.config_path
        .clone()
        .or_else(default_config_path)
        .map(|p| p.with_extension("toml.bak"))
}

/// Keep a copy of the last working config before overwriting it.
pub fn save_backup(cfg: &Config) {
    if let Some(bak) = backup_path(cfg) {
        let _ = std::fs::write(&bak, to_file_text(cfg));
    }
}

/// Restore the backup over the config file. True if a backup existed.
pub fn restore_backup(cfg: &Config) -> bool {
    let (Some(bak), Some(path)) = (backup_path(cfg), cfg.config_path.clone().or_else(default_config_path)) else {
        return false;
    };
    std::fs::copy(&bak, &path).is_ok()
}

/// Where user-added language models live.
pub fn translate_dir() -> Option<PathBuf> {
    models_dir().map(|d| d.join("translate"))
}

pub fn models_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("voxlite").join("models"))
    }
    #[cfg(not(windows))]
    {
        if let Some(p) = std::env::var_os("XDG_DATA_HOME") {
            if !p.is_empty() {
                return Some(PathBuf::from(p).join("voxlite").join("models"));
            }
        }
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share/voxlite/models"))
    }
}

/// "wrong=right; wrong2=right2" -> pairs. Also accepts "->" and newlines.
pub fn parse_replacements(text: &str) -> Vec<(String, String)> {
    text.split([';', '\n'])
        .filter_map(|part| {
            let part = part.trim();
            let (a, b) = part.split_once("->").or_else(|| part.split_once('='))?;
            let (a, b) = (a.trim(), b.trim());
            (!a.is_empty() && !b.is_empty()).then(|| (a.to_string(), b.to_string()))
        })
        .collect()
}

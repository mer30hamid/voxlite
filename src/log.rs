//! Tiny logger: stderr + optional file with size-capped rotation.
//! Levels: off (nothing), info (startup + one line per request),
//! debug (info + request details).

use crate::config::LogLevel;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

pub struct Logger {
    level: LogLevel,
    file: Option<Mutex<std::fs::File>>,
    path: Option<PathBuf>,
}

fn timestamp() -> String {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let (days, rem) = (secs / 86400, secs % 86400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Civil-from-days (Howard Hinnant's algorithm), UTC.
    let z = days as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02}Z")
}

impl Logger {
    pub fn new(level: LogLevel, path: Option<PathBuf>) -> Logger {
        let file = if level == LogLevel::Off {
            None
        } else {
            path.as_ref().and_then(|p| {
                if let Some(parent) = p.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                // Rotate once at startup if the file grew past the cap.
                if fs::metadata(p).map(|m| m.len()).unwrap_or(0) > MAX_LOG_BYTES {
                    let _ = fs::rename(p, p.with_extension("log.1"));
                }
                OpenOptions::new().create(true).append(true).open(p).ok().map(Mutex::new)
            })
        };
        Logger { level, file, path }
    }

    fn write(&self, level: &str, msg: &str) {
        let line = format!("{} {}: {}", timestamp(), level, msg);
        eprintln!("{line}");
        if let Some(f) = &self.file {
            if let Ok(mut f) = f.lock() {
                let _ = writeln!(f, "{line}");
            }
        }
    }

    pub fn info(&self, msg: &str) {
        if self.level != LogLevel::Off {
            self.write("INFO", msg);
        }
    }

    pub fn debug(&self, msg: &str) {
        if self.level == LogLevel::Debug {
            self.write("DEBUG", msg);
        }
    }

    pub fn error(&self, msg: &str) {
        if self.level != LogLevel::Off {
            self.write("ERROR", msg);
        }
    }

    pub fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }
}

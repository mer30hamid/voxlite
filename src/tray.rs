//! System-tray icon (`voxlite --tray`): the desktop face of Voxlite.
//!
//! The tray process is separate from the server. On start it makes sure
//! the server answers on the configured port (spawning it if not), then
//! offers: open the settings page, and quit the tray. The server itself
//! keeps running under systemd / its own background process.

use crate::config::Config;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

fn server_up(cfg: &Config) -> bool {
    let addr = format!("127.0.0.1:{}", cfg.port);
    let Ok(mut stream) = TcpStream::connect_timeout(
        &addr.parse().unwrap(),
        Duration::from_millis(500),
    ) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    if stream
        .write_all(b"GET / HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .is_err()
    {
        return false;
    }
    let mut buf = [0u8; 256];
    match stream.read(&mut buf) {
        Ok(n) => String::from_utf8_lossy(&buf[..n]).contains("Voxlite"),
        Err(_) => false,
    }
}

fn ensure_server(cfg: &Config) -> Config {
    if server_up(cfg) {
        return cfg.clone();
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--background");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let _ = cmd.spawn();
    }
    for _ in 0..50 {
        if server_up(cfg) {
            return cfg.clone();
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    // Layer 3: server still down (bad settings?). Reset host/port to
    // defaults, keep the rest, and try once more. One click on the app
    // icon rescues the user.
    let mut fixed = cfg.clone();
    fixed.host = "127.0.0.1".into();
    fixed.port = 8767;
    if crate::config::save(&fixed).is_ok() {
        if let Ok(exe) = std::env::current_exe() {
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--background");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            let _ = cmd.spawn();
        }
        for _ in 0..50 {
            if server_up(&fixed) {
                return fixed;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    cfg.clone()
}

fn open_settings(cfg: &Config) {
    let url = format!("http://127.0.0.1:{}/settings", cfg.port);
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    #[cfg(windows)]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", &url])
        .spawn();
    #[cfg(not(any(target_os = "linux", windows)))]
    let _ = url;
}

/// The Voxlite icon (design A): waveform bars forming a V on a dark
/// rounded square, drawn procedurally so no image file is needed.
fn icon_rgba(size: u32) -> Vec<u8> {
    let s = size as f32;
    let mut data = Vec::with_capacity((size * size * 4) as usize);
    // Bar heights form a V: tallest in the middle.
    let heights = [0.27f32, 0.38, 0.49, 0.60, 0.49, 0.38, 0.27];
    for y in 0..size {
        for x in 0..size {
            let (fx, fy) = (x as f32 / s, y as f32 / s);
            // Rounded-square background.
            let r = 0.22f32;
            let cx = fx.clamp(r, 1.0 - r);
            let cy = fy.clamp(r, 1.0 - r);
            let in_bg = (fx - cx).powi(2) + (fy - cy).powi(2) <= r * r
                && fx > 0.03 && fx < 0.97 && fy > 0.03 && fy < 0.97;
            let mut px = if in_bg { [24u8, 32, 38, 255] } else { [0, 0, 0, 0] };
            for (i, h) in heights.iter().enumerate() {
                let bx = 0.19 + i as f32 * 0.104;
                if (fx - bx).abs() < 0.029 && (fy - 0.5).abs() < h / 2.0 {
                    px = [64, 209, 141, 255];
                }
            }
            data.extend_from_slice(&px);
        }
    }
    data
}


#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use ksni::blocking::TrayMethods;

    struct VoxTray {
        cfg: Config,
    }

    impl ksni::Tray for VoxTray {
        fn id(&self) -> String {
            "voxlite".into()
        }
        fn title(&self) -> String {
            "Voxlite".into()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            let size = 32i32;
            let rgba = icon_rgba(size as u32);
            // ksni wants ARGB32, network byte order.
            let mut argb = Vec::with_capacity(rgba.len());
            for px in rgba.chunks_exact(4) {
                argb.extend_from_slice(&[px[3], px[0], px[1], px[2]]);
            }
            vec![ksni::Icon { width: size, height: size, data: argb }]
        }
        fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
            open_settings(&self.cfg);
        }
        fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
            use ksni::menu::*;
            vec![
                StandardItem {
                    label: crate::i18n::t(&self.cfg.ui_language, "tray_settings"),
                    activate: Box::new(|this: &mut Self, _| open_settings(&this.cfg)),
                    ..Default::default()
                }
                .into(),
                MenuItem::Separator,
                StandardItem {
                    label: crate::i18n::t(&self.cfg.ui_language, "tray_quit"),
                    activate: Box::new(|_, _| std::process::exit(0)),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }

    pub fn run(cfg: Config) -> Result<(), String> {
        let cfg = ensure_server(&cfg);
        let handle = VoxTray { cfg }
            .spawn()
            .map_err(|e| format!("could not create the tray icon: {e}"))?;
        // Park forever; menu callbacks do the work.
        loop {
            std::thread::sleep(Duration::from_secs(3600));
            let _ = &handle;
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use muda::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIconBuilder};

    pub fn run(cfg: Config) -> Result<(), String> {
        let cfg = ensure_server(&cfg);
        let menu = Menu::new();
        let settings_item = MenuItem::new(&crate::i18n::t(&cfg.ui_language, "tray_settings"), true, None);
        let quit_item = MenuItem::new(&crate::i18n::t(&cfg.ui_language, "tray_quit"), true, None);
        menu.append_items(&[
            &settings_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])
        .map_err(|e| e.to_string())?;
        let icon = Icon::from_rgba(icon_rgba(32), 32, 32).map_err(|e| e.to_string())?;
        let _tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Voxlite")
            .with_icon(icon)
            .build()
            .map_err(|e| e.to_string())?;

        let settings_id = settings_item.id().clone();
        let quit_id = quit_item.id().clone();
        // Windows tray icons need a message pump on this thread.
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, TranslateMessage, MSG,
            };
            let mut msg: MSG = std::mem::zeroed();
            loop {
                while let Ok(event) = MenuEvent::receiver().try_recv() {
                    if event.id == settings_id {
                        open_settings(&cfg);
                    } else if event.id == quit_id {
                        return Ok(());
                    }
                }
                let ret = GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0);
                if ret <= 0 {
                    break;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    }
}

pub fn run(cfg: Config) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return linux::run(cfg);
    #[cfg(windows)]
    return windows::run(cfg);
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = cfg;
        Err("the tray icon is only supported on Linux and Windows".into())
    }
}

/// `voxlite --settings`: make sure the server is up, open the settings
/// page in the browser, exit. This is what the app-launcher icon runs.
pub fn open_settings_page(cfg: &Config) {
    let cfg = ensure_server(cfg);
    open_settings(&cfg);
}

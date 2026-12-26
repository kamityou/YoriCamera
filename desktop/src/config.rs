use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

fn default_false() -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub video_port: u16,
    pub ctrl_port: u16,
    pub linux_device: String,
    pub windows_camera_name: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
    pub auto_start_on_usb: bool,
    pub minimize_to_tray: bool,
    pub preferred_serial: Option<String>,
    #[serde(default = "default_false")]
    pub auto_check_updates: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            video_port: 12345,
            ctrl_port: 12346,
            linux_device: "/dev/video10".to_string(),
            windows_camera_name: "YoriCamera".to_string(),
            canvas_width: 1920,
            canvas_height: 1080,
            auto_start_on_usb: true,
            minimize_to_tray: true,
            preferred_serial: None,
            auto_check_updates: false,
        }
    }
}

impl AppConfig {
    pub fn config_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|p| p.join("YoriCamera").join("desktop.json"))
        }
        #[cfg(not(target_os = "windows"))]
        {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| {
                    std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .map(|h| h.join(".config"))
                })
                .map(|p| p.join("yoricamera").join("desktop.json"))
        }
    }

    pub fn load() -> Self {
        let Some(path) = Self::config_path() else {
            return Self::default();
        };
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) {
        let Some(path) = Self::config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trip() {
        let cfg = AppConfig {
            video_port: 22345,
            ctrl_port: 22346,
            canvas_width: 1280,
            canvas_height: 720,
            auto_start_on_usb: false,
            auto_check_updates: false,
            ..AppConfig::default()
        };
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.video_port, 22345);
        assert_eq!(parsed.canvas_width, 1280);
        assert!(!parsed.auto_start_on_usb);
        assert!(!parsed.auto_check_updates);
    }

    #[test]
    fn legacy_config_without_auto_check_defaults_false() {
        let legacy = r#"{
            "video_port": 12345,
            "ctrl_port": 12346,
            "linux_device": "/dev/video10",
            "windows_camera_name": "YoriCamera",
            "canvas_width": 1920,
            "canvas_height": 1080,
            "auto_start_on_usb": true,
            "minimize_to_tray": true,
            "preferred_serial": null
        }"#;
        let parsed: AppConfig = serde_json::from_str(legacy).unwrap();
        assert!(!parsed.auto_check_updates);
    }
}

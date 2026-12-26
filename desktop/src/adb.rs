use std::path::PathBuf;
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbDevice {
    pub serial: String,
    pub state: String,
    pub model: Option<String>,
}

impl AdbDevice {
    pub fn display_label(&self) -> String {
        let base = match &self.model {
            Some(m) if !m.is_empty() => format!("{} ({})", m.replace('_', " "), self.serial),
            _ => self.serial.clone(),
        };
        if self.state == "device" {
            base
        } else {
            format!("{base} [{}]", self.state)
        }
    }

    pub fn is_ready(&self) -> bool {
        self.state == "device"
    }
}

impl std::fmt::Display for AdbDevice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display_label())
    }
}

pub fn resolve_adb_binary() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let candidates = [
            PathBuf::from(r"C:\ADB\adb.exe"),
            PathBuf::from(r"C:\platform-tools\adb.exe"),
            PathBuf::from(r"C:\Android\platform-tools\adb.exe"),
        ];
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let p = dir.join("adb.exe");
                if p.is_file() {
                    return p;
                }
            }
        }
        for c in candidates {
            if c.is_file() {
                return c;
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let p = PathBuf::from(local)
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe");
            if p.is_file() {
                return p;
            }
        }
        PathBuf::from("adb.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from("adb")
    }
}

fn new_adb_cmd() -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(resolve_adb_binary());
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn list_devices() -> Result<Vec<AdbDevice>, String> {
    let output = new_adb_cmd()
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("adb 実行失敗: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "adb devices が失敗しました".to_string()
        } else {
            err
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(parse_adb_devices_output(&stdout))
}

pub fn parse_adb_devices_output(stdout: &str) -> Vec<AdbDevice> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("List of devices")
            || trimmed.starts_with('*')
        {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let mut model = None;
        for token in parts {
            if let Some(val) = token.strip_prefix("model:") {
                model = Some(val.to_string());
            }
        }
        out.push(AdbDevice {
            serial: serial.to_string(),
            state: state.to_string(),
            model,
        });
    }
    out
}

pub fn forward_socket(
    serial: Option<&str>,
    tcp_port: u16,
    abstract_name: &str,
) -> Result<(), String> {
    let mut cmd = new_adb_cmd();
    if let Some(s) = serial {
        cmd.args(["-s", s]);
    }
    let output = cmd
        .args([
            "forward",
            &format!("tcp:{tcp_port}"),
            &format!("localabstract:{abstract_name}"),
        ])
        .output()
        .map_err(|e| format!("adb forward 失敗: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if err.is_empty() {
            "adb forward がエラーで終了しました".to_string()
        } else {
            err
        })
    }
}

pub fn launch_android_app(serial: Option<&str>) -> Result<(), String> {
    let mut cmd = new_adb_cmd();
    if let Some(s) = serial {
        cmd.args(["-s", s]);
    }
    let output = cmd
        .args(["shell", "am", "start", "-n", "dev.yoricamera.app/.MainActivity"])
        .output()
        .map_err(|e| format!("Android アプリ起動失敗: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices_l_output() {
        let sample = "\
* daemon started successfully
List of devices attached
64101JEA322947         device product:stallion model:Pixel_10a device:stallion transport_id:1
ZY32MV2LSF             unauthorized usb:1-2 transport_id:2
";
        let devs = parse_adb_devices_output(sample);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].serial, "64101JEA322947");
        assert_eq!(devs[0].model.as_deref(), Some("Pixel_10a"));
        assert!(devs[0].is_ready());
        assert_eq!(devs[0].display_label(), "Pixel 10a (64101JEA322947)");

        assert_eq!(devs[1].serial, "ZY32MV2LSF");
        assert!(!devs[1].is_ready());
        assert!(devs[1].display_label().contains("unauthorized"));
    }
}

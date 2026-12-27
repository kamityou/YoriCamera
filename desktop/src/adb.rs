use std::fs;
use std::io::{self, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
const PLATFORM_TOOLS_URL: &str =
    "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";

#[cfg(not(target_os = "windows"))]
const PLATFORM_TOOLS_URL: &str =
    "https://dl.google.com/android/repository/platform-tools-latest-linux.zip";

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

/// Returns the managed local directory where YoriCamera installs Google Platform-Tools.
pub fn managed_platform_tools_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or_else(|| "LOCALAPPDATA 環境変数が見つかりません".to_string())?;
        Ok(base.join("YoriCamera").join("platform-tools"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|h| h.join(".local").join("share"))
            })
            .ok_or_else(|| "HOME 環境変数が見つかりません".to_string())?;
        Ok(base.join("yoricamera").join("platform-tools"))
    }
}

/// Resolves the `adb` binary across co-located, YoriCamera-managed, PATH, SDK, and WinGet paths.
pub fn resolve_adb_binary() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        // 1. Co-located with yoricamera-gui.exe (e.g. C:\Program Files\YoriCamera\platform-tools\adb.exe)
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            for rel in ["adb.exe", r"platform-tools\adb.exe"] {
                let p = dir.join(rel);
                if p.is_file() {
                    return p;
                }
            }
        }

        // 2. Per-user YoriCamera-managed Platform-Tools (%LOCALAPPDATA%\YoriCamera\platform-tools\adb.exe)
        if let Ok(managed) = managed_platform_tools_dir() {
            let p = managed.join("adb.exe");
            if p.is_file() {
                return p;
            }
        }

        // 3. System PATH
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let p = dir.join("adb.exe");
                if p.is_file() {
                    return p;
                }
            }
        }

        // 4. Common installation directories
        let candidates = [
            PathBuf::from(r"C:\Program Files\YoriCamera\platform-tools\adb.exe"),
            PathBuf::from(r"C:\ADB\adb.exe"),
            PathBuf::from(r"C:\platform-tools\adb.exe"),
            PathBuf::from(r"C:\Android\platform-tools\adb.exe"),
        ];
        for c in candidates {
            if c.is_file() {
                return c;
            }
        }

        // 5. Android Studio SDK & WinGet Google.PlatformTools
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local_dir = PathBuf::from(local);
            let sdk = local_dir
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe");
            if sdk.is_file() {
                return sdk;
            }

            let winget_pkgs = local_dir.join("Microsoft").join("WinGet").join("Packages");
            if let Ok(entries) = fs::read_dir(winget_pkgs) {
                for entry in entries.flatten() {
                    let name = entry.file_name();
                    if name.to_string_lossy().starts_with("Google.PlatformTools") {
                        let p = entry.path().join("platform-tools").join("adb.exe");
                        if p.is_file() {
                            return p;
                        }
                    }
                }
            }
        }

        PathBuf::from("adb.exe")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(managed) = managed_platform_tools_dir() {
            let p = managed.join("adb");
            if p.is_file() {
                return p;
            }
        }
        if let Ok(path_var) = std::env::var("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let p = dir.join("adb");
                if p.is_file() {
                    return p;
                }
            }
        }
        PathBuf::from("adb")
    }
}

fn new_adb_cmd() -> Command {
    let mut cmd = Command::new(resolve_adb_binary());
    // YoriCamera is strictly USB-only; disable ADB wireless mDNS discovery unless the user
    // explicitly configured `ADB_MDNS`, avoiding unnecessary Windows Firewall prompts.
    if std::env::var_os("ADB_MDNS").is_none() {
        cmd.env("ADB_MDNS", "0");
    }
    #[cfg(target_os = "windows")]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Downloads Google's official Android Platform-Tools ZIP and extracts it into
/// YoriCamera's managed local `platform-tools/` directory (zero manual install).
pub fn auto_install_platform_tools() -> Result<PathBuf, String> {
    let dest_dir = managed_platform_tools_dir()?;
    let parent_dir = dest_dir
        .parent()
        .ok_or_else(|| "インストール先親フォルダを特定できません".to_string())?;
    fs::create_dir_all(parent_dir)
        .map_err(|e| format!("フォルダ作成に失敗しました: {e}"))?;

    let agent = crate::http::build_agent()?;
    let resp = agent
        .get(PLATFORM_TOOLS_URL)
        .set("User-Agent", concat!("YoriCamera/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Google Platform-Tools のダウンロードに失敗しました: {e}"))?;

    let mut zip_bytes = Vec::with_capacity(8 * 1024 * 1024);
    resp.into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut zip_bytes)
        .map_err(|e| format!("ダウンロードの読み込みに失敗しました: {e}"))?;

    extract_platform_tools_zip(&zip_bytes, &dest_dir)?;

    let exe_name = if cfg!(target_os = "windows") {
        "adb.exe"
    } else {
        "adb"
    };
    let adb_path = dest_dir.join(exe_name);
    if !adb_path.is_file() {
        return Err("展開後のフォルダに adb が見つかりませんでした".to_string());
    }
    Ok(adb_path)
}

/// Safely extracts the `platform-tools/` entries from an official Platform-Tools ZIP into `dest_dir`.
pub fn extract_platform_tools_zip(zip_bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("ZIP の解析に失敗しました: {e}"))?;
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("展開先フォルダの作成に失敗しました: {e}"))?;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("ZIP エントリの読み込みに失敗しました: {e}"))?;
        let raw_name = entry.name().replace('\\', "/");
        let rel_str = raw_name
            .strip_prefix("platform-tools/")
            .unwrap_or(&raw_name);
        if rel_str.is_empty() {
            continue;
        }
        let rel_path = sanitize_relative_path(rel_str)
            .ok_or_else(|| format!("不正な ZIP パスを検出しました: {raw_name}"))?;
        let out_path = dest_dir.join(rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("ディレクトリ作成失敗: {e}"))?;
        } else {
            if let Some(p) = out_path.parent() {
                fs::create_dir_all(p)
                    .map_err(|e| format!("親ディレクトリ作成失敗: {e}"))?;
            }
            let mut out_file = fs::File::create(&out_path)
                .map_err(|e| format!("ファイル作成失敗 ({}): {e}", out_path.display()))?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("ファイル展開失敗 ({}): {e}", out_path.display()))?;

            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode));
                } else if out_path.file_name().and_then(|n| n.to_str()) == Some("adb") {
                    let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755));
                }
            }
        }
    }
    Ok(())
}

fn sanitize_relative_path(rel: &str) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        None
    } else {
        Some(clean)
    }
}

pub fn list_devices() -> Result<Vec<AdbDevice>, String> {
    let output = new_adb_cmd()
        .args(["devices", "-l"])
        .output()
        .map_err(|e| format!("adb が見つかりません ({e})"))?;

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

pub fn install_apk(serial: Option<&str>, apk_path: &Path) -> Result<(), String> {
    let mut cmd = new_adb_cmd();
    if let Some(s) = serial {
        cmd.args(["-s", s]);
    }
    let output = cmd
        .args(["install", "-r"])
        .arg(apk_path)
        .output()
        .map_err(|e| format!("adb install 実行失敗: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&output.stdout).trim().to_string();
        Err(if !err.is_empty() {
            err
        } else if !out.is_empty() {
            out
        } else {
            "APK インストールに失敗しました".to_string()
        })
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

    #[test]
    fn rejects_zip_slip_paths() {
        assert!(sanitize_relative_path("../evil.exe").is_none());
        assert!(sanitize_relative_path("/etc/passwd").is_none());
        assert_eq!(
            sanitize_relative_path("adb.exe"),
            Some(PathBuf::from("adb.exe"))
        );
        assert_eq!(
            sanitize_relative_path("sub/AdbWinApi.dll"),
            Some(PathBuf::from("sub/AdbWinApi.dll"))
        );
    }
}

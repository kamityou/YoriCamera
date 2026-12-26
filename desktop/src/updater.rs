use crate::adb;
use crate::http;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/kamityou/YoriCamera/releases?per_page=10";

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct UpdateInfo {
    pub tag: String,
    pub version: String,
    pub html_url: String,
    pub is_prerelease: bool,
    pub pc_asset: Option<ReleaseAsset>,
    pub apk_asset: Option<ReleaseAsset>,
    pub checksums_asset: Option<ReleaseAsset>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum ApplyOutcome {
    /// Windows `.exe` installer launched with `/S /RELAUNCH`; GUI should exit cleanly.
    InstallerLaunched,
    /// Updated on disk; user should restart YoriCamera.
    UpdatedRestartRequired(String),
}

pub fn parse_semver(tag: &str) -> Option<Version> {
    let trimmed = tag.trim().trim_start_matches(['v', 'V']);
    Version::parse(trimmed).ok()
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

pub fn parse_sha256sums(content: &str, filename: &str) -> Option<String> {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let name = name_raw.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> Result<(), String> {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let actual = format!("{:x}", hasher.finalize());
    if actual.eq_ignore_ascii_case(expected_hex.trim()) {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 検証に失敗しました (expected={}, actual={})",
            expected_hex.trim(),
            actual
        ))
    }
}

fn select_latest_update(
    releases: &[GithubRelease],
    current_version: &str,
    include_prerelease: bool,
    is_windows: bool,
) -> Option<UpdateInfo> {
    let cur_is_pre = parse_semver(current_version)
        .map(|v| !v.pre.is_empty())
        .unwrap_or(false);
    let allow_pre = include_prerelease || cur_is_pre;

    let mut best: Option<(Version, &GithubRelease)> = None;
    for rel in releases {
        if rel.draft || (rel.prerelease && !allow_pre) {
            continue;
        }
        let Some(ver) = parse_semver(&rel.tag_name) else {
            continue;
        };
        if !is_newer(current_version, &rel.tag_name) {
            continue;
        }
        if best.as_ref().is_none_or(|(b, _)| ver > *b) {
            best = Some((ver, rel));
        }
    }

    let (ver, rel) = best?;

    let pc_asset = if is_windows {
        rel.assets
            .iter()
            .find(|a| a.name.starts_with("YoriCamera-Setup-") && a.name.ends_with(".exe"))
            .or_else(|| {
                rel.assets
                    .iter()
                    .find(|a| a.name.contains("windows") && a.name.ends_with(".zip"))
            })
            .cloned()
    } else {
        rel.assets
            .iter()
            .find(|a| a.name.contains("linux") && a.name.ends_with(".tar.gz"))
            .cloned()
    };

    let apk_asset = rel
        .assets
        .iter()
        .find(|a| a.name.ends_with(".apk"))
        .cloned();

    let checksums_asset = rel
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .cloned();

    Some(UpdateInfo {
        tag: rel.tag_name.clone(),
        version: ver.to_string(),
        html_url: rel.html_url.clone(),
        is_prerelease: rel.prerelease,
        pc_asset,
        apk_asset,
        checksums_asset,
    })
}

pub fn check_for_updates(include_prerelease: bool) -> Result<Option<UpdateInfo>, String> {
    let agent = http::build_agent()?;
    let resp = agent
        .get(GITHUB_RELEASES_API)
        .set("User-Agent", concat!("YoriCamera/", env!("CARGO_PKG_VERSION")))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("更新確認に失敗しました: {e}"))?;

    let body = resp
        .into_string()
        .map_err(|e| format!("リリース情報の読み込みに失敗しました: {e}"))?;
    let releases: Vec<GithubRelease> = serde_json::from_str(&body)
        .map_err(|e| format!("リリース情報の解析に失敗しました: {e}"))?;

    Ok(select_latest_update(
        &releases,
        CURRENT_VERSION,
        include_prerelease,
        cfg!(target_os = "windows"),
    ))
}

fn download_bytes(url: &str, max_bytes: u64) -> Result<Vec<u8>, String> {
    let agent = http::build_agent()?;
    let resp = agent
        .get(url)
        .set("User-Agent", concat!("YoriCamera/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("ダウンロードに失敗しました: {e}"))?;

    let mut buf = Vec::new();
    resp.into_reader()
        .take(max_bytes)
        .read_to_end(&mut buf)
        .map_err(|e| format!("ダウンロード読み込みに失敗しました: {e}"))?;
    Ok(buf)
}

pub fn download_and_verify(
    asset: &ReleaseAsset,
    checksums: Option<&ReleaseAsset>,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
    let bytes = download_bytes(&asset.browser_download_url, 128 * 1024 * 1024)?;

    if let Some(sum_asset) = checksums {
        let sum_bytes = download_bytes(&sum_asset.browser_download_url, 256 * 1024)?;
        let sum_text = String::from_utf8_lossy(&sum_bytes);
        if let Some(expected) = parse_sha256sums(&sum_text, &asset.name) {
            verify_sha256(&bytes, &expected)?;
        }
    }

    let out_path = dest_dir.join(&asset.name);
    fs::write(&out_path, &bytes)
        .map_err(|e| format!("ファイル保存失敗 ({}): {e}", out_path.display()))?;
    Ok(out_path)
}

pub fn apply_pc_update(info: &UpdateInfo) -> Result<ApplyOutcome, String> {
    let asset = info
        .pc_asset
        .as_ref()
        .ok_or_else(|| format!("リリース {} にこの OS 用の更新ファイルがありません", info.tag))?;

    let tmp_dir = std::env::temp_dir().join("yoricamera-update");
    let downloaded = download_and_verify(asset, info.checksums_asset.as_ref(), &tmp_dir)?;

    #[cfg(target_os = "windows")]
    {
        if downloaded
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            launch_windows_installer(&downloaded, "/S /RELAUNCH")?;
            return Ok(ApplyOutcome::InstallerLaunched);
        }
        return Err(format!(
            "インストーラー形式 (.exe) ではありません。ブラウザから {} を開いて更新してください。",
            info.html_url
        ));
    }

    #[cfg(not(target_os = "windows"))]
    {
        let extract_dir = tmp_dir.join("extracted");
        let _ = fs::remove_dir_all(&extract_dir);
        fs::create_dir_all(&extract_dir).map_err(|e| format!("展開先作成失敗: {e}"))?;

        let status = std::process::Command::new("tar")
            .args(["-xzf"])
            .arg(&downloaded)
            .args(["-C"])
            .arg(&extract_dir)
            .status()
            .map_err(|e| format!("tar 展開失敗: {e}"))?;
        if !status.success() {
            return Err("更新アーカイブの展開に失敗しました".to_string());
        }

        let target_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .ok_or_else(|| "現在の実行ディレクトリを取得できません".to_string())?;

        for bin in ["yoricamera-gui", "yoricamera"] {
            let src = extract_dir.join(bin);
            if src.is_file() {
                let dst = target_dir.join(bin);
                let staging = target_dir.join(format!("{bin}.new"));
                fs::copy(&src, &staging)
                    .map_err(|e| format!("{bin} のコピーに失敗しました: {e}"))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = fs::set_permissions(&staging, fs::Permissions::from_mode(0o755));
                }
                fs::rename(&staging, &dst)
                    .map_err(|e| format!("{bin} の差し替えに失敗しました: {e}"))?;
            }
        }
        Ok(ApplyOutcome::UpdatedRestartRequired(format!(
            "{} へ更新しました。YoriCamera を再起動してください。",
            info.tag
        )))
    }
}

pub fn apply_android_apk_update(info: &UpdateInfo, serial: Option<&str>) -> Result<String, String> {
    let asset = info
        .apk_asset
        .as_ref()
        .ok_or_else(|| format!("リリース {} に Android APK が含まれていません", info.tag))?;

    let tmp_dir = std::env::temp_dir().join("yoricamera-update");
    let apk_path = download_and_verify(asset, info.checksums_asset.as_ref(), &tmp_dir)?;
    adb::install_apk(serial, &apk_path)?;
    Ok(format!("Android アプリを {} へ更新しました", info.tag))
}

#[cfg(target_os = "windows")]
fn launch_windows_installer(exe_path: &Path, params: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn to_wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let op = to_wide(OsStr::new("open"));
    let file = to_wide(exe_path.as_os_str());
    let args = to_wide(OsStr::new(params));

    let ret = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            args.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (ret as isize) <= 32 {
        return Err(format!(
            "インストーラーの起動に失敗しました (code={})",
            ret as isize
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_including_prereleases() {
        assert!(is_newer("0.2.0-alpha.1", "v0.2.0"));
        assert!(is_newer("0.2.0-alpha.1", "v0.2.1"));
        assert!(is_newer("0.2.0", "v0.2.1"));
        assert!(!is_newer("0.2.1", "v0.2.1"));
        assert!(!is_newer("0.2.1", "v0.2.0-alpha.1"));
    }

    #[test]
    fn parses_and_verifies_sha256sums() {
        let data = b"yoricamera-update-test";
        let mut h = Sha256::new();
        h.update(data);
        let digest = format!("{:x}", h.finalize());

        let sums = format!(
            "{digest}  YoriCamera-Setup-v0.2.1-x86_64.exe\n\
             0000000000000000000000000000000000000000000000000000000000000000  other.zip\n"
        );
        let parsed = parse_sha256sums(&sums, "YoriCamera-Setup-v0.2.1-x86_64.exe").unwrap();
        assert_eq!(parsed, digest);
        assert!(verify_sha256(data, &parsed).is_ok());
        assert!(verify_sha256(b"tampered", &parsed).is_err());
    }

    #[test]
    fn selects_windows_exe_installer_over_zip() {
        let releases = vec![GithubRelease {
            tag_name: "v0.2.1".to_string(),
            html_url: "https://github.com/kamityou/YoriCamera/releases/tag/v0.2.1".to_string(),
            body: String::new(),
            draft: false,
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: "YoriCamera-v0.2.1-windows-x86_64.zip".to_string(),
                    browser_download_url: "https://example.invalid/win.zip".to_string(),
                    size: 100,
                },
                ReleaseAsset {
                    name: "YoriCamera-Setup-v0.2.1-x86_64.exe".to_string(),
                    browser_download_url: "https://example.invalid/setup.exe".to_string(),
                    size: 200,
                },
                ReleaseAsset {
                    name: "YoriCamera-v0.2.1-android-debug.apk".to_string(),
                    browser_download_url: "https://example.invalid/app.apk".to_string(),
                    size: 300,
                },
                ReleaseAsset {
                    name: "SHA256SUMS.txt".to_string(),
                    browser_download_url: "https://example.invalid/SHA256SUMS.txt".to_string(),
                    size: 50,
                },
            ],
        }];

        let info = select_latest_update(&releases, "0.2.0", false, true).unwrap();
        assert_eq!(info.tag, "v0.2.1");
        assert_eq!(
            info.pc_asset.unwrap().name,
            "YoriCamera-Setup-v0.2.1-x86_64.exe"
        );
        assert_eq!(
            info.apk_asset.unwrap().name,
            "YoriCamera-v0.2.1-android-debug.apk"
        );
    }
}

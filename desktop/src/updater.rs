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
    pub package_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
enum PlatformTarget {
    Windows,
    LinuxDeb { distro_hint: Option<String> },
    LinuxPacman,
    LinuxTarball,
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
fn parse_deb_distro_hint(os_release: &str) -> Option<String> {
    let mut id = None::<String>;
    let mut version_id = None::<String>;
    let mut ubuntu_codename = None::<String>;

    for line in os_release.lines() {
        let trimmed = line.trim();
        let Some((k, v)) = trimmed.split_once('=') else {
            continue;
        };
        let val = v.trim().trim_matches('"').trim_matches('\'').to_ascii_lowercase();
        match k {
            "ID" => id = Some(val),
            "VERSION_ID" => version_id = Some(val),
            "UBUNTU_CODENAME" => ubuntu_codename = Some(val),
            _ => {}
        }
    }

    let id_str = id.as_deref()?;
    let ver_digits: String = version_id
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();

    if id_str == "debian" && !ver_digits.is_empty() {
        return Some(format!("debian{ver_digits}"));
    }
    if id_str == "ubuntu" && !ver_digits.is_empty() {
        return Some(format!("ubuntu{ver_digits}"));
    }
    if let Some(code) = ubuntu_codename.as_deref() {
        if code == "noble" {
            return Some("ubuntu2404".to_string());
        }
    }
    None
}

fn detect_platform_target() -> PlatformTarget {
    #[cfg(target_os = "windows")]
    {
        PlatformTarget::Windows
    }
    #[cfg(not(target_os = "windows"))]
    {
        let exe = std::env::current_exe().ok();
        let is_system_path = exe.as_ref().is_some_and(|p| {
            p.starts_with("/usr/bin") || p.starts_with("/usr/sbin") || p.starts_with("/opt/")
        });

        if let Some(ref exe_path) = exe {
            if std::process::Command::new("dpkg-query")
                .args(["-S"])
                .arg(exe_path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                let hint = fs::read_to_string("/etc/os-release")
                    .ok()
                    .and_then(|s| parse_deb_distro_hint(&s));
                return PlatformTarget::LinuxDeb { distro_hint: hint };
            }

            if std::process::Command::new("pacman")
                .args(["-Qo"])
                .arg(exe_path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
            {
                return PlatformTarget::LinuxPacman;
            }
        }

        if is_system_path {
            if Path::new("/etc/arch-release").exists() {
                return PlatformTarget::LinuxPacman;
            }
            if Path::new("/etc/debian_version").exists() {
                let hint = fs::read_to_string("/etc/os-release")
                    .ok()
                    .and_then(|s| parse_deb_distro_hint(&s));
                return PlatformTarget::LinuxDeb { distro_hint: hint };
            }
        }

        PlatformTarget::LinuxTarball
    }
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

fn select_deb_asset<'a>(
    assets: &'a [ReleaseAsset],
    distro_hint: Option<&str>,
) -> Option<&'a ReleaseAsset> {
    let deb_assets: Vec<&ReleaseAsset> = assets
        .iter()
        .filter(|a| a.name.ends_with(".deb") && a.name.contains("amd64"))
        .collect();
    if let Some(hint) = distro_hint {
        if let Some(exact) = deb_assets.iter().find(|a| a.name.contains(hint)) {
            return Some(*exact);
        }
    }
    deb_assets.into_iter().next()
}

fn select_latest_update(
    releases: &[GithubRelease],
    current_version: &str,
    include_prerelease: bool,
    target: &PlatformTarget,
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

    let (pc_asset, package_hint) = match target {
        PlatformTarget::Windows => {
            let asset = rel
                .assets
                .iter()
                .find(|a| a.name.starts_with("YoriCamera-Setup-") && a.name.ends_with(".exe"))
                .or_else(|| {
                    rel.assets
                        .iter()
                        .find(|a| a.name.contains("windows") && a.name.ends_with(".zip"))
                })
                .cloned();
            (asset, None)
        }
        PlatformTarget::LinuxDeb { distro_hint } => {
            let asset = select_deb_asset(&rel.assets, distro_hint.as_deref()).cloned();
            let hint = if asset.is_none() {
                Some("対応する .deb がまだ公開されていません（GitHub Releases をご確認ください）".to_string())
            } else {
                None
            };
            (asset, hint)
        }
        PlatformTarget::LinuxPacman => (
            None,
            Some("pacman / AUR で更新してください（例: yay -Syu yoricamera / makepkg -si）".to_string()),
        ),
        PlatformTarget::LinuxTarball => {
            let asset = rel
                .assets
                .iter()
                .find(|a| a.name.contains("linux") && a.name.ends_with(".tar.gz"))
                .cloned();
            (asset, None)
        }
    };

    let apk_asset = rel
        .assets
        .iter()
        .find(|a| {
            a.name.ends_with(".apk") && !a.name.to_ascii_lowercase().contains("debug")
        })
        .or_else(|| rel.assets.iter().find(|a| a.name.ends_with(".apk")))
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
        package_hint,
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

    let target = detect_platform_target();
    Ok(select_latest_update(
        &releases,
        CURRENT_VERSION,
        include_prerelease,
        &target,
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

pub fn sanitize_asset_filename(name: &str) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('.')
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        return Err(format!("不正なアセットファイル名です: {name}"));
    }
    let mut comps = Path::new(trimmed).components();
    match (comps.next(), comps.next()) {
        (Some(std::path::Component::Normal(_)), None) => Ok(trimmed.to_string()),
        _ => Err(format!("不正なアセットファイル名です: {name}")),
    }
}

pub fn verify_required_checksum(
    bytes: &[u8],
    asset_name: &str,
    checksums_text: Option<&str>,
) -> Result<(), String> {
    let sum_text = checksums_text.ok_or_else(|| {
        "このリリースには SHA256SUMS.txt が含まれていないため安全上アップデートを中止しました"
            .to_string()
    })?;
    let expected = parse_sha256sums(sum_text, asset_name).ok_or_else(|| {
        format!(
            "SHA256SUMS.txt に {asset_name} のチェックサムが記載されていないためアップデートを中止しました"
        )
    })?;
    verify_sha256(bytes, &expected)
}

fn prepare_private_update_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|p| p.join("YoriCamera").join("update"))
        .unwrap_or_else(|| std::env::temp_dir().join("YoriCamera-update"));

    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|h| h.join(".cache"))
        })
        .map(|p| p.join("yoricamera").join("update"))
        .unwrap_or_else(|| std::env::temp_dir().join(format!("yoricamera-update-{}", std::process::id())));

    fs::create_dir_all(&base).map_err(|e| format!("更新作業フォルダ作成失敗: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&base, fs::Permissions::from_mode(0o700));
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let run_dir = base.join(format!("run-{}-{ts}", std::process::id()));
    fs::create_dir_all(&run_dir).map_err(|e| format!("更新一時フォルダ作成失敗: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&run_dir, fs::Permissions::from_mode(0o700));
    }
    Ok(run_dir)
}

pub fn download_and_verify(
    asset: &ReleaseAsset,
    checksums: Option<&ReleaseAsset>,
    dest_dir: &Path,
) -> Result<PathBuf, String> {
    let safe_name = sanitize_asset_filename(&asset.name)?;
    let sum_asset = checksums.ok_or_else(|| {
        "このリリースには SHA256SUMS.txt が含まれていないため安全上アップデートを中止しました"
            .to_string()
    })?;

    fs::create_dir_all(dest_dir).map_err(|e| format!("一時フォルダ作成失敗: {e}"))?;
    let sum_bytes = download_bytes(&sum_asset.browser_download_url, 256 * 1024)?;
    let sum_text = String::from_utf8_lossy(&sum_bytes);
    let bytes = download_bytes(&asset.browser_download_url, 128 * 1024 * 1024)?;

    verify_required_checksum(&bytes, &safe_name, Some(&sum_text))?;

    let out_path = dest_dir.join(&safe_name);
    fs::write(&out_path, &bytes)
        .map_err(|e| format!("ファイル保存失敗 ({}): {e}", out_path.display()))?;
    Ok(out_path)
}

pub fn apply_pc_update(info: &UpdateInfo) -> Result<ApplyOutcome, String> {
    let asset = info
        .pc_asset
        .as_ref()
        .ok_or_else(|| format!("リリース {} にこの OS 用の更新ファイルがありません", info.tag))?;

    let tmp_dir = prepare_private_update_dir()?;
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
        if downloaded
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("deb"))
        {
            let output = std::process::Command::new("pkexec")
                .args(["apt-get", "install", "-y"])
                .arg(&downloaded)
                .output()
                .map_err(|e| {
                    format!(
                        "pkexec / apt-get の起動に失敗しました ({e})。手動で `sudo apt install {}` を実行してください。",
                        downloaded.display()
                    )
                })?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let detail = stderr.trim();
                return Err(if detail.is_empty() {
                    format!(
                        "apt での更新がキャンセルまたは失敗しました (code={:?})",
                        output.status.code()
                    )
                } else {
                    format!("apt での更新に失敗しました: {detail}")
                });
            }
            return Ok(ApplyOutcome::UpdatedRestartRequired(format!(
                "{} を apt で更新しました。YoriCamera を再起動してください。",
                info.tag
            )));
        }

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

    let tmp_dir = prepare_private_update_dir()?;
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

        let info =
            select_latest_update(&releases, "0.2.0", false, &PlatformTarget::Windows).unwrap();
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

    #[test]
    fn parses_os_release_for_debian_and_ubuntu() {
        let deb13 = "PRETTY_NAME=\"Debian GNU/Linux 13 (trixie)\"\nID=debian\nVERSION_ID=\"13\"\n";
        assert_eq!(parse_deb_distro_hint(deb13).as_deref(), Some("debian13"));

        let ubu2404 = "NAME=\"Ubuntu\"\nID=ubuntu\nVERSION_ID=\"24.04\"\n";
        assert_eq!(
            parse_deb_distro_hint(ubu2404).as_deref(),
            Some("ubuntu2404")
        );

        let mint = "ID=linuxmint\nVERSION_ID=\"22\"\nUBUNTU_CODENAME=noble\n";
        assert_eq!(parse_deb_distro_hint(mint).as_deref(), Some("ubuntu2404"));
    }

    #[test]
    fn selects_matching_deb_and_guides_pacman_users() {
        let releases = vec![GithubRelease {
            tag_name: "v0.2.3".to_string(),
            html_url: "https://github.com/kamityou/YoriCamera/releases/tag/v0.2.3".to_string(),
            body: String::new(),
            draft: false,
            prerelease: false,
            assets: vec![
                ReleaseAsset {
                    name: "yoricamera_0.2.3_debian13_amd64.deb".to_string(),
                    browser_download_url: "https://example.invalid/deb13.deb".to_string(),
                    size: 100,
                },
                ReleaseAsset {
                    name: "yoricamera_0.2.3_ubuntu2404_amd64.deb".to_string(),
                    browser_download_url: "https://example.invalid/ubu2404.deb".to_string(),
                    size: 100,
                },
                ReleaseAsset {
                    name: "YoriCamera-v0.2.3-linux-x86_64.tar.gz".to_string(),
                    browser_download_url: "https://example.invalid/linux.tar.gz".to_string(),
                    size: 100,
                },
                ReleaseAsset {
                    name: "YoriCamera-v0.2.3-android-debug.apk".to_string(),
                    browser_download_url: "https://example.invalid/app-debug.apk".to_string(),
                    size: 200,
                },
                ReleaseAsset {
                    name: "YoriCamera-v0.2.3-android.apk".to_string(),
                    browser_download_url: "https://example.invalid/app.apk".to_string(),
                    size: 200,
                },
            ],
        }];

        let deb13 = select_latest_update(
            &releases,
            "0.2.2",
            false,
            &PlatformTarget::LinuxDeb {
                distro_hint: Some("debian13".to_string()),
            },
        )
        .unwrap();
        assert_eq!(
            deb13.pc_asset.unwrap().name,
            "yoricamera_0.2.3_debian13_amd64.deb"
        );
        assert!(deb13.package_hint.is_none());

        let ubu = select_latest_update(
            &releases,
            "0.2.2",
            false,
            &PlatformTarget::LinuxDeb {
                distro_hint: Some("ubuntu2404".to_string()),
            },
        )
        .unwrap();
        assert_eq!(
            ubu.pc_asset.unwrap().name,
            "yoricamera_0.2.3_ubuntu2404_amd64.deb"
        );

        let arch =
            select_latest_update(&releases, "0.2.2", false, &PlatformTarget::LinuxPacman).unwrap();
        assert!(arch.pc_asset.is_none());
        assert_eq!(
            arch.apk_asset.unwrap().name,
            "YoriCamera-v0.2.3-android.apk"
        );
        assert!(arch.package_hint.unwrap().contains("pacman"));
    }

    #[test]
    fn sanitizes_asset_filenames_and_blocks_traversal() {
        assert_eq!(
            sanitize_asset_filename("YoriCamera-Setup-v0.2.2-x86_64.exe").unwrap(),
            "YoriCamera-Setup-v0.2.2-x86_64.exe"
        );
        assert!(sanitize_asset_filename("../evil.exe").is_err());
        assert!(sanitize_asset_filename("sub/file.deb").is_err());
        assert!(sanitize_asset_filename(r"sub\file.exe").is_err());
        assert!(sanitize_asset_filename(".hidden").is_err());
        assert!(sanitize_asset_filename("").is_err());
    }

    #[test]
    fn checksum_verification_fails_closed_when_missing() {
        let data = b"yoricamera-payload";
        let mut h = Sha256::new();
        h.update(data);
        let digest = format!("{:x}", h.finalize());

        // Missing SHA256SUMS.txt -> must fail closed
        assert!(verify_required_checksum(data, "app.deb", None).is_err());
        // SHA256SUMS.txt present but missing target entry -> must fail closed
        let other = format!("{digest}  other.deb\n");
        assert!(verify_required_checksum(data, "app.deb", Some(&other)).is_err());
        // Matching entry -> passes
        let matching = format!("{digest}  app.deb\n");
        assert!(verify_required_checksum(data, "app.deb", Some(&matching)).is_ok());
    }
}

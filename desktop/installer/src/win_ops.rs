#![cfg(target_os = "windows")]

use crate::payload;
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{BOOL, E_FAIL, S_OK};
use windows_sys::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT, MOVEFILE_REPLACE_EXISTING,
};
use windows_sys::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW, HKEY, HKEY_LOCAL_MACHINE,
    KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PLATFORM_TOOLS_WIN_URL: &str =
    "https://dl.google.com/android/repository/platform-tools-latest-windows.zip";
const UNINSTALL_REG_SUBKEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\YoriCamera";

pub fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub fn path_to_wide(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

pub fn default_install_dir() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("YoriCamera")
}

pub fn start_menu_dir() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    base.join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("YoriCamera")
}

pub fn public_desktop_lnk() -> PathBuf {
    let base = std::env::var_os("PUBLIC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Users\Public"));
    base.join("Desktop").join("YoriCamera.lnk")
}

pub fn stop_running_processes() {
    for img in ["yoricamera-gui.exe", "yoricamera.exe"] {
        let _ = Command::new("taskkill.exe")
            .args(["/F", "/IM", img])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    std::thread::sleep(std::time::Duration::from_millis(350));
}

/// Stops Windows Camera Frame Server (`FrameServer`) so it unloads any previously mapped
/// `YoriCameraVcam.dll` InprocServer32 COM DLL. Always pair with `start_frame_server()`
/// after updating and registering `YoriCameraVcam.dll`.
pub fn stop_frame_server() {
    let _ = Command::new("sc.exe")
        .args(["stop", "FrameServer"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    // Wait up to ~3 seconds for svchost to unload YoriCameraVcam.dll cleanly
    for _ in 0..15 {
        let out = Command::new("sc.exe")
            .args(["query", "FrameServer"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            if text.contains("STOPPED") {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Ensures Windows Camera Frame Server services (`FrameServerMonitor` and `FrameServer`)
/// are running after installing/registering `YoriCameraVcam.dll`, preventing `MF_E_INVALIDREQUEST`
/// (`0xC00D36B2`) when `IMFVirtualCamera::Start()` runs immediately after installation.
pub fn start_frame_server() {
    for svc in ["FrameServerMonitor", "FrameServer"] {
        let _ = Command::new("sc.exe")
            .args(["start", svc])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    for _ in 0..15 {
        let out = Command::new("sc.exe")
            .args(["query", "FrameServer"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            if text.contains("RUNNING") {
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Grants Read & Execute permissions on `YoriCameraVcam.dll` to LOCAL SERVICE (`S-1-5-19`),
/// ALL APPLICATION PACKAGES (`S-1-15-2-1`), and Users (`S-1-5-32-545`) so Session-0
/// `FrameServer` / `FrameServerMonitor` can always load the COM DLL.
pub fn ensure_dll_permissions(dll_path: &Path) {
    let _ = Command::new("icacls.exe")
        .arg(dll_path)
        .args([
            "/grant",
            "*S-1-5-19:RX",
            "/grant",
            "*S-1-15-2-1:RX",
            "/grant",
            "*S-1-5-32-545:RX",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Best-effort cleanup of `.old.<pid>.<n>` backup files left over from prior locked-DLL upgrades.
pub fn cleanup_stale_old_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().contains(".old.") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

static OLD_COUNTER: AtomicU32 = AtomicU32::new(1);

fn make_old_backup_path(path: &Path) -> PathBuf {
    let pid = std::process::id();
    let seq = OLD_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut os = path.as_os_str().to_os_string();
    os.push(format!(".old.{pid}.{seq}"));
    PathBuf::from(os)
}

/// Writes `data` to `out_path`, safely handling `ERROR_SHARING_VIOLATION` (os error 32) when
/// Windows `FrameServer` or another process still holds a DLL/EXE mapped in memory:
/// 1. Attempts direct write.
/// 2. Stops `FrameServer` and retries direct write.
/// 3. Falls back to NTFS atomic rename-aside (`MoveFileExW` to `.old.<pid>.<n>` +
///    `MOVEFILE_DELAY_UNTIL_REBOOT`), which succeeds even on actively loaded DLLs, then writes fresh file.
pub fn write_file_replacing_locked(out_path: &Path, data: &[u8]) -> Result<bool, String> {
    if fs::write(out_path, data).is_ok() {
        return Ok(false);
    }

    // Retry after stopping FrameServer & YoriCamera processes
    stop_running_processes();
    stop_frame_server();
    for _ in 0..3 {
        if fs::write(out_path, data).is_ok() {
            return Ok(false);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }

    // Rename-aside fallback (NTFS allows renaming mapped DLLs/EXEs in-place)
    if out_path.exists() {
        let backup = make_old_backup_path(out_path);
        let w_src = path_to_wide(out_path);
        let w_dst = path_to_wide(&backup);
        let moved = unsafe { MoveFileExW(w_src.as_ptr(), w_dst.as_ptr(), MOVEFILE_REPLACE_EXISTING) };
        if moved != 0 {
            unsafe {
                MoveFileExW(w_dst.as_ptr(), ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
            }
            fs::write(out_path, data).map_err(|e| {
                format!(
                    "ロック回避後のファイル書き込みに失敗しました ({}): {e}",
                    out_path.display()
                )
            })?;
            return Ok(true);
        }
    }

    fs::write(out_path, data)
        .map(|()| false)
        .map_err(|e| format!("ファイル書き込み失敗 ({}): {e}", out_path.display()))
}

pub fn delete_file_or_schedule_reboot(path: &Path) {
    if !path.exists() {
        return;
    }
    if fs::remove_file(path).is_ok() {
        return;
    }
    let backup = make_old_backup_path(path);
    let w_src = path_to_wide(path);
    let w_dst = path_to_wide(&backup);
    unsafe {
        if MoveFileExW(w_src.as_ptr(), w_dst.as_ptr(), MOVEFILE_REPLACE_EXISTING) != 0 {
            MoveFileExW(w_dst.as_ptr(), ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        } else {
            MoveFileExW(w_src.as_ptr(), ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
}

pub fn register_vcam_dll(dll_path: &Path) -> Result<(), String> {
    ensure_dll_permissions(dll_path);
    let regsvr = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("regsvr32.exe");
    let out = Command::new(&regsvr)
        .arg("/s")
        .arg(dll_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("regsvr32 実行に失敗しました: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "仮想カメラ DLL の登録に失敗しました (code={:?})",
            out.status.code()
        ))
    }
}

pub fn unregister_vcam_dll(dll_path: &Path) {
    if dll_path.is_file() {
        let _ = Command::new("regsvr32.exe")
            .args(["/u", "/s"])
            .arg(dll_path)
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

pub fn has_existing_adb(install_dir: &Path) -> bool {
    if install_dir.join("platform-tools").join("adb.exe").is_file()
        || install_dir.join("adb.exe").is_file()
    {
        return true;
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.join("adb.exe").is_file() {
                return true;
            }
        }
    }
    for fixed in [
        r"C:\ADB\adb.exe",
        r"C:\platform-tools\adb.exe",
        r"C:\Android\platform-tools\adb.exe",
    ] {
        if Path::new(fixed).is_file() {
            return true;
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let ld = PathBuf::from(local);
        if ld.join("YoriCamera").join("platform-tools").join("adb.exe").is_file()
            || ld
                .join("Android")
                .join("Sdk")
                .join("platform-tools")
                .join("adb.exe")
                .is_file()
        {
            return true;
        }
        let winget = ld.join("Microsoft").join("WinGet").join("Packages");
        if let Ok(entries) = fs::read_dir(winget) {
            for e in entries.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .starts_with("Google.PlatformTools")
                    && e.path().join("platform-tools").join("adb.exe").is_file()
                {
                    return true;
                }
            }
        }
    }
    false
}

pub fn download_and_install_adb(install_dir: &Path) -> Result<PathBuf, String> {
    let tls = native_tls::TlsConnector::new()
        .map_err(|e| format!("Windows TLS (SChannel) 初期化失敗: {e}"))?;
    let agent = ureq::AgentBuilder::new()
        .tls_connector(std::sync::Arc::new(tls))
        .timeout_connect(std::time::Duration::from_secs(15))
        .timeout_read(std::time::Duration::from_secs(60))
        .build();
    let resp = agent
        .get(PLATFORM_TOOLS_WIN_URL)
        .set("User-Agent", concat!("YoriCamera-Setup/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Google Platform-Tools の取得に失敗しました: {e}"))?;

    let mut zip_bytes = Vec::with_capacity(8 * 1024 * 1024);
    resp.into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut zip_bytes)
        .map_err(|e| format!("Platform-Tools の読み込みに失敗しました: {e}"))?;

    let dest = install_dir.join("platform-tools");
    payload::extract_zip_to_dir(&zip_bytes, &dest, Some("platform-tools/"))?;
    let adb_exe = dest.join("adb.exe");
    if !adb_exe.is_file() {
        return Err("展開後に adb.exe が見つかりませんでした".to_string());
    }
    Ok(adb_exe)
}

// ---- Exact Win32 COM IShellLinkW + IPersistFile vtables (verified from MinGW shobjidl.h / objidl.h) ----

const CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x00021401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x000214F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[repr(C)]
struct IShellLinkWVtbl {
    query_interface: unsafe extern "system" fn(*mut IShellLinkW, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IShellLinkW) -> u32,
    release: unsafe extern "system" fn(*mut IShellLinkW) -> u32,
    get_path: *const c_void,
    get_id_list: *const c_void,
    set_id_list: *const c_void,
    get_description: *const c_void,
    set_description: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> i32,
    get_working_directory: *const c_void,
    set_working_directory: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> i32,
    get_arguments: *const c_void,
    set_arguments: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> i32,
    get_hotkey: *const c_void,
    set_hotkey: *const c_void,
    get_show_cmd: *const c_void,
    set_show_cmd: *const c_void,
    get_icon_location: *const c_void,
    set_icon_location: unsafe extern "system" fn(*mut IShellLinkW, *const u16, i32) -> i32,
    set_relative_path: *const c_void,
    resolve: *const c_void,
    set_path: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> i32,
}

#[repr(C)]
struct IShellLinkW {
    vtbl: *const IShellLinkWVtbl,
}

#[repr(C)]
struct IPersistFileVtbl {
    query_interface: unsafe extern "system" fn(*mut IPersistFile, *const GUID, *mut *mut c_void) -> i32,
    add_ref: unsafe extern "system" fn(*mut IPersistFile) -> u32,
    release: unsafe extern "system" fn(*mut IPersistFile) -> u32,
    get_class_id: *const c_void,
    is_dirty: *const c_void,
    load: *const c_void,
    save: unsafe extern "system" fn(*mut IPersistFile, *const u16, BOOL) -> i32,
    save_completed: *const c_void,
    get_cur_file: *const c_void,
}

#[repr(C)]
struct IPersistFile {
    vtbl: *const IPersistFileVtbl,
}

pub fn create_shortcut(
    lnk_path: &Path,
    target: &Path,
    args: &str,
    working_dir: &Path,
    icon_path: &Path,
    description: &str,
) -> Result<(), String> {
    if let Some(parent) = lnk_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("ショートカット用フォルダ作成失敗: {e}"))?;
    }

    unsafe {
        let hr_init = CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let com_owned = hr_init == S_OK || hr_init == 1;

        let mut link_ptr: *mut c_void = ptr::null_mut();
        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_ISHELL_LINK_W,
            &mut link_ptr,
        );
        if hr < 0 || link_ptr.is_null() {
            if com_owned {
                CoUninitialize();
            }
            return Err(format!("CoCreateInstance(ShellLink) failed: 0x{hr:08X}"));
        }

        let link = link_ptr as *mut IShellLinkW;
        let vt = &*(*link).vtbl;

        let w_target = path_to_wide(target);
        let w_dir = path_to_wide(working_dir);
        let w_icon = path_to_wide(icon_path);
        let w_desc = to_wide(description);
        let w_args = to_wide(args);

        let _ = (vt.set_path)(link, w_target.as_ptr());
        let _ = (vt.set_working_directory)(link, w_dir.as_ptr());
        let _ = (vt.set_icon_location)(link, w_icon.as_ptr(), 0);
        let _ = (vt.set_description)(link, w_desc.as_ptr());
        if !args.is_empty() {
            let _ = (vt.set_arguments)(link, w_args.as_ptr());
        }

        let mut pf_ptr: *mut c_void = ptr::null_mut();
        let hr_qi = (vt.query_interface)(link, &IID_IPERSIST_FILE, &mut pf_ptr);
        let save_hr = if hr_qi >= 0 && !pf_ptr.is_null() {
            let pf = pf_ptr as *mut IPersistFile;
            let pvt = &*(*pf).vtbl;
            let w_lnk = path_to_wide(lnk_path);
            let h = (pvt.save)(pf, w_lnk.as_ptr(), 1);
            (pvt.release)(pf);
            h
        } else {
            E_FAIL
        };

        (vt.release)(link);
        if com_owned {
            CoUninitialize();
        }

        if save_hr < 0 {
            return Err(format!(
                "ショートカット保存失敗 ({}): 0x{save_hr:08X}",
                lnk_path.display()
            ));
        }
    }
    Ok(())
}

fn reg_set_sz(hkey: HKEY, name: &str, value: &str) {
    let w_name = to_wide(name);
    let w_val = to_wide(value);
    unsafe {
        RegSetValueExW(
            hkey,
            w_name.as_ptr(),
            0,
            REG_SZ,
            w_val.as_ptr() as *const u8,
            (w_val.len() * 2) as u32,
        );
    }
}

fn reg_set_dword(hkey: HKEY, name: &str, value: u32) {
    let w_name = to_wide(name);
    let bytes = value.to_le_bytes();
    unsafe {
        RegSetValueExW(
            hkey,
            w_name.as_ptr(),
            0,
            REG_DWORD,
            bytes.as_ptr(),
            bytes.len() as u32,
        );
    }
}

pub fn write_uninstall_registry(
    install_dir: &Path,
    uninstaller_exe: &Path,
    gui_exe: &Path,
    version: &str,
    estimated_kb: u32,
) -> Result<(), String> {
    let subkey = to_wide(UNINSTALL_REG_SUBKEY);
    let mut hkey: HKEY = ptr::null_mut();
    let rc = unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            ptr::null(),
            &mut hkey,
            ptr::null_mut(),
        )
    };
    if rc != 0 {
        return Err(format!("アンインストール情報のレジストリ登録失敗 (code={rc})"));
    }

    reg_set_sz(hkey, "DisplayName", "YoriCamera");
    reg_set_sz(hkey, "DisplayVersion", version);
    reg_set_sz(hkey, "Publisher", "YoriCamera");
    reg_set_sz(hkey, "DisplayIcon", &format!("{},0", gui_exe.display()));
    reg_set_sz(hkey, "InstallLocation", &install_dir.display().to_string());
    reg_set_sz(
        hkey,
        "UninstallString",
        &format!("\"{}\" /UNINSTALL", uninstaller_exe.display()),
    );
    reg_set_sz(
        hkey,
        "QuietUninstallString",
        &format!("\"{}\" /UNINSTALL /S", uninstaller_exe.display()),
    );
    reg_set_sz(
        hkey,
        "URLInfoAbout",
        "https://github.com/kamityou/YoriCamera",
    );
    reg_set_dword(hkey, "NoModify", 1);
    reg_set_dword(hkey, "NoRepair", 1);
    reg_set_dword(hkey, "EstimatedSize", estimated_kb);

    unsafe {
        RegCloseKey(hkey);
    }
    Ok(())
}

pub fn remove_uninstall_registry() {
    let subkey = to_wide(UNINSTALL_REG_SUBKEY);
    unsafe {
        let _ = RegDeleteTreeW(HKEY_LOCAL_MACHINE, subkey.as_ptr());
    }
}

/// Launches `yoricamera-gui.exe` via `explorer.exe` so it runs under the desktop user's
/// standard (non-elevated) token even when spawned from an elevated installer.
pub fn launch_unelevated_gui(gui_exe: &Path) {
    let _ = Command::new("explorer.exe").arg(gui_exe).spawn();
}

pub fn schedule_cleanup_dir(install_dir: &Path) {
    let cmd = format!(
        "ping 127.0.0.1 -n 3 > nul & rd /S /Q \"{}\"",
        install_dir.display()
    );
    let _ = Command::new("cmd.exe")
        .args(["/C", &cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

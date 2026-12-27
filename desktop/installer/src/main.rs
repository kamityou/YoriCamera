#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod payload;
#[cfg(target_os = "windows")]
mod win_ops;

#[cfg(not(target_os = "windows"))]
fn main() {
    eprintln!("yoricamera-setup is a Windows 11 installer binary.");
}

#[cfg(target_os = "windows")]
fn main() {
    win_main::run();
}

#[cfg(target_os = "windows")]
mod win_main {
    use crate::payload;
    use crate::win_ops::{self, to_wide};
    use std::fs;
    use std::path::PathBuf;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateFontW, DeleteObject, GetStockObject, HFONT, COLOR_WINDOW, DEFAULT_CHARSET,
        DEFAULT_GUI_FONT, FW_BOLD, FW_NORMAL, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY, DEFAULT_PITCH, FF_DONTCARE,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::{
        InitCommonControlsEx, INITCOMMONCONTROLSEX, ICC_PROGRESS_CLASS, PBM_SETPOS, PBM_SETRANGE,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetSystemMetrics, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW, PostQuitMessage,
        RegisterClassExW, SendMessageW, SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK,
        BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CS_HREDRAW, CS_VREDRAW,
        CW_USEDEFAULT, IDC_ARROW, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK,
        MB_YESNO, MSG, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY,
        WM_SETFONT, WNDCLASSEXW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP,
        WS_VISIBLE,
    };

    const SS_LEFT: u32 = 0x0000_0000;

    const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

    const ID_CHK_DESKTOP: usize = 101;
    const ID_CHK_ADB: usize = 102;
    const ID_CHK_LAUNCH: usize = 103;
    const ID_BTN_INSTALL: usize = 201;
    const ID_BTN_CLOSE: usize = 202;

    const WM_SETUP_PROGRESS: u32 = WM_APP + 1;
    const WM_SETUP_DONE: u32 = WM_APP + 2;
    const BST_CHECKED: usize = 1;

    struct UiHandles {
        hwnd_status: isize,
        hwnd_progress: isize,
        hwnd_chk_desktop: isize,
        hwnd_chk_adb: isize,
        hwnd_chk_launch: isize,
        hwnd_btn_install: isize,
        hwnd_btn_close: isize,
        font_title: isize,
        font_body: isize,
    }

    static UI: OnceLock<UiHandles> = OnceLock::new();
    static STATUS_MSG: OnceLock<Mutex<String>> = OnceLock::new();
    static INSTALL_RUNNING: AtomicBool = AtomicBool::new(false);
    static INSTALL_FINISHED: AtomicBool = AtomicBool::new(false);
    static INSTALL_OK: AtomicBool = AtomicBool::new(false);
    static GUI_LAUNCHED: AtomicBool = AtomicBool::new(false);

    struct InstallOptions {
        install_dir: PathBuf,
        create_desktop_shortcut: bool,
        auto_setup_adb: bool,
    }

    struct InstallSummary {
        gui_exe: PathBuf,
        adb_note: Option<String>,
    }

    pub fn run() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let silent = args.iter().any(|a| a.eq_ignore_ascii_case("/S"));
        let relaunch = args.iter().any(|a| a.eq_ignore_ascii_case("/RELAUNCH"));
        let uninstall = args.iter().any(|a| a.eq_ignore_ascii_case("/UNINSTALL"));

        if uninstall {
            run_uninstall(silent);
            return;
        }

        if silent {
            let opts = InstallOptions {
                install_dir: win_ops::default_install_dir(),
                create_desktop_shortcut: false,
                auto_setup_adb: true,
            };
            match perform_install(&opts, |_, _| {}) {
                Ok(summary) => {
                    if relaunch {
                        win_ops::launch_unelevated_gui(&summary.gui_exe);
                    }
                }
                Err(err) => {
                    if !silent {
                        show_msg("YoriCamera セットアップ エラー", &err, MB_OK | MB_ICONERROR);
                    }
                    std::process::exit(1);
                }
            }
            return;
        }

        run_gui_wizard();
    }

    fn show_msg(title: &str, body: &str, flags: u32) -> i32 {
        let wt = to_wide(title);
        let wb = to_wide(body);
        unsafe { MessageBoxW(ptr::null_mut(), wb.as_ptr(), wt.as_ptr(), flags) }
    }

    fn run_uninstall(silent: bool) {
        if !silent {
            let ans = show_msg(
                "YoriCamera のアンインストール",
                "YoriCamera と仮想カメラドライバをこの PC から削除しますか？",
                MB_YESNO | MB_ICONQUESTION,
            );
            if ans != IDYES {
                return;
            }
        }

        let install_dir = win_ops::default_install_dir();
        win_ops::stop_running_processes();
        win_ops::unregister_vcam_dll(&install_dir.join("YoriCameraVcam.dll"));
        win_ops::stop_frame_server();

        let _ = fs::remove_dir_all(win_ops::start_menu_dir());
        let _ = fs::remove_file(win_ops::public_desktop_lnk());
        win_ops::remove_uninstall_registry();

        for fname in [
            "yoricamera-gui.exe",
            "yoricamera.exe",
            "YoriCameraVcam.dll",
            "LICENSE",
            "THIRD_PARTY_NOTICES.txt",
        ] {
            win_ops::delete_file_or_schedule_reboot(&install_dir.join(fname));
        }
        win_ops::cleanup_stale_old_files(&install_dir);
        win_ops::start_frame_server();
        let _ = fs::remove_dir_all(install_dir.join("platform-tools"));
        win_ops::schedule_cleanup_dir(&install_dir);

        if !silent {
            show_msg(
                "YoriCamera アンインストール完了",
                "YoriCamera をアンインストールしました。",
                MB_OK | MB_ICONINFORMATION,
            );
        }
    }

    fn perform_install<F>(opts: &InstallOptions, mut on_progress: F) -> Result<InstallSummary, String>
    where
        F: FnMut(u32, &str),
    {
        on_progress(5, "実行中の YoriCamera と仮想カメラサービスを停止中...");
        win_ops::stop_running_processes();
        if opts.install_dir.join("YoriCameraVcam.dll").exists() {
            win_ops::stop_frame_server();
        }
        win_ops::cleanup_stale_old_files(&opts.install_dir);

        on_progress(15, "インストーラーからファイルを展開中...");
        let self_path = std::env::current_exe()
            .map_err(|e| format!("自身の実行パスを取得できませんでした: {e}"))?;
        let self_bytes = fs::read(&self_path)
            .map_err(|e| format!("インストーラーの読み込みに失敗しました: {e}"))?;
        let span = payload::parse_footer(&self_bytes).ok_or_else(|| {
            "インストール用ペイロードが見つかりませんでした (破損している可能性があります)".to_string()
        })?;

        fs::create_dir_all(&opts.install_dir)
            .map_err(|e| format!("インストール先フォルダを作成できません: {e}"))?;
        let mut renamed_locked_dll = false;
        payload::extract_zip_to_dir_with_writer(
            &self_bytes[span.offset..span.offset + span.len],
            &opts.install_dir,
            None,
            |out_path, data| {
                let used_rename = win_ops::write_file_replacing_locked(out_path, data)?;
                if used_rename {
                    renamed_locked_dll = true;
                }
                Ok(())
            },
        )?;

        // Copy stub-only (without trailing ZIP payload) as the lightweight uninstaller
        let uninstaller_exe = opts.install_dir.join("YoriCamera-Uninstall.exe");
        win_ops::write_file_replacing_locked(&uninstaller_exe, &self_bytes[..span.offset])?;

        let gui_exe = opts.install_dir.join("yoricamera-gui.exe");
        let dll_path = opts.install_dir.join("YoriCameraVcam.dll");
        if !gui_exe.is_file() || !dll_path.is_file() {
            return Err("必要なファイル (yoricamera-gui.exe / YoriCameraVcam.dll) が展開されていません".to_string());
        }

        on_progress(45, "Windows 11 仮想カメラ (YoriCamera) を登録中...");
        win_ops::register_vcam_dll(&dll_path)?;
        win_ops::start_frame_server();

        let mut adb_note = None;
        if opts.auto_setup_adb {
            if win_ops::has_existing_adb(&opts.install_dir) {
                on_progress(75, "既存の ADB を検出しました");
            } else {
                on_progress(60, "Google 公式 Platform-Tools (ADB) をダウンロード中...");
                match win_ops::download_and_install_adb(&opts.install_dir) {
                    Ok(_) => on_progress(82, "ADB の自動セットアップが完了しました"),
                    Err(e) => {
                        adb_note = Some(format!(
                            "※ ADB 自動取得をスキップしました ({e})。起動後、アプリ右側の「ADB を自動セットアップ」ボタンから再実行できます。"
                        ));
                    }
                }
            }
        }

        on_progress(90, "スタートメニューとアンインストール情報を登録中...");
        let start_dir = win_ops::start_menu_dir();
        win_ops::create_shortcut(
            &start_dir.join("YoriCamera.lnk"),
            &gui_exe,
            "",
            &opts.install_dir,
            &gui_exe,
            "YoriCamera — Android USB 仮想 Web カメラ",
        )?;
        win_ops::create_shortcut(
            &start_dir.join("YoriCamera をアンインストール.lnk"),
            &uninstaller_exe,
            "/UNINSTALL",
            &opts.install_dir,
            &gui_exe,
            "YoriCamera をアンインストール",
        )?;

        if opts.create_desktop_shortcut {
            let _ = win_ops::create_shortcut(
                &win_ops::public_desktop_lnk(),
                &gui_exe,
                "",
                &opts.install_dir,
                &gui_exe,
                "YoriCamera — Android USB 仮想 Web カメラ",
            );
        }

        win_ops::write_uninstall_registry(
            &opts.install_dir,
            &uninstaller_exe,
            &gui_exe,
            APP_VERSION,
            24_000,
        )?;

        on_progress(100, "インストールが完了しました！");
        Ok(InstallSummary { gui_exe, adb_note })
    }

    fn set_control_text(hwnd: isize, text: &str) {
        let w = to_wide(text);
        unsafe {
            SetWindowTextW(hwnd as HWND, w.as_ptr());
        }
    }

    fn set_control_font(hwnd: isize, font: HFONT) {
        unsafe {
            SendMessageW(hwnd as HWND, WM_SETFONT, font as WPARAM, 1);
        }
    }

    fn is_checked(hwnd: isize) -> bool {
        unsafe { SendMessageW(hwnd as HWND, BM_GETCHECK, 0, 0) as usize == BST_CHECKED }
    }

    fn run_gui_wizard() {
        let _ = STATUS_MSG.set(Mutex::new(String::new()));

        unsafe {
            let icc = INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_PROGRESS_CLASS,
            };
            InitCommonControlsEx(&icc);

            let hinst: HINSTANCE = GetModuleHandleW(ptr::null());
            let class_name = to_wide("YoriCameraSetupWndClass");
            let hicon = LoadIconW(hinst, 1 as *const u16);

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: hicon,
                hCursor: LoadCursorW(ptr::null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as _,
                lpszMenuName: ptr::null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: hicon,
            };
            RegisterClassExW(&wc);

            let win_w = 520;
            let win_h = 370;
            let sx = GetSystemMetrics(SM_CXSCREEN);
            let sy = GetSystemMetrics(SM_CYSCREEN);
            let x = if sx > win_w { (sx - win_w) / 2 } else { CW_USEDEFAULT };
            let y = if sy > win_h { (sy - win_h) / 2 } else { CW_USEDEFAULT };

            let title = to_wide(&format!("YoriCamera v{APP_VERSION} セットアップ"));
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
                x,
                y,
                win_w,
                win_h,
                ptr::null_mut(),
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            if hwnd.is_null() {
                return;
            }

            let font_face = to_wide("Yu Gothic UI");
            let font_title = CreateFontW(
                -22,
                0,
                0,
                0,
                FW_BOLD as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                font_face.as_ptr(),
            );
            let font_body = CreateFontW(
                -14,
                0,
                0,
                0,
                FW_NORMAL as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                (DEFAULT_PITCH | FF_DONTCARE) as u32,
                font_face.as_ptr(),
            );
            let fallback_font = GetStockObject(DEFAULT_GUI_FONT);
            let ft = if !font_title.is_null() { font_title } else { fallback_font };
            let fb = if !font_body.is_null() { font_body } else { fallback_font };

            let static_cls = to_wide("STATIC");
            let button_cls = to_wide("BUTTON");
            let prog_cls = to_wide("msctls_progress32");

            let h_title = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(&format!("YoriCamera v{APP_VERSION}")).as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                24,
                18,
                460,
                32,
                hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            set_control_font(h_title as isize, ft);

            let desc = format!(
                "Android スマホを低遅延 USB 仮想カメラとして利用するアプリと\n仮想カメラドライバをインストールします。\nインストール先: {}",
                win_ops::default_install_dir().display()
            );
            let h_desc = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide(&desc).as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                24,
                56,
                460,
                60,
                hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            set_control_font(h_desc as isize, fb);

            let h_chk_desktop = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                to_wide("デスクトップにショートカットを作成").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                24,
                126,
                440,
                24,
                hwnd,
                ID_CHK_DESKTOP as _,
                hinst,
                ptr::null(),
            );
            set_control_font(h_chk_desktop as isize, fb);
            SendMessageW(h_chk_desktop, BM_SETCHECK, BST_CHECKED, 0);

            let h_chk_adb = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                to_wide("ADB 未導入時は Google 公式 Platform-Tools を自動導入（推奨）").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                24,
                156,
                460,
                24,
                hwnd,
                ID_CHK_ADB as _,
                hinst,
                ptr::null(),
            );
            set_control_font(h_chk_adb as isize, fb);
            SendMessageW(h_chk_adb, BM_SETCHECK, BST_CHECKED, 0);

            let h_chk_launch = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                to_wide("インストール完了後に YoriCamera を起動する").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                24,
                186,
                440,
                24,
                hwnd,
                ID_CHK_LAUNCH as _,
                hinst,
                ptr::null(),
            );
            set_control_font(h_chk_launch as isize, fb);
            SendMessageW(h_chk_launch, BM_SETCHECK, BST_CHECKED, 0);

            let h_status = CreateWindowExW(
                0,
                static_cls.as_ptr(),
                to_wide("「インストール」を押してセットアップを開始してください。").as_ptr(),
                WS_CHILD | WS_VISIBLE | SS_LEFT,
                24,
                222,
                460,
                22,
                hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            set_control_font(h_status as isize, fb);

            let h_progress = CreateWindowExW(
                0,
                prog_cls.as_ptr(),
                ptr::null(),
                WS_CHILD | WS_VISIBLE,
                24,
                248,
                456,
                22,
                hwnd,
                ptr::null_mut(),
                hinst,
                ptr::null(),
            );
            SendMessageW(h_progress, PBM_SETRANGE, 0, (100 << 16) as LPARAM);

            let h_btn_install = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                to_wide("インストール").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                248,
                286,
                120,
                34,
                hwnd,
                ID_BTN_INSTALL as _,
                hinst,
                ptr::null(),
            );
            set_control_font(h_btn_install as isize, fb);

            let h_btn_close = CreateWindowExW(
                0,
                button_cls.as_ptr(),
                to_wide("キャンセル").as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
                378,
                286,
                102,
                34,
                hwnd,
                ID_BTN_CLOSE as _,
                hinst,
                ptr::null(),
            );
            set_control_font(h_btn_close as isize, fb);

            let _ = UI.set(UiHandles {
                hwnd_status: h_status as isize,
                hwnd_progress: h_progress as isize,
                hwnd_chk_desktop: h_chk_desktop as isize,
                hwnd_chk_adb: h_chk_adb as isize,
                hwnd_chk_launch: h_chk_launch as isize,
                hwnd_btn_install: h_btn_install as isize,
                hwnd_btn_close: h_btn_close as isize,
                font_title: font_title as isize,
                font_body: font_body as isize,
            });

            ShowWindow(hwnd, SW_SHOW);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn start_install_worker(hwnd: HWND) {
        let Some(ui) = UI.get() else {
            return;
        };
        if INSTALL_RUNNING.swap(true, Ordering::SeqCst) {
            return;
        }

        let opts = InstallOptions {
            install_dir: win_ops::default_install_dir(),
            create_desktop_shortcut: is_checked(ui.hwnd_chk_desktop),
            auto_setup_adb: is_checked(ui.hwnd_chk_adb),
        };

        unsafe {
            EnableWindow(ui.hwnd_btn_install as HWND, 0);
            EnableWindow(ui.hwnd_btn_close as HWND, 0);
            EnableWindow(ui.hwnd_chk_desktop as HWND, 0);
            EnableWindow(ui.hwnd_chk_adb as HWND, 0);
        }

        let hwnd_raw = hwnd as isize;
        std::thread::spawn(move || {
            let res = perform_install(&opts, |pct, msg| {
                if let Some(m) = STATUS_MSG.get()
                    && let Ok(mut guard) = m.lock()
                {
                    *guard = msg.to_string();
                }
                unsafe {
                    PostMessageW(hwnd_raw as HWND, WM_SETUP_PROGRESS, pct as WPARAM, 0);
                }
            });

            match res {
                Ok(summary) => {
                    INSTALL_OK.store(true, Ordering::SeqCst);
                    let done_text = match summary.adb_note {
                        Some(note) => format!("インストールが完了しました！ {note}"),
                        None => "インストールが完了しました！".to_string(),
                    };
                    if let Some(m) = STATUS_MSG.get()
                        && let Ok(mut guard) = m.lock()
                    {
                        *guard = done_text;
                    }
                    unsafe {
                        PostMessageW(hwnd_raw as HWND, WM_SETUP_DONE, 1, 0);
                    }
                }
                Err(err) => {
                    INSTALL_OK.store(false, Ordering::SeqCst);
                    if let Some(m) = STATUS_MSG.get()
                        && let Ok(mut guard) = m.lock()
                    {
                        *guard = err;
                    }
                    unsafe {
                        PostMessageW(hwnd_raw as HWND, WM_SETUP_DONE, 0, 0);
                    }
                }
            }
        });
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_COMMAND => {
                let id = wparam & 0xFFFF;
                if id == ID_BTN_INSTALL {
                    if INSTALL_FINISHED.load(Ordering::SeqCst) {
                        if !GUI_LAUNCHED.swap(true, Ordering::SeqCst)
                            && INSTALL_OK.load(Ordering::SeqCst)
                            && UI
                                .get()
                                .is_some_and(|u| is_checked(u.hwnd_chk_launch))
                        {
                            let gui = win_ops::default_install_dir().join("yoricamera-gui.exe");
                            if gui.is_file() {
                                win_ops::launch_unelevated_gui(&gui);
                            }
                        }
                        unsafe {
                            DestroyWindow(hwnd);
                        }
                    } else {
                        start_install_worker(hwnd);
                    }
                    return 0;
                }
                if id == ID_BTN_CLOSE && !INSTALL_RUNNING.load(Ordering::SeqCst) {
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                    return 0;
                }
            }
            WM_SETUP_PROGRESS => {
                if let Some(ui) = UI.get() {
                    unsafe {
                        SendMessageW(ui.hwnd_progress as HWND, PBM_SETPOS, wparam, 0);
                    }
                    if let Some(m) = STATUS_MSG.get()
                        && let Ok(guard) = m.lock()
                    {
                        set_control_text(ui.hwnd_status, &guard);
                    }
                }
                return 0;
            }
            WM_SETUP_DONE => {
                INSTALL_RUNNING.store(false, Ordering::SeqCst);
                INSTALL_FINISHED.store(true, Ordering::SeqCst);
                let ok = wparam != 0;
                let text = STATUS_MSG
                    .get()
                    .and_then(|m| m.lock().ok().map(|g| g.clone()))
                    .unwrap_or_default();

                if let Some(ui) = UI.get() {
                    unsafe {
                        if ok {
                            SendMessageW(ui.hwnd_progress as HWND, PBM_SETPOS, 100, 0);
                            set_control_text(ui.hwnd_status, "インストールが完了しました！");
                            set_control_text(ui.hwnd_btn_install, "完了");
                            set_control_text(ui.hwnd_btn_close, "閉じる");
                        } else {
                            set_control_text(ui.hwnd_status, "インストールに失敗しました。");
                            set_control_text(ui.hwnd_btn_install, "閉じる");
                            set_control_text(ui.hwnd_btn_close, "閉じる");
                        }
                        EnableWindow(ui.hwnd_btn_install as HWND, 1);
                        EnableWindow(ui.hwnd_btn_close as HWND, 1);
                    }
                }

                if !ok {
                    show_msg("YoriCamera セットアップ エラー", &text, MB_OK | MB_ICONERROR);
                } else if text.contains("スキップしました") {
                    show_msg("YoriCamera セットアップ完了", &text, MB_OK | MB_ICONINFORMATION);
                }
                return 0;
            }
            WM_CLOSE => {
                if !INSTALL_RUNNING.load(Ordering::SeqCst) {
                    unsafe {
                        DestroyWindow(hwnd);
                    }
                }
                return 0;
            }
            WM_DESTROY => {
                if let Some(ui) = UI.get() {
                    unsafe {
                        if ui.font_title != 0 {
                            DeleteObject(ui.font_title as _);
                        }
                        if ui.font_body != 0 {
                            DeleteObject(ui.font_body as _);
                        }
                    }
                }
                unsafe {
                    PostQuitMessage(0);
                }
                return 0;
            }
            _ => {}
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}

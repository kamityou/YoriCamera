#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

mod adb;
mod backend;
mod config;
mod ctrl;
mod http;
mod preview;
mod theme;
mod tray;
mod updater;

use crate::adb::AdbDevice;
use crate::backend::{BackendEvent, BackendLaunchParams, BackendRunner, BackendState};
use crate::config::AppConfig;
use crate::ctrl::{AndroidCameraState, ControlClient, ControlEvent, ControlSetCommand};
use crate::preview::{PreviewReceiver, SharedPreview};
use crate::tray::{SystemTray, TrayAction};
use crate::updater::{ApplyOutcome, UpdateInfo};

use iced::widget::image::Handle;
use iced::widget::{
    button, column, container, image, pick_list, row, scrollable, space, text, toggler,
};
use iced::{Alignment, ContentFit, Element, Length, Subscription, Task, Theme, time, window};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn main() -> iced::Result {
    #[cfg(target_os = "windows")]
    let _single_instance = match win_single_instance::acquire() {
        Some(guard) => guard,
        None => {
            win_single_instance::focus_existing_window();
            return Ok(());
        }
    };

    let win_icon = window::icon::from_rgba(tray::generate_icon_rgba(64), 64, 64).ok();
    iced::application(YoriDesktopApp::new, YoriDesktopApp::update, YoriDesktopApp::view)
        .title(YoriDesktopApp::title)
        .theme(YoriDesktopApp::theme)
        .subscription(YoriDesktopApp::subscription)
        .window(window::Settings {
            size: iced::Size::new(1080.0, 680.0),
            min_size: Some(iced::Size::new(820.0, 520.0)),
            icon: win_icon,
            exit_on_close_request: false,
            ..Default::default()
        })
        .run()
}

#[cfg(target_os = "windows")]
mod win_single_instance {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{
        BOOL, CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, SW_RESTORE, SW_SHOW,
        SetForegroundWindow, ShowWindow,
    };

    pub struct Guard(HANDLE);

    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    pub fn acquire() -> Option<Guard> {
        let name: Vec<u16> = OsStr::new("Local\\YoriCameraGuiSingleInstance")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Some(Guard(std::ptr::null_mut()));
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            return None;
        }
        Some(Guard(handle))
    }

    pub fn focus_existing_window() {
        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let cur_pid = lparam as u32;
            let mut pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, &mut pid);
            }
            if pid == 0 || pid == cur_pid {
                return 1;
            }

            let mut title_buf = [0u16; 128];
            let title_len =
                unsafe { GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32) };
            if title_len <= 0 {
                return 1;
            }
            let title = String::from_utf16_lossy(&title_buf[..title_len as usize]);
            if title != "YoriCamera" && !title.starts_with("YoriCamera — ") {
                return 1;
            }

            let proc_handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
            if proc_handle.is_null() {
                return 1;
            }
            let mut path_buf = [0u16; 512];
            let mut path_len = path_buf.len() as u32;
            let ok = unsafe {
                QueryFullProcessImageNameW(proc_handle, 0, path_buf.as_mut_ptr(), &mut path_len)
            };
            unsafe {
                CloseHandle(proc_handle);
            }
            if ok == 0 || path_len == 0 {
                return 1;
            }
            let exe = String::from_utf16_lossy(&path_buf[..path_len as usize]).to_ascii_lowercase();
            if !exe.ends_with("\\yoricamera-gui.exe") && exe != "yoricamera-gui.exe" {
                return 1;
            }

            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                if IsIconic(hwnd) != 0 {
                    ShowWindow(hwnd, SW_RESTORE);
                }
                SetForegroundWindow(hwnd);
            }
            0
        }

        unsafe {
            EnumWindows(Some(enum_proc), std::process::id() as LPARAM);
        }
    }
}

#[derive(Debug, Clone)]
enum Message {
    Tick,
    WindowCloseRequested(window::Id),
    RefreshDevices,
    SelectDevice(AdbDevice),
    ToggleStreaming,
    LaunchPhoneApp,
    AutoInstallAdb,
    CheckUpdates,
    ApplyPcUpdate,
    ApplyAndroidUpdate,
    SetLens(String),
    SetResolution(String),
    SetFps(u32),
    SetBitrate(u32),
    SetCanvasPreset(u32, u32),
    ToggleAutoStart(bool),
    ToggleMinimizeToTray(bool),
    ToggleAutoCheckUpdates(bool),
    QuitApp,
}

#[derive(Debug, Clone)]
enum BgEvent {
    AdbInstallDone(Result<String, String>),
    UpdateChecked(Result<Option<UpdateInfo>, String>, bool),
    PcUpdateDone(Result<ApplyOutcome, String>),
    AndroidUpdateDone(Result<String, String>),
}

struct YoriDesktopApp {
    config: AppConfig,

    // Device discovery
    devices: Vec<AdbDevice>,
    selected_device: Option<AdbDevice>,
    last_device_poll: Instant,
    adb_error: Option<String>,
    user_manually_stopped: bool,

    // Active streaming session
    backend_runner: Option<BackendRunner>,
    backend_state: BackendState,
    backend_tx: Sender<BackendEvent>,
    backend_rx: Receiver<BackendEvent>,

    // Remote Android control (`yoricamera_ctrl`)
    ctrl_client: Option<ControlClient>,
    ctrl_connected: bool,
    android_state: AndroidCameraState,
    ctrl_tx: Sender<ControlEvent>,
    ctrl_rx: Receiver<ControlEvent>,

    // Live preview receiver
    shared_preview: Arc<SharedPreview>,
    preview_receiver: Option<PreviewReceiver>,
    preview_handle: Option<Handle>,
    standby_logo_handle: Handle,
    preview_dims: Option<(u32, u32)>,
    last_preview_seq: u64,

    // System tray
    tray: SystemTray,
    tray_rx: Receiver<TrayAction>,

    // Background jobs (ADB auto-setup & GitHub updater)
    bg_tx: Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
    adb_installing: bool,
    adb_install_msg: Option<String>,
    update_checking: bool,
    update_applying: bool,
    available_update: Option<UpdateInfo>,
    update_status: Option<String>,

    // Diagnostics
    last_log: Option<String>,
}

impl YoriDesktopApp {
    fn new() -> (Self, Task<Message>) {
        let config = AppConfig::load();
        let (backend_tx, backend_rx) = mpsc::channel();
        let (ctrl_tx, ctrl_rx) = mpsc::channel();
        let (tray_tx, tray_rx) = mpsc::channel();
        let (bg_tx, bg_rx) = mpsc::channel();

        let tray = SystemTray::spawn(tray_tx);
        let standby_logo_handle = Handle::from_rgba(128, 128, tray::generate_icon_rgba(128));
        let should_auto_check = config.auto_check_updates;

        let mut app = Self {
            config,
            devices: Vec::new(),
            selected_device: None,
            last_device_poll: Instant::now() - Duration::from_secs(10),
            adb_error: None,
            user_manually_stopped: false,
            backend_runner: None,
            backend_state: BackendState::Stopped,
            backend_tx,
            backend_rx,
            ctrl_client: None,
            ctrl_connected: false,
            android_state: AndroidCameraState::default(),
            ctrl_tx,
            ctrl_rx,
            shared_preview: Arc::new(SharedPreview::default()),
            preview_receiver: None,
            preview_handle: None,
            standby_logo_handle,
            preview_dims: None,
            last_preview_seq: 0,
            tray,
            tray_rx,
            bg_tx,
            bg_rx,
            adb_installing: false,
            adb_install_msg: None,
            update_checking: false,
            update_applying: false,
            available_update: None,
            update_status: None,
            last_log: None,
        };

        app.poll_devices();
        if should_auto_check {
            app.spawn_update_check(true);
        }
        (app, Task::none())
    }

    fn spawn_update_check(&mut self, silent: bool) {
        if self.update_checking || self.update_applying {
            return;
        }
        self.update_checking = true;
        if !silent {
            self.update_status = Some("更新を確認中...".to_string());
        }
        let tx = self.bg_tx.clone();
        std::thread::spawn(move || {
            let res = updater::check_for_updates(true);
            let _ = tx.send(BgEvent::UpdateChecked(res, silent));
        });
    }

    fn title(&self) -> String {
        match self.backend_state {
            BackendState::Streaming { fps, .. } => {
                format!("YoriCamera — 配信中 ({fps:.0} fps)")
            }
            _ => "YoriCamera".to_string(),
        }
    }

    fn theme(&self) -> Theme {
        theme::app_theme()
    }

    fn subscription(&self) -> Subscription<Message> {
        Subscription::batch([
            time::every(Duration::from_millis(33)).map(|_| Message::Tick),
            window::close_requests().map(Message::WindowCloseRequested),
        ])
    }

    fn is_running(&self) -> bool {
        self.backend_runner.is_some()
    }

    fn preview_socket_path() -> Option<PathBuf> {
        #[cfg(unix)]
        {
            Some(
                std::env::temp_dir()
                    .join(format!("yoricamera-preview-{}.sock", std::process::id())),
            )
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    fn start_streaming(&mut self) {
        if self.is_running() {
            return;
        }
        self.user_manually_stopped = false;
        self.shared_preview.clear();
        self.preview_handle = None;
        self.preview_dims = None;
        self.last_preview_seq = 0;

        let serial = self
            .selected_device
            .as_ref()
            .filter(|d| d.is_ready())
            .map(|d| d.serial.clone());

        let linux_sock = Self::preview_socket_path();

        let params = BackendLaunchParams {
            video_port: self.config.video_port,
            serial: serial.clone(),
            linux_device: self.config.linux_device.clone(),
            linux_preview_socket: linux_sock.clone(),
            windows_camera_name: self.config.windows_camera_name.clone(),
            canvas_width: self.config.canvas_width,
            canvas_height: self.config.canvas_height,
        };

        match BackendRunner::start(&params, self.backend_tx.clone()) {
            Ok(runner) => {
                self.backend_runner = Some(runner);
                self.backend_state = BackendState::Starting;
                self.preview_receiver = Some(PreviewReceiver::start(
                    linux_sock,
                    Arc::clone(&self.shared_preview),
                ));
                self.ctrl_client = Some(ControlClient::start(
                    serial,
                    self.config.ctrl_port,
                    self.ctrl_tx.clone(),
                ));
                self.tray.set_streaming(true);
            }
            Err(err) => {
                self.backend_state = BackendState::Error(err);
                self.tray.set_streaming(false);
            }
        }
    }

    fn stop_streaming(&mut self, manual: bool) {
        if manual {
            self.user_manually_stopped = true;
        }
        // Signal preview/control workers first, then stop the backend process so its
        // named pipe / preview socket closes before joining reader threads.
        if let Some(ref prev) = self.preview_receiver {
            prev.signal_stop();
        }
        if let Some(ref ctrl) = self.ctrl_client {
            ctrl.signal_stop();
        }
        if let Some(mut runner) = self.backend_runner.take() {
            runner.stop();
        }
        if let Some(mut ctrl) = self.ctrl_client.take() {
            ctrl.stop();
        }
        self.ctrl_connected = false;
        if let Some(mut prev) = self.preview_receiver.take() {
            prev.stop();
        }
        self.shared_preview.clear();
        self.preview_handle = None;
        self.preview_dims = None;
        self.last_preview_seq = 0;
        self.backend_state = BackendState::Stopped;
        self.tray.set_streaming(false);
    }

    fn poll_devices(&mut self) {
        self.last_device_poll = Instant::now();
        match adb::list_devices() {
            Ok(list) => {
                self.adb_error = None;
                let prev_selected = self.selected_device.as_ref().map(|d| d.serial.clone());
                self.devices = list;

                // Keep existing selection, else preferred_serial, else first ready device
                let next_selected = prev_selected
                    .and_then(|s| self.devices.iter().find(|d| d.serial == s).cloned())
                    .or_else(|| {
                        self.config.preferred_serial.as_ref().and_then(|pref| {
                            self.devices.iter().find(|d| &d.serial == pref).cloned()
                        })
                    })
                    .or_else(|| self.devices.iter().find(|d| d.is_ready()).cloned())
                    .or_else(|| self.devices.first().cloned());

                self.selected_device = next_selected;

                // If phone was unplugged, reset manual stop lock so re-plugging auto-starts again.
                let any_ready = self.devices.iter().any(|d| d.is_ready());
                if !any_ready {
                    self.user_manually_stopped = false;
                } else if self.config.auto_start_on_usb
                    && !self.is_running()
                    && !self.user_manually_stopped
                {
                    self.start_streaming();
                }
            }
            Err(e) => {
                self.adb_error = Some(e);
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Tick => {
                // 1. Drain tray clicks
                let mut pending_tray_task = Task::none();
                while let Ok(action) = self.tray_rx.try_recv() {
                    match action {
                        TrayAction::ShowWindow => {
                            pending_tray_task = window::latest().then(|maybe_id| {
                                if let Some(id) = maybe_id {
                                    Task::batch([
                                        window::set_mode(id, window::Mode::Windowed),
                                        window::gain_focus(id),
                                    ])
                                } else {
                                    Task::none()
                                }
                            });
                        }
                        TrayAction::ToggleStream => {
                            if self.is_running() {
                                self.stop_streaming(true);
                            } else {
                                self.start_streaming();
                            }
                        }
                        TrayAction::Quit => {
                            self.stop_streaming(true);
                            return iced::exit();
                        }
                    }
                }

                // 2. Drain backend status & log events
                while let Ok(ev) = self.backend_rx.try_recv() {
                    match ev {
                        BackendEvent::State(st) => {
                            self.backend_state = st;
                        }
                        BackendEvent::Log(line) => {
                            self.last_log = Some(line);
                        }
                        BackendEvent::Exited { code, signal } => {
                            if self.backend_runner.is_some() {
                                let failed = signal.is_some() || code != Some(0);
                                self.stop_streaming(failed);
                                if failed {
                                    self.backend_state = BackendState::Error(
                                        self.last_log.clone().unwrap_or_else(|| {
                                            if let Some(sig) = signal {
                                                format!("バックエンドが異常終了しました (signal={sig})")
                                            } else if let Some(c) = code {
                                                format!("バックエンドが終了しました (code={c})")
                                            } else {
                                                "バックエンドが予期せず終了しました".to_string()
                                            }
                                        }),
                                    );
                                }
                            }
                        }
                    }
                }

                // 3. Drain remote control (`yoricamera_ctrl`) events
                while let Ok(ev) = self.ctrl_rx.try_recv() {
                    match ev {
                        ControlEvent::Connected => {
                            self.ctrl_connected = true;
                        }
                        ControlEvent::Disconnected => {
                            self.ctrl_connected = false;
                        }
                        ControlEvent::State(st) => {
                            self.ctrl_connected = true;
                            self.android_state = st;
                        }
                        ControlEvent::Error(msg) => {
                            self.last_log = Some(format!("ctrl error: {msg}"));
                        }
                    }
                }

                // 4. Pull newest decoded preview RGBA frame
                if let Some(frame) = self.shared_preview.take_if_newer(self.last_preview_seq) {
                    self.last_preview_seq = frame.seq;
                    self.preview_dims = Some((frame.width, frame.height));
                    self.preview_handle =
                        Some(Handle::from_rgba(frame.width, frame.height, frame.rgba));
                }

                // 5. Drain background ADB install & GitHub updater events
                while let Ok(ev) = self.bg_rx.try_recv() {
                    match ev {
                        BgEvent::AdbInstallDone(res) => {
                            self.adb_installing = false;
                            match res {
                                Ok(msg) => {
                                    self.adb_error = None;
                                    self.adb_install_msg = Some(msg);
                                    self.poll_devices();
                                }
                                Err(err) => {
                                    self.adb_install_msg = Some(format!("導入失敗: {err}"));
                                }
                            }
                        }
                        BgEvent::UpdateChecked(res, silent) => {
                            self.update_checking = false;
                            match res {
                                Ok(Some(info)) => {
                                    let msg = match &info.package_hint {
                                        Some(hint) => format!(
                                            "新しいバージョン {} が利用可能です（{hint}）",
                                            info.tag
                                        ),
                                        None => {
                                            format!("新しいバージョン {} が利用可能です", info.tag)
                                        }
                                    };
                                    self.update_status = Some(msg);
                                    self.available_update = Some(info);
                                }
                                Ok(None) => {
                                    self.available_update = None;
                                    if !silent {
                                        self.update_status = Some("最新バージョンです".to_string());
                                    }
                                }
                                Err(err) => {
                                    if !silent {
                                        self.update_status = Some(err);
                                    }
                                }
                            }
                        }
                        BgEvent::PcUpdateDone(res) => {
                            self.update_applying = false;
                            match res {
                                Ok(ApplyOutcome::InstallerLaunched) => {
                                    self.stop_streaming(true);
                                    return iced::exit();
                                }
                                Ok(ApplyOutcome::UpdatedRestartRequired(msg)) => {
                                    self.update_status = Some(msg);
                                }
                                Err(err) => {
                                    self.update_status = Some(format!("更新失敗: {err}"));
                                }
                            }
                        }
                        BgEvent::AndroidUpdateDone(res) => {
                            self.update_applying = false;
                            match res {
                                Ok(msg) => self.update_status = Some(msg),
                                Err(err) => {
                                    self.update_status = Some(format!("APK 更新失敗: {err}"));
                                }
                            }
                        }
                    }
                }

                // 6. Periodic USB ADB device polling (every 2 seconds)
                if self.last_device_poll.elapsed() >= Duration::from_secs(2) {
                    self.poll_devices();
                }

                pending_tray_task
            }

            Message::WindowCloseRequested(id) => {
                if self.config.minimize_to_tray {
                    window::set_mode(id, window::Mode::Hidden)
                } else {
                    self.stop_streaming(true);
                    iced::exit()
                }
            }

            Message::RefreshDevices => {
                self.poll_devices();
                Task::none()
            }

            Message::SelectDevice(dev) => {
                let changed = self
                    .selected_device
                    .as_ref()
                    .is_none_or(|cur| cur.serial != dev.serial);
                self.config.preferred_serial = Some(dev.serial.clone());
                self.config.save();
                let was_running = self.is_running();
                self.selected_device = Some(dev);
                if changed {
                    self.android_state = AndroidCameraState::default();
                    if was_running {
                        self.stop_streaming(false);
                        self.start_streaming();
                    }
                }
                Task::none()
            }

            Message::ToggleStreaming => {
                if self.is_running() {
                    self.stop_streaming(true);
                } else {
                    self.start_streaming();
                }
                Task::none()
            }

            Message::LaunchPhoneApp => {
                let serial = self
                    .selected_device
                    .as_ref()
                    .filter(|d| d.is_ready())
                    .map(|d| d.serial.as_str());
                if let Err(e) = adb::launch_android_app(serial) {
                    self.last_log = Some(e);
                }
                Task::none()
            }

            Message::AutoInstallAdb => {
                if !self.adb_installing {
                    self.adb_installing = true;
                    self.adb_install_msg =
                        Some("Google 公式 Platform-Tools をダウンロード中...".to_string());
                    let tx = self.bg_tx.clone();
                    std::thread::spawn(move || {
                        let res = adb::auto_install_platform_tools().map(|p| {
                            format!("ADB を自動セットアップしました ({})", p.display())
                        });
                        let _ = tx.send(BgEvent::AdbInstallDone(res));
                    });
                }
                Task::none()
            }

            Message::CheckUpdates => {
                self.spawn_update_check(false);
                Task::none()
            }

            Message::ApplyPcUpdate => {
                if !self.update_applying
                    && let Some(info) = self.available_update.clone()
                {
                    self.stop_streaming(true);
                    self.update_applying = true;
                    self.update_status =
                        Some(format!("{} をダウンロード・検証中...", info.tag));
                    let tx = self.bg_tx.clone();
                    std::thread::spawn(move || {
                        let res = updater::apply_pc_update(&info);
                        let _ = tx.send(BgEvent::PcUpdateDone(res));
                    });
                }
                Task::none()
            }

            Message::ApplyAndroidUpdate => {
                if !self.update_applying
                    && let Some(info) = self.available_update.clone()
                {
                    let serial = self
                        .selected_device
                        .as_ref()
                        .filter(|d| d.is_ready())
                        .map(|d| d.serial.clone());
                    self.update_applying = true;
                    self.update_status =
                        Some(format!("スマホへ {} の APK をインストール中...", info.tag));
                    let tx = self.bg_tx.clone();
                    std::thread::spawn(move || {
                        let res = updater::apply_android_apk_update(&info, serial.as_deref());
                        let _ = tx.send(BgEvent::AndroidUpdateDone(res));
                    });
                }
                Task::none()
            }

            Message::SetLens(lens) => {
                if let Some(ref ctrl) = self.ctrl_client {
                    ctrl.send(ControlSetCommand::lens(lens));
                }
                Task::none()
            }

            Message::SetResolution(res) => {
                if let Some(ref ctrl) = self.ctrl_client {
                    ctrl.send(ControlSetCommand::resolution(res));
                }
                Task::none()
            }

            Message::SetFps(fps) => {
                if let Some(ref ctrl) = self.ctrl_client {
                    ctrl.send(ControlSetCommand::fps(fps));
                }
                Task::none()
            }

            Message::SetBitrate(mbps) => {
                if let Some(ref ctrl) = self.ctrl_client {
                    ctrl.send(ControlSetCommand::bitrate_mbps(mbps));
                }
                Task::none()
            }

            Message::SetCanvasPreset(w, h) => {
                if self.config.canvas_width != w || self.config.canvas_height != h {
                    self.config.canvas_width = w;
                    self.config.canvas_height = h;
                    self.config.save();
                    if self.is_running() {
                        self.stop_streaming(false);
                        self.start_streaming();
                    }
                }
                Task::none()
            }

            Message::ToggleAutoStart(enabled) => {
                self.config.auto_start_on_usb = enabled;
                self.config.save();
                Task::none()
            }

            Message::ToggleMinimizeToTray(enabled) => {
                self.config.minimize_to_tray = enabled;
                self.config.save();
                Task::none()
            }

            Message::ToggleAutoCheckUpdates(enabled) => {
                self.config.auto_check_updates = enabled;
                self.config.save();
                Task::none()
            }

            Message::QuitApp => {
                self.stop_streaming(true);
                iced::exit()
            }
        }
    }

    fn view(&self) -> Element<'_, Message> {
        let preview_pane = self.view_preview_pane();
        let sidebar = self.view_sidebar();

        let layout = row![preview_pane, sidebar]
            .width(Length::Fill)
            .height(Length::Fill);

        container(layout)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::root_container)
            .into()
    }

    fn view_preview_pane(&self) -> Element<'_, Message> {
        let (dot_color, status_text) = match &self.backend_state {
            BackendState::Streaming {
                src_width,
                src_height,
                rotation,
                fps,
                ..
            } => {
                let live_fps = if *fps > 0.5 {
                    *fps
                } else {
                    self.android_state.actual_fps as f32
                };
                let label = format!(
                    "配信中  ·  {}×{}  ·  {:.0} fps  ·  {}°",
                    src_width, src_height, live_fps, rotation
                );
                (theme::LIVE_DOT, label)
            }
            BackendState::Starting => (theme::WARN_DOT, "仮想カメラを起動中...".to_string()),
            BackendState::WaitingDevice(_) => (theme::WARN_DOT, "USB 端末を待機中".to_string()),
            BackendState::WaitingApp(_) => {
                (theme::WARN_DOT, "スマホの YoriCamera アプリ待機中".to_string())
            }
            BackendState::Error(_) => (theme::STOP_TEXT, "配信エラー".to_string()),
            BackendState::Stopped => (theme::TEXT_MUTED, "停止中".to_string()),
        };

        let status_pill = container(
            row![
                container(space().width(8).height(8)).style(theme::dot_container(dot_color)),
                text(status_text).size(13).color(theme::TEXT_PRIMARY),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([6, 12])
        .style(theme::status_pill_container);

        let vcam_target_label = if cfg!(target_os = "windows") {
            format!("仮想カメラ: {} (Windows 仮想カメラ)", self.config.windows_camera_name)
        } else {
            format!("仮想カメラ: YoriCamera ({})", self.config.linux_device)
        };

        let top_bar = row![
            status_pill,
            space::horizontal(),
            text(vcam_target_label)
                .size(12)
                .color(theme::TEXT_MUTED)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .width(Length::Fill);

        let error_banner: Option<Element<'_, Message>> =
            if let BackendState::Error(ref msg) = self.backend_state {
                Some(
                    container(text(msg).size(12).color(theme::STOP_TEXT))
                        .width(Length::Fill)
                        .padding([10, 14])
                        .style(theme::status_pill_container)
                        .into(),
                )
            } else {
                None
            };

        let stage_body: Element<'_, Message> = if let Some(ref handle) = self.preview_handle {
            image(handle.clone())
                .width(Length::Fill)
                .height(Length::Fill)
                .content_fit(ContentFit::Contain)
                .into()
        } else {
            let empty_title = if self.is_running() {
                "映像フレームを待機しています"
            } else {
                "YoriCamera プレビュー"
            };
            let empty_hint = if !self.is_running() {
                "右側の「配信を開始」を押すか、USB デバッグ有効な Android を接続してください"
            } else if matches!(self.backend_state, BackendState::WaitingApp(_)) {
                "Android 側で YoriCamera アプリを開くと自動で映像が表示されます"
            } else {
                "接続を確立しています..."
            };

            let mut empty_col = column![
                image(self.standby_logo_handle.clone())
                    .width(96)
                    .height(96)
                    .content_fit(ContentFit::Contain),
                text(empty_title).size(18).color(theme::TEXT_PRIMARY),
                text(empty_hint).size(13).color(theme::TEXT_MUTED),
            ]
            .spacing(12)
            .align_x(Alignment::Center);

            if matches!(self.backend_state, BackendState::WaitingApp(_))
                && self.selected_device.as_ref().is_some_and(|d| d.is_ready())
            {
                empty_col = empty_col.push(
                    button(text("スマホのアプリを起動").size(13))
                        .padding([8, 16])
                        .style(theme::subtle_button)
                        .on_press(Message::LaunchPhoneApp),
                );
            }

            container(empty_col)
                .width(Length::Fill)
                .height(Length::Fill)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .into()
        };

        let stage = container(stage_body)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::preview_stage_container);

        let footer_info = if let Some((pw, ph)) = self.preview_dims {
            format!("プレビュー表示: {pw}×{ph}  ·  映像・制御: ローカル USB ADB 完結")
        } else {
            "映像・制御: ローカル USB ADB 完結  ·  Android 側 INTERNET 権限なし".to_string()
        };

        let mut pane = column![top_bar]
            .spacing(12)
            .padding(20)
            .width(Length::Fill)
            .height(Length::Fill);
        if let Some(banner) = error_banner {
            pane = pane.push(banner);
        }
        pane = pane
            .push(stage)
            .push(text(footer_info).size(11).color(theme::TEXT_MUTED));

        pane.into()
    }

    fn view_sidebar(&self) -> Element<'_, Message> {
        // Header
        let header = row![
            text("YoriCamera").size(18).color(theme::TEXT_PRIMARY),
            space::horizontal(),
            text(format!("v{}", updater::CURRENT_VERSION))
                .size(12)
                .color(theme::TEXT_MUTED),
        ]
        .align_y(Alignment::Center);

        // Device Picker
        let device_header = row![
            text("Android 端末").size(12).color(theme::TEXT_MUTED),
            space::horizontal(),
            button(text("更新").size(11))
                .padding([3, 8])
                .style(theme::subtle_button)
                .on_press(Message::RefreshDevices),
        ]
        .align_y(Alignment::Center);

        let device_picker = pick_list(
            self.devices.as_slice(),
            self.selected_device.as_ref(),
            Message::SelectDevice,
        )
        .placeholder(if self.adb_error.is_some() {
            "adb が見つかりません"
        } else {
            "USB 端末が未接続"
        })
        .width(Length::Fill)
        .padding([8, 10])
        .text_size(13)
        .style(theme::device_pick_list);

        // Main CTA Button
        let running = self.is_running();
        let cta_label = if running { "配信を停止" } else { "配信を開始" };
        let main_cta = button(
            container(text(cta_label).size(14))
                .width(Length::Fill)
                .center_x(Length::Fill),
        )
        .width(Length::Fill)
        .padding([11, 16])
        .style(theme::primary_cta_button(running))
        .on_press(Message::ToggleStreaming);

        // Remote Phone Camera Controls (`yoricamera_ctrl`)
        let ctrl_section = self.view_remote_controls();

        // PC Output Canvas (Windows 11 configurable; Linux follows native/consumer canvas)
        let mut settings_col = column![
            text("PC 設定").size(12).color(theme::TEXT_MUTED),
        ]
        .spacing(10);

        if cfg!(target_os = "windows") {
            let is_1080 = self.config.canvas_width == 1920 && self.config.canvas_height == 1080;
            let is_720 = self.config.canvas_width == 1280 && self.config.canvas_height == 720;
            let canvas_row = row![
                segment_btn("1080p", is_1080, Some(Message::SetCanvasPreset(1920, 1080))),
                segment_btn("720p", is_720, Some(Message::SetCanvasPreset(1280, 720))),
            ]
            .spacing(6)
            .width(Length::Fill);

            settings_col = settings_col
                .push(text("仮想カメラ出力キャンバス").size(12).color(theme::TEXT_SECONDARY))
                .push(canvas_row);
        }

        settings_col = settings_col
            .push(
                toggler(self.config.auto_start_on_usb)
                    .label("USB 接続時に自動配信")
                    .on_toggle(Message::ToggleAutoStart)
                    .text_size(13)
                    .style(theme::sleek_toggler),
            )
            .push(
                toggler(self.config.minimize_to_tray)
                    .label("閉じる時にトレイ常駐")
                    .on_toggle(Message::ToggleMinimizeToTray)
                    .text_size(13)
                    .style(theme::sleek_toggler),
            )
            .push(
                toggler(self.config.auto_check_updates)
                    .label("起動時に更新を確認")
                    .on_toggle(Message::ToggleAutoCheckUpdates)
                    .text_size(13)
                    .style(theme::sleek_toggler),
            );

        // Update section
        let check_label = if self.update_checking {
            "確認中..."
        } else {
            "更新を確認"
        };
        let mut check_btn = button(text(check_label).size(11))
            .padding([3, 8])
            .style(theme::subtle_button);
        if !self.update_checking && !self.update_applying {
            check_btn = check_btn.on_press(Message::CheckUpdates);
        }

        let mut update_col = column![
            row![
                text("アップデート").size(12).color(theme::TEXT_MUTED),
                space::horizontal(),
                check_btn,
            ]
            .align_y(Alignment::Center),
        ]
        .spacing(8);

        if let Some(ref status) = self.update_status {
            update_col = update_col.push(text(status).size(11).color(theme::TEXT_SECONDARY));
        }

        if let Some(ref info) = self.available_update {
            if info.pc_asset.is_some() {
                let mut apply_btn = button(
                    container(text(format!("{} へアップデート", info.tag)).size(12))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(theme::primary_cta_button(false));
                if !self.update_applying {
                    apply_btn = apply_btn.on_press(Message::ApplyPcUpdate);
                }
                update_col = update_col.push(apply_btn);
            }
            if info.apk_asset.is_some()
                && self.selected_device.as_ref().is_some_and(|d| d.is_ready())
            {
                let mut apk_btn = button(
                    container(text("スマホアプリも更新 (USB)").size(12))
                        .width(Length::Fill)
                        .center_x(Length::Fill),
                )
                .width(Length::Fill)
                .padding([7, 10])
                .style(theme::subtle_button);
                if !self.update_applying {
                    apk_btn = apk_btn.on_press(Message::ApplyAndroidUpdate);
                }
                update_col = update_col.push(apk_btn);
            }
        }

        let mut device_section = column![device_header, device_picker].spacing(6);
        if self.adb_error.is_some() {
            let setup_label = if self.adb_installing {
                "ADB をダウンロード中..."
            } else {
                "ADB を自動セットアップ"
            };
            let mut setup_btn = button(
                container(text(setup_label).size(12))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(theme::primary_cta_button(false));
            if !self.adb_installing {
                setup_btn = setup_btn.on_press(Message::AutoInstallAdb);
            }
            device_section = device_section.push(setup_btn);
        }
        if let Some(ref msg) = self.adb_install_msg {
            device_section = device_section.push(text(msg).size(11).color(theme::TEXT_SECONDARY));
        }

        let mut content = column![
            header,
            device_section,
            main_cta,
            ctrl_section,
            settings_col,
            update_col,
        ]
        .spacing(16)
        .width(Length::Fill);

        if let Some(ref err) = self.adb_error {
            content = content.push(text(err).size(11).color(theme::STOP_TEXT));
        }

        content = content.push(space::vertical()).push(
            button(
                container(text("アプリを完全終了").size(12))
                    .width(Length::Fill)
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([8, 12])
            .style(theme::subtle_button)
            .on_press(Message::QuitApp),
        );

        let inner = container(content)
            .padding(iced::Padding {
                top: 20.0,
                right: 24.0,
                bottom: 20.0,
                left: 20.0,
            })
            .width(Length::Fill);

        container(scrollable(inner).height(Length::Fill))
            .width(316)
            .height(Length::Fill)
            .style(theme::sidebar_container)
            .into()
    }

    fn view_remote_controls(&self) -> Element<'_, Message> {
        let ctrl_ready = self.ctrl_connected;
        let badge_text = if ctrl_ready {
            "接続済み"
        } else if self.is_running() {
            "同期待機中"
        } else {
            "未接続"
        };
        let badge_color = if ctrl_ready {
            theme::LIVE_DOT
        } else {
            theme::TEXT_MUTED
        };

        let section_header = row![
            text("スマホカメラ操作").size(12).color(theme::TEXT_MUTED),
            space::horizontal(),
            text(badge_text).size(11).color(badge_color),
        ]
        .align_y(Alignment::Center);

        // Lenses
        let lenses: Vec<(&str, &str)> = if self.android_state.available_lenses.is_empty() {
            vec![("front", "前面"), ("back", "背面")]
        } else {
            self.android_state
                .available_lenses
                .iter()
                .map(|l| {
                    let label = match l.as_str() {
                        "front" => "前面",
                        "back" => "背面",
                        "wide" => "広角",
                        other => other,
                    };
                    (l.as_str(), label)
                })
                .collect()
        };

        let mut lens_row = row![].spacing(6).width(Length::Fill);
        for (wire, label) in lenses {
            let selected = self.android_state.lens.as_deref() == Some(wire);
            lens_row = lens_row.push(segment_btn(
                label,
                selected,
                ctrl_ready.then(|| Message::SetLens(wire.to_string())),
            ));
        }

        // Resolution
        let res_options: Vec<String> = if self.android_state.available_resolutions.is_empty() {
            vec!["720p".to_string(), "1080p".to_string()]
        } else {
            self.android_state.available_resolutions.clone()
        };
        let mut res_row = row![].spacing(6).width(Length::Fill);
        for res in res_options {
            let selected = self.android_state.resolution == res;
            let msg = ctrl_ready.then(|| Message::SetResolution(res.clone()));
            res_row = res_row.push(segment_btn(res, selected, msg));
        }

        // FPS
        let fps_options: Vec<u32> = if self.android_state.available_fps.is_empty() {
            vec![30, 60]
        } else {
            self.android_state.available_fps.clone()
        };
        let mut fps_row = row![].spacing(6).width(Length::Fill);
        for fps in fps_options {
            let selected = self.android_state.fps == fps;
            let msg = ctrl_ready.then(|| Message::SetFps(fps));
            fps_row = fps_row.push(segment_btn(format!("{fps}fps"), selected, msg));
        }

        // Bitrate
        let mut br_row = row![].spacing(6).width(Length::Fill);
        for mbps in [2u32, 4, 8] {
            let selected = self.android_state.bitrate_mbps == mbps;
            let msg = ctrl_ready.then(|| Message::SetBitrate(mbps));
            br_row = br_row.push(segment_btn(format!("{mbps}M"), selected, msg));
        }

        column![
            section_header,
            column![text("レンズ").size(12).color(theme::TEXT_SECONDARY), lens_row].spacing(6),
            column![text("解像度").size(12).color(theme::TEXT_SECONDARY), res_row].spacing(6),
            column![text("フレームレート").size(12).color(theme::TEXT_SECONDARY), fps_row].spacing(6),
            column![text("ビットレート").size(12).color(theme::TEXT_SECONDARY), br_row].spacing(6),
        ]
        .spacing(10)
        .width(Length::Fill)
        .into()
    }
}

fn segment_btn<'a>(
    label: impl Into<String>,
    selected: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let mut btn = button(
        container(text(label.into()).size(13))
            .width(Length::Fill)
            .center_x(Length::Fill),
    )
    .width(Length::Fill)
    .padding([8, 6])
    .style(theme::segment_button(selected));

    if let Some(msg) = on_press {
        btn = btn.on_press(msg);
    }
    btn.into()
}

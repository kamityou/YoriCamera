use serde::Deserialize;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq)]
pub enum BackendState {
    Stopped,
    Starting,
    WaitingDevice(String),
    WaitingApp(String),
    Streaming {
        src_width: u32,
        src_height: u32,
        canvas_width: u32,
        canvas_height: u32,
        rotation: u16,
        fps: f32,
    },
    Error(String),
}

#[derive(Debug, Clone)]
pub enum BackendEvent {
    State(BackendState),
    Log(String),
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct BackendLaunchParams {
    pub video_port: u16,
    pub serial: Option<String>,
    pub linux_device: String,
    pub linux_preview_socket: Option<PathBuf>,
    pub windows_camera_name: String,
    pub canvas_width: u32,
    pub canvas_height: u32,
}

#[derive(Debug, Deserialize)]
struct StatusJsonLine {
    #[serde(rename = "type")]
    msg_type: String,
    state: String,
    detail: Option<String>,
    src_width: Option<u32>,
    src_height: Option<u32>,
    canvas_width: Option<u32>,
    canvas_height: Option<u32>,
    rotation: Option<u16>,
    fps: Option<f32>,
}

pub fn resolve_backend_binary() -> PathBuf {
    let exe_name = if cfg!(target_os = "windows") {
        "yoricamera.exe"
    } else {
        "yoricamera"
    };

    // 1. Next to current GUI executable
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return sibling;
            }
            // Also check dev workspace paths (desktop/target/{debug,release}/yoricamera-gui)
            for ancestor in dir.ancestors().take(4) {
                let sub = if cfg!(target_os = "windows") {
                    ancestor.join("win").join("zig-out").join("bin").join(exe_name)
                } else {
                    ancestor.join("pc").join("zig-out").join("bin").join(exe_name)
                };
                if sub.is_file() {
                    return sub;
                }
            }
        }
    }

    // 2. Standard install locations
    #[cfg(target_os = "windows")]
    {
        let installed = PathBuf::from(r"C:\Program Files\YoriCamera\yoricamera.exe");
        if installed.is_file() {
            return installed;
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            let local_bin = PathBuf::from(home).join(".local").join("bin").join(exe_name);
            if local_bin.is_file() {
                return local_bin;
            }
        }
        let usr_local = PathBuf::from("/usr/local/bin").join(exe_name);
        if usr_local.is_file() {
            return usr_local;
        }
    }

    // 3. Fallback to PATH lookup
    PathBuf::from(exe_name)
}

struct DoneGuard(Arc<AtomicBool>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn join_bounded(handle: JoinHandle<()>, done: &AtomicBool, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !done.load(Ordering::Acquire) && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if done.load(Ordering::Acquire) {
        let _ = handle.join();
    }
}

pub struct BackendRunner {
    child: Arc<Mutex<Option<Child>>>,
    stdout_thread: Option<(JoinHandle<()>, Arc<AtomicBool>)>,
    stderr_thread: Option<(JoinHandle<()>, Arc<AtomicBool>)>,
    preview_socket_path: Option<PathBuf>,
}

impl BackendRunner {
    pub fn start(
        params: &BackendLaunchParams,
        event_tx: Sender<BackendEvent>,
    ) -> Result<Self, String> {
        let bin = resolve_backend_binary();
        let mut cmd = Command::new(&bin);
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        if std::env::var_os("ADB_MDNS").is_none() {
            cmd.env("ADB_MDNS", "0");
        }

        if let Ok(managed_dir) = crate::adb::managed_platform_tools_dir()
            && managed_dir.is_dir()
        {
            let mut paths = vec![managed_dir];
            if let Some(existing) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }

        #[cfg(target_os = "windows")]
        {
            cmd.creation_flags(CREATE_NO_WINDOW);
            cmd.args([
                "--port",
                &params.video_port.to_string(),
                "--width",
                &params.canvas_width.to_string(),
                "--height",
                &params.canvas_height.to_string(),
                "--name",
                &params.windows_camera_name,
                "--status-json",
            ]);
        }

        #[cfg(not(target_os = "windows"))]
        {
            cmd.args([
                "--device",
                &params.linux_device,
                "--port",
                &params.video_port.to_string(),
                "--status-json",
            ]);
            if let Some(ref sock) = params.linux_preview_socket {
                cmd.args(["--preview-socket", &sock.to_string_lossy()]);
            }
        }

        if let Some(ref serial) = params.serial {
            cmd.args(["--serial", serial]);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("配信バックエンド ({}) の起動に失敗: {e}", bin.display()))?;

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let child_arc = Arc::new(Mutex::new(Some(child)));

        let _ = event_tx.send(BackendEvent::State(BackendState::Starting));

        let tx_out = event_tx.clone();
        let child_wait = Arc::clone(&child_arc);
        let stdout_thread = stdout.map(|out| {
            let done = Arc::new(AtomicBool::new(false));
            let done_cl = Arc::clone(&done);
            let h = thread::spawn(move || {
                let _guard = DoneGuard(done_cl);
                let reader = BufReader::new(out);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Some(state) = parse_status_json(trimmed) {
                        let _ = tx_out.send(BackendEvent::State(state));
                    }
                }
                let status = child_wait
                    .lock()
                    .ok()
                    .and_then(|mut guard| guard.as_mut().and_then(|c| c.wait().ok()));
                let code = status.as_ref().and_then(|st| st.code());
                #[cfg(unix)]
                let signal = {
                    use std::os::unix::process::ExitStatusExt;
                    status.as_ref().and_then(|st| st.signal())
                };
                #[cfg(not(unix))]
                let signal = None;
                let _ = tx_out.send(BackendEvent::Exited { code, signal });
            });
            (h, done)
        });

        let tx_err = event_tx;
        let stderr_thread = stderr.map(|err| {
            let done = Arc::new(AtomicBool::new(false));
            let done_cl = Arc::clone(&done);
            let h = thread::spawn(move || {
                let _guard = DoneGuard(done_cl);
                let reader = BufReader::new(err);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        let _ = tx_err.send(BackendEvent::Log(trimmed.to_string()));
                    }
                }
            });
            (h, done)
        });

        Ok(Self {
            child: child_arc,
            stdout_thread,
            stderr_thread,
            preview_socket_path: params.linux_preview_socket.clone(),
        })
    }

    pub fn stop(&mut self) {
        if let Ok(mut guard) = self.child.lock() {
            if let Some(ref mut child) = *guard {
                #[cfg(unix)]
                {
                    // Send SIGINT first so Linux CLI cleanly closes V4L2 and unlinks preview socket.
                    let pid = child.id();
                    let _ = Command::new("kill")
                        .args(["-INT", &pid.to_string()])
                        .status();
                    for _ in 0..15 {
                        if let Ok(Some(_)) = child.try_wait() {
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            *guard = None;
        }
        if let Some((h, done)) = self.stdout_thread.take() {
            join_bounded(h, &done, Duration::from_millis(800));
        }
        if let Some((h, done)) = self.stderr_thread.take() {
            join_bounded(h, &done, Duration::from_millis(800));
        }
        if let Some(ref p) = self.preview_socket_path {
            let _ = std::fs::remove_file(p);
        }
    }
}

impl Drop for BackendRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn parse_status_json(line: &str) -> Option<BackendState> {
    let parsed: StatusJsonLine = serde_json::from_str(line).ok()?;
    if parsed.msg_type != "status" {
        return None;
    }
    match parsed.state.as_str() {
        "waiting_device" => Some(BackendState::WaitingDevice(
            parsed.detail.unwrap_or_else(|| "Android 端末を待機中".to_string()),
        )),
        "waiting_app" => Some(BackendState::WaitingApp(
            parsed.detail.unwrap_or_else(|| "YoriCamera アプリ待機中".to_string()),
        )),
        "streaming" => Some(BackendState::Streaming {
            src_width: parsed.src_width.unwrap_or(0),
            src_height: parsed.src_height.unwrap_or(0),
            canvas_width: parsed.canvas_width.unwrap_or(0),
            canvas_height: parsed.canvas_height.unwrap_or(0),
            rotation: parsed.rotation.unwrap_or(0),
            fps: parsed.fps.unwrap_or(0.0),
        }),
        "error" => Some(BackendState::Error(
            parsed.detail.unwrap_or_else(|| "不明なエラー".to_string()),
        )),
        "stopped" => Some(BackendState::Stopped),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_backend_status_ndjson() {
        let s = parse_status_json(
            r#"{"type":"status","state":"streaming","src_width":1920,"src_height":1080,"canvas_width":1920,"canvas_height":1080,"rotation":90,"fps":29.9}"#,
        )
        .unwrap();
        assert_eq!(
            s,
            BackendState::Streaming {
                src_width: 1920,
                src_height: 1080,
                canvas_width: 1920,
                canvas_height: 1080,
                rotation: 90,
                fps: 29.9,
            }
        );

        let e = parse_status_json(r#"{"type":"status","state":"error","detail":"no device"}"#)
            .unwrap();
        assert_eq!(e, BackendState::Error("no device".to_string()));
    }
}

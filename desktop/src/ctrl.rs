use crate::adb;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
pub struct AndroidCameraState {
    pub lens: Option<String>,
    #[serde(default)]
    pub available_lenses: Vec<String>,
    #[serde(default)]
    pub resolution: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub available_resolutions: Vec<String>,
    #[serde(default)]
    pub fps: u32,
    #[serde(default)]
    pub available_fps: Vec<u32>,
    #[serde(default)]
    pub bitrate_mbps: u32,
    #[serde(default)]
    pub actual_fps: u32,
    #[serde(default)]
    pub streaming: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ControlSetCommand {
    #[serde(rename = "type")]
    pub msg_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate_mbps: Option<u32>,
}

impl ControlSetCommand {
    pub fn lens(lens: impl Into<String>) -> Self {
        Self {
            msg_type: "set",
            lens: Some(lens.into()),
            resolution: None,
            fps: None,
            bitrate_mbps: None,
        }
    }

    pub fn resolution(res: impl Into<String>) -> Self {
        Self {
            msg_type: "set",
            lens: None,
            resolution: Some(res.into()),
            fps: None,
            bitrate_mbps: None,
        }
    }

    pub fn fps(fps: u32) -> Self {
        Self {
            msg_type: "set",
            lens: None,
            resolution: None,
            fps: Some(fps),
            bitrate_mbps: None,
        }
    }

    pub fn bitrate_mbps(mbps: u32) -> Self {
        Self {
            msg_type: "set",
            lens: None,
            resolution: None,
            fps: None,
            bitrate_mbps: Some(mbps),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ControlEvent {
    Connected,
    Disconnected,
    State(AndroidCameraState),
    Error(String),
}

#[derive(Debug, Deserialize)]
struct IncomingMessage {
    #[serde(rename = "type")]
    msg_type: String,
    #[serde(flatten)]
    state: AndroidCameraState,
    message: Option<String>,
}

struct DoneGuard(Arc<AtomicBool>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

pub struct ControlClient {
    stop_flag: Arc<AtomicBool>,
    done_flag: Arc<AtomicBool>,
    cmd_tx: Sender<ControlSetCommand>,
    worker: Option<JoinHandle<()>>,
}

impl ControlClient {
    pub fn start(
        serial: Option<String>,
        ctrl_port: u16,
        event_tx: Sender<ControlEvent>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let done_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let done_clone = Arc::clone(&done_flag);
        let (cmd_tx, cmd_rx) = mpsc::channel::<ControlSetCommand>();

        let worker = thread::spawn(move || {
            let _done = DoneGuard(done_clone);
            run_control_loop(stop_clone, serial, ctrl_port, cmd_rx, event_tx);
        });

        Self {
            stop_flag,
            done_flag,
            cmd_tx,
            worker: Some(worker),
        }
    }

    pub fn send(&self, cmd: ControlSetCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn signal_stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            let deadline = Instant::now() + Duration::from_millis(600);
            while !self.done_flag.load(Ordering::Acquire) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
            if self.done_flag.load(Ordering::Acquire) {
                let _ = h.join();
            }
            // If `adb forward` is currently stalled, detach so the UI thread never freezes;
            // the worker checks `stop_flag` immediately after the call returns and exits.
        }
    }
}

impl Drop for ControlClient {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_control_loop(
    stop: Arc<AtomicBool>,
    serial: Option<String>,
    ctrl_port: u16,
    cmd_rx: Receiver<ControlSetCommand>,
    event_tx: Sender<ControlEvent>,
) {
    while !stop.load(Ordering::Relaxed) {
        if adb::forward_socket(serial.as_deref(), ctrl_port, "yoricamera_ctrl").is_err() {
            sleep_interruptible(&stop, 800);
            continue;
        }
        if stop.load(Ordering::Relaxed) {
            break;
        }

        let addr = SocketAddr::from(([127, 0, 0, 1], ctrl_port));
        let Ok(stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
            sleep_interruptible(&stop, 800);
            continue;
        };
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

        let Ok(mut writer) = stream.try_clone() else {
            sleep_interruptible(&stop, 500);
            continue;
        };

        let _ = event_tx.send(ControlEvent::Connected);
        let _ = writer.write_all(b"{\"type\":\"get_state\"}\n");
        let _ = writer.flush();

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        let mut got_any_line = false;

        while !stop.load(Ordering::Relaxed) {
            // Drain outgoing remote control commands first
            while let Ok(cmd) = cmd_rx.try_recv() {
                if let Ok(mut json) = serde_json::to_string(&cmd) {
                    json.push('\n');
                    if writer.write_all(json.as_bytes()).is_err() || writer.flush().is_err() {
                        break;
                    }
                }
            }

            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break, // EOF
                Ok(_) => {
                    got_any_line = true;
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(msg) = serde_json::from_str::<IncomingMessage>(trimmed) {
                        match msg.msg_type.as_str() {
                            "state" => {
                                let _ = event_tx.send(ControlEvent::State(msg.state));
                            }
                            "error" => {
                                if let Some(m) = msg.message {
                                    let _ = event_tx.send(ControlEvent::Error(m));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(_) => break,
            }
        }

        let _ = event_tx.send(ControlEvent::Disconnected);
        sleep_interruptible(&stop, if got_any_line { 500 } else { 1000 });
    }
}

fn sleep_interruptible(stop: &AtomicBool, total_ms: u64) {
    let mut rem = total_ms;
    while rem > 0 && !stop.load(Ordering::Relaxed) {
        let step = rem.min(100);
        thread::sleep(Duration::from_millis(step));
        rem -= step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_android_state_json() {
        let raw = r#"{"type":"state","lens":"back","available_lenses":["front","back","wide"],"resolution":"1080p","width":1920,"height":1080,"available_resolutions":["720p","1080p"],"fps":60,"available_fps":[30,60],"bitrate_mbps":8,"actual_fps":59,"streaming":true}"#;
        let msg: IncomingMessage = serde_json::from_str(raw).unwrap();
        assert_eq!(msg.msg_type, "state");
        assert_eq!(msg.state.lens.as_deref(), Some("back"));
        assert_eq!(msg.state.available_lenses, vec!["front", "back", "wide"]);
        assert_eq!(msg.state.resolution, "1080p");
        assert_eq!(msg.state.fps, 60);
        assert_eq!(msg.state.bitrate_mbps, 8);
        assert!(msg.state.streaming);
    }

    #[test]
    fn serializes_set_command_cleanly() {
        let json = serde_json::to_string(&ControlSetCommand::lens("front")).unwrap();
        assert_eq!(json, r#"{"type":"set","lens":"front"}"#);
    }

    #[test]
    fn control_client_stop_is_bounded_even_without_device() {
        let (tx, _rx) = mpsc::channel();
        let mut client =
            ControlClient::start(Some("NON_EXISTENT_TEST_SERIAL".to_string()), 19346, tx);
        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        client.stop();
        assert!(start.elapsed() < Duration::from_millis(900));
    }
}

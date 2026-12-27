use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAGIC_NV12: u32 = 0x4D43_5259; // 'YRCM' (Windows \\.\pipe\YoriCameraVideo)
const MAGIC_I420: u32 = 0x3032_3459; // 'Y420' (Linux --preview-socket)
const HEADER_LEN: usize = 24;
const MAX_WIDTH: u32 = 3840;
const MAX_HEIGHT: u32 = 2160;
const MAX_PAYLOAD: usize = (MAX_WIDTH as usize) * (MAX_HEIGHT as usize) * 3 / 2;

#[derive(Debug, Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

#[derive(Default)]
pub struct SharedPreview {
    latest: Mutex<Option<PreviewFrame>>,
}

impl SharedPreview {
    pub fn store(&self, frame: PreviewFrame) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = Some(frame);
        }
    }

    pub fn take_if_newer(&self, last_seq: u64) -> Option<PreviewFrame> {
        let guard = self.latest.lock().ok()?;
        let frame = guard.as_ref()?;
        if frame.seq > last_seq {
            Some(frame.clone())
        } else {
            None
        }
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.latest.lock() {
            *guard = None;
        }
    }
}

pub struct PreviewReceiver {
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl PreviewReceiver {
    pub fn start(
        linux_socket_path: Option<PathBuf>,
        shared: Arc<SharedPreview>,
    ) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);
        let worker = thread::spawn(move || {
            run_preview_loop(stop_clone, linux_socket_path, shared);
        });
        Self {
            stop_flag,
            worker: Some(worker),
        }
    }

    pub fn signal_stop(&self) {
        self.stop_flag.store(true, Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for PreviewReceiver {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_preview_loop(
    stop: Arc<AtomicBool>,
    linux_socket_path: Option<PathBuf>,
    shared: Arc<SharedPreview>,
) {
    let mut seq: u64 = 0;
    let mut payload_buf: Vec<u8> = Vec::new();
    let mut last_convert = Instant::now() - Duration::from_secs(1);

    while !stop.load(Ordering::Relaxed) {
        #[cfg(unix)]
        let mut reader = {
            let Some(ref path) = linux_socket_path else {
                sleep_interruptible(&stop, 200);
                continue;
            };
            match std::os::unix::net::UnixStream::connect(path) {
                Ok(stream) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
                    stream
                }
                Err(_) => {
                    sleep_interruptible(&stop, 150);
                    continue;
                }
            }
        };

        #[cfg(windows)]
        let mut reader = {
            let _ = &linux_socket_path;
            match std::fs::OpenOptions::new()
                .read(true)
                .open(r"\\.\pipe\YoriCameraVideo")
            {
                Ok(file) => file,
                Err(_) => {
                    sleep_interruptible(&stop, 150);
                    continue;
                }
            }
        };

        let mut hdr = [0u8; HEADER_LEN];
        while !stop.load(Ordering::Relaxed) {
            if !read_exact_interruptible(&mut reader, &mut hdr, &stop) {
                break;
            }
            let magic = u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]);
            let width = u32::from_le_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]);
            let height = u32::from_le_bytes([hdr[8], hdr[9], hdr[10], hdr[11]]);
            let payload_len = u32::from_le_bytes([hdr[12], hdr[13], hdr[14], hdr[15]]) as usize;

            if (magic != MAGIC_NV12 && magic != MAGIC_I420)
                || width < 2
                || height < 2
                || (width & 1) != 0
                || (height & 1) != 0
                || width > MAX_WIDTH
                || height > MAX_HEIGHT
            {
                break;
            }
            let expected = (width as usize) * (height as usize) * 3 / 2;
            if payload_len != expected || payload_len > MAX_PAYLOAD {
                break;
            }
            if payload_buf.len() != payload_len {
                payload_buf.resize(payload_len, 0);
            }
            if !read_exact_interruptible(&mut reader, &mut payload_buf, &stop) {
                break;
            }

            // Cap preview conversion/upload at ~30 fps so GUI stays ultra-lightweight
            // even while OBS / Discord receive full 60 fps directly from the virtual camera.
            let now = Instant::now();
            if now.duration_since(last_convert) < Duration::from_millis(30) {
                continue;
            }
            last_convert = now;

            let (out_w, out_h, rgba) = if magic == MAGIC_NV12 {
                nv12_to_preview_rgba(&payload_buf, width, height)
            } else {
                i420_to_preview_rgba(&payload_buf, width, height)
            };

            seq += 1;
            shared.store(PreviewFrame {
                width: out_w,
                height: out_h,
                rgba,
                seq,
            });
        }

        sleep_interruptible(&stop, 120);
    }
}

fn sleep_interruptible(stop: &AtomicBool, total_ms: u64) {
    let mut rem = total_ms;
    while rem > 0 && !stop.load(Ordering::Relaxed) {
        let step = rem.min(20);
        thread::sleep(Duration::from_millis(step));
        rem -= step;
    }
}

#[cfg(not(windows))]
fn read_exact_interruptible<R: Read>(reader: &mut R, buf: &mut [u8], stop: &AtomicBool) -> bool {
    let mut off = 0;
    while off < buf.len() {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        match reader.read(&mut buf[off..]) {
            Ok(0) => return false,
            Ok(n) => off += n,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut
                    || e.kind() == std::io::ErrorKind::Interrupted =>
            {
                continue;
            }
            Err(_) => return false,
        }
    }
    true
}

#[cfg(windows)]
fn read_exact_interruptible(file: &mut std::fs::File, buf: &mut [u8], stop: &AtomicBool) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;

    let raw = file.as_raw_handle() as HANDLE;
    let mut off = 0;
    while off < buf.len() {
        if stop.load(Ordering::Relaxed) {
            return false;
        }
        let mut avail: u32 = 0;
        let ok = unsafe {
            PeekNamedPipe(
                raw,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut avail,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return false;
        }
        if avail == 0 {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let to_read = (buf.len() - off).min(avail as usize);
        match file.read(&mut buf[off..off + to_read]) {
            Ok(0) => return false,
            Ok(n) => off += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return false,
        }
    }
    true
}

#[inline]
fn clamp_u8(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

#[inline]
fn yuv_to_rgb(y: u8, u: u8, v: u8) -> (u8, u8, u8) {
    let c = (y as i32) - 16;
    let d = (u as i32) - 128;
    let e = (v as i32) - 128;
    let r = (298 * c + 409 * e + 128) >> 8;
    let g = (298 * c - 100 * d - 208 * e + 128) >> 8;
    let b = (298 * c + 516 * d + 128) >> 8;
    (clamp_u8(r), clamp_u8(g), clamp_u8(b))
}

/// Converts packed NV12 to RGBA, subsampling by 2x when width > 960 for low-CPU preview.
pub fn nv12_to_preview_rgba(nv12: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    let step: usize = if width > 960 { 2 } else { 1 };
    let sw = width as usize;
    let sh = height as usize;
    let dw = sw / step;
    let dh = sh / step;

    let y_plane = &nv12[..sw * sh];
    let uv_plane = &nv12[sw * sh..];
    let mut out = vec![255u8; dw * dh * 4];

    for dy in 0..dh {
        let sy = dy * step;
        let y_row = &y_plane[sy * sw..(sy + 1) * sw];
        let uv_row = &uv_plane[(sy / 2) * sw..((sy / 2) + 1) * sw];
        let dst_row = &mut out[dy * dw * 4..(dy + 1) * dw * 4];

        for dx in 0..dw {
            let sx = dx * step;
            let uv_idx = sx & !1;
            let (r, g, b) = yuv_to_rgb(y_row[sx], uv_row[uv_idx], uv_row[uv_idx + 1]);
            let o = dx * 4;
            dst_row[o] = r;
            dst_row[o + 1] = g;
            dst_row[o + 2] = b;
            dst_row[o + 3] = 255;
        }
    }

    (dw as u32, dh as u32, out)
}

/// Converts packed I420 (YUV420P) to RGBA, subsampling by 2x when width > 960 for low-CPU preview.
pub fn i420_to_preview_rgba(i420: &[u8], width: u32, height: u32) -> (u32, u32, Vec<u8>) {
    let step: usize = if width > 960 { 2 } else { 1 };
    let sw = width as usize;
    let sh = height as usize;
    let cw = sw / 2;
    let ch = sh / 2;
    let dw = sw / step;
    let dh = sh / step;

    let y_plane = &i420[..sw * sh];
    let u_plane = &i420[sw * sh..sw * sh + cw * ch];
    let v_plane = &i420[sw * sh + cw * ch..];
    let mut out = vec![255u8; dw * dh * 4];

    for dy in 0..dh {
        let sy = dy * step;
        let y_row = &y_plane[sy * sw..(sy + 1) * sw];
        let u_row = &u_plane[(sy / 2) * cw..((sy / 2) + 1) * cw];
        let v_row = &v_plane[(sy / 2) * cw..((sy / 2) + 1) * cw];
        let dst_row = &mut out[dy * dw * 4..(dy + 1) * dw * 4];

        for dx in 0..dw {
            let sx = dx * step;
            let (r, g, b) = yuv_to_rgb(y_row[sx], u_row[sx / 2], v_row[sx / 2]);
            let o = dx * 4;
            dst_row[o] = r;
            dst_row[o + 1] = g;
            dst_row[o + 2] = b;
            dst_row[o + 3] = 255;
        }
    }

    (dw as u32, dh as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_nv12_and_i420_white_and_black_accurately() {
        // 4x2 broadcast white (Y=235, U=128, V=128)
        let mut nv12 = vec![0u8; 4 * 2 * 3 / 2];
        nv12[..8].fill(235);
        nv12[8..].fill(128);
        let (w, h, rgba) = nv12_to_preview_rgba(&nv12, 4, 2);
        assert_eq!((w, h), (4, 2));
        assert!(rgba[0] >= 253 && rgba[1] >= 253 && rgba[2] >= 253 && rgba[3] == 255);

        // 4x2 broadcast black (Y=16, U=128, V=128) in I420
        let mut i420 = vec![0u8; 4 * 2 * 3 / 2];
        i420[..8].fill(16);
        i420[8..].fill(128);
        let (w2, h2, rgba2) = i420_to_preview_rgba(&i420, 4, 2);
        assert_eq!((w2, h2), (4, 2));
        assert_eq!(&rgba2[0..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn subsamples_1080p_to_960x540() {
        let mut nv12 = vec![128u8; 1920 * 1080 * 3 / 2];
        nv12[..1920 * 1080].fill(128);
        let (w, h, rgba) = nv12_to_preview_rgba(&nv12, 1920, 1080);
        assert_eq!((w, h), (960, 540));
        assert_eq!(rgba.len(), 960 * 540 * 4);
    }

    #[test]
    fn preview_receiver_stops_promptly_when_idle() {
        let shared = Arc::new(SharedPreview::default());
        let mut rx = PreviewReceiver::start(None, shared);
        thread::sleep(Duration::from_millis(30));
        let start = Instant::now();
        rx.stop();
        assert!(start.elapsed() < Duration::from_millis(200));
    }
}

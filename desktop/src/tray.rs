use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleStream,
    Quit,
}

/// Generates a crisp anti-aliased YoriCamera lens icon matching `assets/yoricamera.ico`
/// (Carbon Dark rounded tile + white outer ring + silver aperture ring + Electric Blue core & live pip).
pub fn generate_icon_rgba(size: u32) -> Vec<u8> {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let inv_s = 1.0 / s;
    let aa = 0.85 * inv_s;
    let small_boost = if size <= 24 {
        1.25
    } else if size <= 48 {
        1.12
    } else {
        1.0
    };

    let blend = |dst: [f32; 4], rgb: [f32; 3], a: f32| -> [f32; 4] {
        let sa = a.clamp(0.0, 1.0);
        if sa <= 0.0 {
            return dst;
        }
        let out_a = sa + dst[3] * (1.0 - sa);
        if out_a <= 1e-6 {
            return [0.0; 4];
        }
        [
            (rgb[0] * sa + dst[0] * dst[3] * (1.0 - sa)) / out_a,
            (rgb[1] * sa + dst[1] * dst[3] * (1.0 - sa)) / out_a,
            (rgb[2] * sa + dst[2] * dst[3] * (1.0 - sa)) / out_a,
            out_a,
        ]
    };

    for y in 0..size {
        for x in 0..size {
            let nx = (x as f32 + 0.5) * inv_s - 0.5;
            let ny = (y as f32 + 0.5) * inv_s - 0.5;
            let mut col = [0.0f32; 4];

            // Rounded square Carbon Dark tile
            let qx = nx.abs() - (0.46 - 0.115);
            let qy = ny.abs() - (0.46 - 0.115);
            let d_box = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - 0.115;
            let a_box = (0.5 - d_box / aa).clamp(0.0, 1.0);
            if a_box > 0.0 {
                col = blend(col, [23.0 / 255.0, 26.0 / 255.0, 32.0 / 255.0], a_box);
                let rim_w = (1.15 * inv_s).max(0.015);
                let d_rim = (d_box + rim_w * 0.5).abs() - rim_w * 0.5;
                let a_rim = (0.5 - d_rim / aa).clamp(0.0, 1.0) * 0.85 * a_box;
                col = blend(col, [52.0 / 255.0, 58.0 / 255.0, 70.0 / 255.0], a_rim);
            }

            let dist = nx.hypot(ny);
            // Outer white lens ring
            let d_outer = (dist - 0.295).abs() - 0.025 * small_boost;
            col = blend(col, [1.0, 1.0, 1.0], (0.5 - d_outer / aa).clamp(0.0, 1.0));

            // Inner silver aperture ring
            let d_inner = (dist - 0.172).abs() - 0.0155 * small_boost;
            col = blend(
                col,
                [208.0 / 255.0, 209.0 / 255.0, 210.0 / 255.0],
                (0.5 - d_inner / aa).clamp(0.0, 1.0),
            );

            // Electric Blue optical core
            let d_core = dist - 0.078 * if size <= 24 { 1.12 } else { 1.0 };
            col = blend(
                col,
                [62.0 / 255.0, 106.0 / 255.0, 225.0 / 255.0],
                (0.5 - d_core / aa).clamp(0.0, 1.0),
            );

            // Top-right live indicator pip
            let d_pip = (nx - 0.255).hypot(ny + 0.255) - 0.044 * if size <= 24 { 1.2 } else { 1.0 };
            col = blend(
                col,
                [62.0 / 255.0, 106.0 / 255.0, 225.0 / 255.0],
                (0.5 - d_pip / aa).clamp(0.0, 1.0),
            );

            let idx = ((y * size + x) * 4) as usize;
            data[idx] = (col[0].clamp(0.0, 1.0) * 255.0).round() as u8;
            data[idx + 1] = (col[1].clamp(0.0, 1.0) * 255.0).round() as u8;
            data[idx + 2] = (col[2].clamp(0.0, 1.0) * 255.0).round() as u8;
            data[idx + 3] = (col[3].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    data
}

#[cfg(target_os = "linux")]
pub struct SystemTray {
    _handle: Option<ksni::blocking::Handle<LinuxTray>>,
}

#[cfg(target_os = "linux")]
struct LinuxTray {
    tx: Sender<TrayAction>,
    streaming: bool,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxTray {
    fn id(&self) -> String {
        "dev.yoricamera.desktop".to_string()
    }

    fn title(&self) -> String {
        if self.streaming {
            "YoriCamera (配信中)".to_string()
        } else {
            "YoriCamera".to_string()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let size = 32i32;
        let rgba = generate_icon_rgba(size as u32);
        // ksni expects ARGB32 big-endian (A, R, G, B per pixel)
        let mut argb = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            argb.push(px[3]);
            argb.push(px[0]);
            argb.push(px[1]);
            argb.push(px[2]);
        }
        vec![ksni::Icon {
            width: size,
            height: size,
            data: argb,
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        let toggle_label = if self.streaming {
            "配信を停止"
        } else {
            "配信を開始"
        };
        vec![
            StandardItem {
                label: "YoriCamera を表示".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: toggle_label.to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ToggleStream);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "終了".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(target_os = "linux")]
impl SystemTray {
    pub fn spawn(tx: Sender<TrayAction>) -> Self {
        use ksni::blocking::TrayMethods;
        let tray = LinuxTray {
            tx,
            streaming: false,
        };
        let handle = tray.spawn().ok();
        Self { _handle: handle }
    }

    pub fn set_streaming(&self, streaming: bool) {
        if let Some(ref h) = self._handle {
            let _ = h.update(move |t| {
                t.streaming = streaming;
            });
        }
    }
}

#[cfg(target_os = "windows")]
pub struct SystemTray {
    _thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "windows")]
impl SystemTray {
    pub fn spawn(tx: Sender<TrayAction>) -> Self {
        let handle = std::thread::spawn(move || {
            use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
            use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                DispatchMessageW, GetMessageW, TranslateMessage, MSG,
            };

            let menu = Menu::new();
            let item_show = MenuItem::new("YoriCamera を表示", true, None);
            let item_toggle = MenuItem::new("配信の開始 / 停止", true, None);
            let item_quit = MenuItem::new("終了", true, None);
            let _ = menu.append(&item_show);
            let _ = menu.append(&item_toggle);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&item_quit);

            let rgba = generate_icon_rgba(32);
            let Ok(icon) = Icon::from_rgba(rgba, 32, 32) else {
                return;
            };
            let Ok(_tray) = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("YoriCamera")
                .with_icon(icon)
                .build()
            else {
                return;
            };

            let show_id = item_show.id().clone();
            let toggle_id = item_toggle.id().clone();
            let quit_id = item_quit.id().clone();
            let tx_menu = tx.clone();
            MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
                if ev.id == show_id {
                    let _ = tx_menu.send(TrayAction::ShowWindow);
                } else if ev.id == toggle_id {
                    let _ = tx_menu.send(TrayAction::ToggleStream);
                } else if ev.id == quit_id {
                    let _ = tx_menu.send(TrayAction::Quit);
                }
            }));

            let tx_click = tx;
            TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = ev
                {
                    let _ = tx_click.send(TrayAction::ShowWindow);
                }
            }));

            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });

        Self {
            _thread: Some(handle),
        }
    }

    pub fn set_streaming(&self, _streaming: bool) {}
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
pub struct SystemTray;

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
impl SystemTray {
    pub fn spawn(_tx: Sender<TrayAction>) -> Self {
        Self
    }
    pub fn set_streaming(&self, _streaming: bool) {}
}

use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleStream,
    Quit,
}

/// Generates a crisp square camera lens icon (Carbon Dark circle + Electric Blue lens ring).
pub fn generate_icon_rgba(size: u32) -> Vec<u8> {
    let mut data = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    let r_outer = size as f32 * 0.46;
    let r_ring_outer = size as f32 * 0.28;
    let r_ring_inner = size as f32 * 0.16;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;

            if d <= r_ring_inner {
                // Inner lens glass (Obsidian)
                data[idx] = 15;
                data[idx + 1] = 17;
                data[idx + 2] = 21;
                data[idx + 3] = 255;
            } else if d <= r_ring_outer {
                // Electric Blue (#3E6AE1)
                data[idx] = 62;
                data[idx + 1] = 106;
                data[idx + 2] = 225;
                data[idx + 3] = 255;
            } else if d <= r_outer {
                // Carbon Dark (#171A20)
                data[idx] = 23;
                data[idx + 1] = 26;
                data[idx + 2] = 32;
                data[idx + 3] = 255;
            }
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

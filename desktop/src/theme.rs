use iced::widget::{button, container, pick_list, toggler};
use iced::{Border, Color, Shadow, Theme};

// Tesla-inspired YoriCamera dark palette (DESIGN.md §2 & §10)
pub const OBSIDIAN: Color = Color::from_rgb(0.059, 0.067, 0.082); // #0F1115
pub const CARBON_DARK: Color = Color::from_rgb(0.090, 0.102, 0.125); // #171A20
pub const SURFACE_ELEVATED: Color = Color::from_rgb(0.125, 0.141, 0.173); // #20242C
pub const SURFACE_HOVER: Color = Color::from_rgb(0.165, 0.184, 0.224); // #2A2F39
pub const BORDER_SUBTLE: Color = Color::from_rgb(0.180, 0.200, 0.243); // #2E333E

pub const ELECTRIC_BLUE: Color = Color::from_rgb(0.243, 0.416, 0.882); // #3E6AE1
pub const ELECTRIC_BLUE_HOVER: Color = Color::from_rgb(0.204, 0.357, 0.780); // #345BC7
pub const STOP_SURFACE: Color = Color::from_rgb(0.200, 0.125, 0.141); // muted stop surface
pub const STOP_TEXT: Color = Color::from_rgb(0.957, 0.569, 0.569); // restrained coral-red

pub const TEXT_PRIMARY: Color = Color::WHITE;
pub const TEXT_SECONDARY: Color = Color::from_rgb(0.816, 0.820, 0.824); // #D0D1D2
pub const TEXT_MUTED: Color = Color::from_rgb(0.557, 0.557, 0.557); // #8E8E8E

pub const LIVE_DOT: Color = Color::from_rgb(0.133, 0.773, 0.369); // #22C55E
pub const WARN_DOT: Color = Color::from_rgb(0.918, 0.702, 0.031); // #EAB308

pub fn app_theme() -> Theme {
    Theme::Dark
}

pub fn root_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(OBSIDIAN.into()),
        text_color: Some(TEXT_PRIMARY),
        ..Default::default()
    }
}

pub fn sidebar_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(CARBON_DARK.into()),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn preview_stage_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(OBSIDIAN.into()),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn status_pill_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Color { a: 0.82, ..CARBON_DARK }.into()),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 4.0.into(),
        },
        text_color: Some(TEXT_PRIMARY),
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn dot_container(color: Color) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(color.into()),
        border: Border {
            radius: 999.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

pub fn primary_cta_button(is_running: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, txt) = if is_running {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (Color::from_rgb(0.26, 0.15, 0.17), STOP_TEXT)
                }
                _ => (STOP_SURFACE, STOP_TEXT),
            }
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (ELECTRIC_BLUE_HOVER, TEXT_PRIMARY)
                }
                button::Status::Disabled => (SURFACE_ELEVATED, TEXT_MUTED),
                _ => (ELECTRIC_BLUE, TEXT_PRIMARY),
            }
        };
        button::Style {
            background: Some(bg.into()),
            text_color: txt,
            border: Border {
                color: if is_running {
                    Color::from_rgb(0.45, 0.22, 0.24)
                } else {
                    Color::TRANSPARENT
                },
                width: if is_running { 1.0 } else { 0.0 },
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn segment_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, txt, border_col) = if selected {
            (ELECTRIC_BLUE, TEXT_PRIMARY, ELECTRIC_BLUE)
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => {
                    (SURFACE_HOVER, TEXT_PRIMARY, BORDER_SUBTLE)
                }
                button::Status::Disabled => (CARBON_DARK, TEXT_MUTED, BORDER_SUBTLE),
                _ => (SURFACE_ELEVATED, TEXT_SECONDARY, BORDER_SUBTLE),
            }
        };
        button::Style {
            background: Some(bg.into()),
            text_color: txt,
            border: Border {
                color: border_col,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: Shadow::default(),
            snap: true,
        }
    }
}

pub fn subtle_button(_theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => SURFACE_HOVER,
        _ => SURFACE_ELEVATED,
    };
    button::Style {
        background: Some(bg.into()),
        text_color: TEXT_SECONDARY,
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 4.0.into(),
        },
        shadow: Shadow::default(),
        snap: true,
    }
}

pub fn device_pick_list(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let bg = match status {
        pick_list::Status::Hovered | pick_list::Status::Opened { .. } => SURFACE_HOVER,
        _ => SURFACE_ELEVATED,
    };
    pick_list::Style {
        text_color: TEXT_PRIMARY,
        placeholder_color: TEXT_MUTED,
        handle_color: TEXT_SECONDARY,
        background: bg.into(),
        border: Border {
            color: BORDER_SUBTLE,
            width: 1.0,
            radius: 4.0.into(),
        },
    }
}

pub fn sleek_toggler(_theme: &Theme, status: toggler::Status) -> toggler::Style {
    let is_toggled = matches!(
        status,
        toggler::Status::Active { is_toggled: true }
            | toggler::Status::Hovered { is_toggled: true }
            | toggler::Status::Disabled { is_toggled: true }
    );
    toggler::Style {
        background: if is_toggled {
            ELECTRIC_BLUE.into()
        } else {
            SURFACE_ELEVATED.into()
        },
        background_border_width: 1.0,
        background_border_color: if is_toggled {
            ELECTRIC_BLUE
        } else {
            BORDER_SUBTLE
        },
        foreground: TEXT_PRIMARY.into(),
        foreground_border_width: 0.0,
        foreground_border_color: Color::TRANSPARENT,
        text_color: Some(TEXT_SECONDARY),
        border_radius: Some(999.0.into()),
        padding_ratio: 0.15,
    }
}

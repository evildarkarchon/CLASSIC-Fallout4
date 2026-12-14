//! Variant A — Command Workbench dark visual system and palette tokens.
//!
//! All colors, radii, typography, and reusable widget styles for `classic-iced` are centralized
//! here so every workspace, modal, and status bar shares one coherent visual language.

use iced::font::{Family, Style as FontStyle, Weight};
use iced::theme::Palette;
use iced::widget::{button, checkbox, container, progress_bar, rule, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector};

/// Variant A — Command Workbench palette tokens.
pub mod palette {
    use iced::Color;

    /// Construct a `Color` from a 24-bit RGB hex integer (`0xRRGGBB`).
    pub const fn rgb_hex(hex: u32) -> Color {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Color::from_rgb(r, g, b)
    }

    /// Construct a `Color` from a 24-bit RGB hex integer and explicit alpha (`0.0..=1.0`).
    pub const fn rgba_hex(hex: u32, alpha: f32) -> Color {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Color::from_rgba(r, g, b, alpha)
    }

    // Backgrounds
    pub const BG_CANVAS: Color = rgb_hex(0x12151B);
    pub const BG_RAIL: Color = rgb_hex(0x0E1116);
    pub const BG_SURFACE: Color = rgb_hex(0x181D25);
    pub const BG_SURFACE_ELEVATED: Color = rgb_hex(0x202733);
    pub const BG_INPUT: Color = rgb_hex(0x0F1319);
    pub const BG_HOVER: Color = rgb_hex(0x252D3B);
    pub const BG_SELECTED: Color = rgba_hex(0x4ADE62, 0.11);
    pub const BG_MODAL_BACKDROP: Color = Color::from_rgba(0.03, 0.04, 0.06, 0.72);

    // Borders
    pub const BORDER_SUBTLE: Color = rgb_hex(0x252D3A);
    pub const BORDER_STRONG: Color = rgb_hex(0x354154);

    // Text
    pub const TEXT_PRIMARY: Color = rgb_hex(0xE6ECF3);
    pub const TEXT_SECONDARY: Color = rgb_hex(0x9AA7B8);
    pub const TEXT_MUTED: Color = rgb_hex(0x6C788A);

    // Accents
    pub const ACCENT_PRIMARY: Color = rgb_hex(0x4ADE62);
    pub const ACCENT_PRIMARY_HOVER: Color = rgb_hex(0x64EA7A);
    pub const ACCENT_PRIMARY_BORDER: Color = rgb_hex(0x2DA844);
    pub const ACCENT_PRIMARY_FG: Color = rgb_hex(0x09170C);
    pub const ACCENT_LINK: Color = rgb_hex(0x58A6FF);

    // Severities
    pub const SEVERITY_WARN: Color = rgb_hex(0xE8B339);
    pub const SEVERITY_WARN_BG: Color = rgba_hex(0xE8B339, 0.12);
    pub const SEVERITY_WARN_BORDER: Color = rgba_hex(0xE8B339, 0.45);
    pub const SEVERITY_DANGER: Color = rgb_hex(0xFF6B6B);
    pub const SEVERITY_DANGER_BG: Color = rgba_hex(0xFF6B6B, 0.12);
    pub const SEVERITY_DANGER_BORDER: Color = rgba_hex(0xFF6B6B, 0.45);
}

/// Corner radii tokens (px).
pub mod radius {
    /// Small controls, inputs, and badges.
    pub const SM: f32 = 4.0;
    /// Rail items and primary/secondary buttons.
    pub const MD: f32 = 6.0;
    /// Panels, cards, and modal sheets.
    pub const LG: f32 = 8.0;
}

/// Layout geometry constants for the Command Workbench shell.
pub mod layout {
    /// Fixed width of the left labeled navigation rail.
    pub const RAIL_WIDTH: f32 = 196.0;
    /// Left active indicator bar thickness inside rail items.
    pub const RAIL_ACTIVE_BAR_WIDTH: f32 = 3.0;
    /// Compact top context strip height.
    pub const TOP_STRIP_HEIGHT: f32 = 44.0;
    /// Dedicated bottom scan status/progress bar height.
    pub const BOTTOM_BAR_HEIGHT: f32 = 38.0;
}

/// Bundled Inter Regular font (UI & Markdown prose).
pub const INTER: Font = Font::with_name("Inter");

/// Bundled Inter Bold font (headings, labels, buttons).
pub const INTER_BOLD: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Bold,
    style: FontStyle::Normal,
    ..Font::DEFAULT
};

/// Bundled Inter Italic font.
pub const INTER_ITALIC: Font = Font {
    family: Family::Name("Inter"),
    weight: Weight::Normal,
    style: FontStyle::Italic,
    ..Font::DEFAULT
};

/// Monospace font for file paths, timestamps, sizes, telemetry counters, and code blocks.
pub const MONOSPACE: Font = Font::MONOSPACE;

/// Builds the custom Iced [`Theme`] matching the Variant A — Command Workbench palette.
pub fn workbench_theme() -> Theme {
    Theme::custom(
        "CLASSIC Command Workbench",
        Palette {
            background: palette::BG_CANVAS,
            text: palette::TEXT_PRIMARY,
            primary: palette::ACCENT_PRIMARY,
            success: palette::ACCENT_PRIMARY,
            warning: palette::SEVERITY_WARN,
            danger: palette::SEVERITY_DANGER,
        },
    )
}

/// Main workspace canvas background.
pub fn canvas_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_CANVAS)),
        text_color: Some(palette::TEXT_PRIMARY),
        ..Default::default()
    }
}

/// Left navigation rail container (`#0E1116` with subtle right border).
pub fn rail_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_RAIL)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Top context strip or bottom status bar surface (`#181D25` with subtle hairline border).
pub fn chrome_bar_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Primary card / panel surface (`#181D25`, `8px` radius, `1px` subtle border).
pub fn surface_card_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: radius::LG.into(),
        },
        ..Default::default()
    }
}

/// Monospace / code / diagnostic detail block (`#0F1319`, `4px` radius, `1px` subtle border).
pub fn inset_code_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_INPUT)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Persistent amber warning banner (e.g. `Degraded User Settings`, `Deprecated` client).
pub fn warn_banner_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::SEVERITY_WARN_BG)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::SEVERITY_WARN_BORDER,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Non-blocking accent/info top banner (e.g. dismissible `UpdateAvailable` notification).
pub fn info_banner_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SELECTED)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::ACCENT_PRIMARY_BORDER,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Elevated pill badge (`#202733`, `4px` radius).
pub fn badge_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE_ELEVATED)),
        text_color: Some(palette::TEXT_SECONDARY),
        border: Border {
            color: palette::BORDER_STRONG,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Pip-Boy green accent badge (e.g. `FCX MODE`, active indicator).
pub fn accent_badge_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SELECTED)),
        text_color: Some(palette::ACCENT_PRIMARY),
        border: Border {
            color: palette::ACCENT_PRIMARY_BORDER,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Amber warning badge (e.g. degraded status, unsaved badge).
pub fn warn_badge_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::SEVERITY_WARN_BG)),
        text_color: Some(palette::SEVERITY_WARN),
        border: Border {
            color: palette::SEVERITY_WARN_BORDER,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Modal dialog sheet container (`#181D25`, `8px` radius, `1px` strong border + elevation shadow).
pub fn modal_card_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_STRONG,
            width: 1.0,
            radius: radius::LG.into(),
        },
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.55),
            offset: Vector::new(0.0, 12.0),
            blur_radius: 28.0,
        },
        ..Default::default()
    }
}

/// Modal footer strip (`#0E1116` matching `bg.rail`).
pub fn modal_footer_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_RAIL)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: iced::border::Radius {
                top_left: 0.0,
                top_right: 0.0,
                bottom_right: radius::LG,
                bottom_left: radius::LG,
            },
        },
        ..Default::default()
    }
}

/// Active left-rail green accent bar (`3 px` wide).
pub fn rail_active_bar_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::ACCENT_PRIMARY)),
        border: Border {
            radius: 2.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Subtle horizontal/vertical hairline rule (`#252D3A`).
pub fn subtle_rule(_theme: &Theme) -> rule::Style {
    rule::Style {
        color: palette::BORDER_SUBTLE,
        radius: 0.0.into(),
        fill_mode: rule::FillMode::Full,
        snap: true,
    }
}

/// Left navigation rail button style, parameterized by active state.
pub fn rail_item_button(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, text_color) = if active {
            (
                Some(Background::Color(palette::BG_SELECTED)),
                palette::TEXT_PRIMARY,
            )
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => (
                    Some(Background::Color(palette::BG_HOVER)),
                    palette::TEXT_PRIMARY,
                ),
                button::Status::Disabled => (None, palette::TEXT_MUTED),
                button::Status::Active => (None, palette::TEXT_SECONDARY),
            }
        };

        button::Style {
            background: bg,
            text_color,
            border: Border {
                radius: radius::MD.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    }
}

/// Primary Pip-Boy green CTA button (`#4ADE62` fill, `#09170C` dark text).
pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color, border_color) = match status {
        button::Status::Active => (
            palette::ACCENT_PRIMARY,
            palette::ACCENT_PRIMARY_FG,
            palette::ACCENT_PRIMARY_BORDER,
        ),
        button::Status::Hovered => (
            palette::ACCENT_PRIMARY_HOVER,
            palette::ACCENT_PRIMARY_FG,
            palette::ACCENT_PRIMARY_BORDER,
        ),
        button::Status::Pressed => (
            palette::ACCENT_PRIMARY_BORDER,
            palette::ACCENT_PRIMARY_FG,
            palette::ACCENT_PRIMARY_BORDER,
        ),
        button::Status::Disabled => (
            palette::BG_SURFACE_ELEVATED,
            palette::TEXT_MUTED,
            palette::BORDER_SUBTLE,
        ),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Secondary elevated button (`#202733` fill, `#354154` border).
pub fn secondary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color, border_color) = match status {
        button::Status::Active => (
            palette::BG_SURFACE_ELEVATED,
            palette::TEXT_PRIMARY,
            palette::BORDER_STRONG,
        ),
        button::Status::Hovered | button::Status::Pressed => (
            palette::BG_HOVER,
            palette::TEXT_PRIMARY,
            palette::BORDER_STRONG,
        ),
        button::Status::Disabled => (
            palette::BG_SURFACE,
            palette::TEXT_MUTED,
            palette::BORDER_SUBTLE,
        ),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Warning-tinted action button (used inside amber degraded banners).
pub fn warn_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (palette::rgba_hex(0xE8B339, 0.24), palette::SEVERITY_WARN)
        }
        button::Status::Disabled => (palette::BG_SURFACE, palette::TEXT_MUTED),
        button::Status::Active => (palette::SEVERITY_WARN_BG, palette::SEVERITY_WARN),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: palette::SEVERITY_WARN_BORDER,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Destructive button (`#FF6B6B` text/border with subtle red tint).
pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (palette::rgba_hex(0xFF6B6B, 0.24), palette::SEVERITY_DANGER)
        }
        button::Status::Disabled => (palette::BG_SURFACE, palette::TEXT_MUTED),
        button::Status::Active => (palette::SEVERITY_DANGER_BG, palette::SEVERITY_DANGER),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: palette::SEVERITY_DANGER_BORDER,
            width: 1.0,
            radius: radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Transparent clickable link button (`#58A6FF`).
pub fn link_button(_theme: &Theme, status: button::Status) -> button::Style {
    let text_color = match status {
        button::Status::Hovered | button::Status::Pressed => palette::TEXT_PRIMARY,
        button::Status::Disabled => palette::TEXT_MUTED,
        button::Status::Active => palette::ACCENT_LINK,
    };

    button::Style {
        background: None,
        text_color,
        border: Border::default(),
        ..Default::default()
    }
}

/// Compact pill button for top context strip controls.
pub fn pill_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, text_color) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (palette::BG_HOVER, palette::TEXT_PRIMARY)
        }
        button::Status::Disabled => (palette::BG_SURFACE, palette::TEXT_MUTED),
        button::Status::Active => (palette::BG_SURFACE_ELEVATED, palette::TEXT_PRIMARY),
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color,
        border: Border {
            color: palette::BORDER_STRONG,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Primary hero card container with Pip-Boy phosphor green accent border (`Crash Log Scan Run`).
pub fn accent_card_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::ACCENT_PRIMARY_BORDER,
            width: 1.0,
            radius: radius::LG.into(),
        },
        ..Default::default()
    }
}

/// Drop zone interior container (`#0F1319` idle; tinted phosphor green border/fill when hovered).
pub fn drop_zone_container(hovered: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if hovered {
            palette::BG_SELECTED
        } else {
            palette::BG_INPUT
        })),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: if hovered {
                palette::ACCENT_PRIMARY
            } else {
                palette::BORDER_STRONG
            },
            width: if hovered { 2.0 } else { 1.0 },
            radius: radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Elevated staged file/folder chip inside the Targeted Crash Log Queue.
pub fn file_chip_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::BG_SURFACE_ELEVATED)),
        text_color: Some(palette::TEXT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Non-blocking inline acknowledgement/notice strip (`accent` or `warn` tint).
pub fn notice_strip_container(is_warning: bool) -> impl Fn(&Theme) -> container::Style {
    move |_theme| container::Style {
        background: Some(Background::Color(if is_warning {
            palette::SEVERITY_WARN_BG
        } else {
            palette::BG_SELECTED
        })),
        text_color: Some(if is_warning {
            palette::SEVERITY_WARN
        } else {
            palette::ACCENT_PRIMARY
        }),
        border: Border {
            color: if is_warning {
                palette::SEVERITY_WARN_BORDER
            } else {
                palette::ACCENT_PRIMARY_BORDER
            },
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Command Workbench text input style with optional validation-error border override.
pub fn workbench_text_input(
    has_error: bool,
) -> impl Fn(&Theme, text_input::Status) -> text_input::Style {
    move |_theme, status| {
        let border_color = if has_error {
            palette::SEVERITY_DANGER
        } else {
            match status {
                text_input::Status::Focused { .. } => palette::ACCENT_LINK,
                text_input::Status::Hovered => palette::BORDER_STRONG,
                text_input::Status::Disabled => palette::BORDER_SUBTLE,
                text_input::Status::Active => palette::BORDER_STRONG,
            }
        };

        let bg = match status {
            text_input::Status::Disabled => palette::BG_SURFACE,
            _ => palette::BG_INPUT,
        };

        text_input::Style {
            background: Background::Color(bg),
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius::SM.into(),
            },
            icon: palette::TEXT_MUTED,
            placeholder: palette::TEXT_MUTED,
            value: palette::TEXT_PRIMARY,
            selection: palette::rgba_hex(0x58A6FF, 0.30),
        }
    }
}

/// Command Workbench bottom progress bar style (Pip-Boy phosphor green fill over input track).
pub fn scan_progress_bar(_theme: &Theme) -> progress_bar::Style {
    progress_bar::Style {
        background: Background::Color(palette::BG_INPUT),
        bar: Background::Color(palette::ACCENT_PRIMARY),
        border: Border {
            color: palette::BORDER_SUBTLE,
            width: 1.0,
            radius: radius::SM.into(),
        },
    }
}

/// Selectable Results report list row button style.
pub fn results_list_item_button(
    selected: bool,
) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, border_color) = if selected {
            (
                Some(Background::Color(palette::BG_SELECTED)),
                palette::ACCENT_PRIMARY_BORDER,
            )
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => (
                    Some(Background::Color(palette::BG_HOVER)),
                    palette::BORDER_STRONG,
                ),
                button::Status::Disabled | button::Status::Active => (
                    Some(Background::Color(palette::BG_INPUT)),
                    palette::BORDER_SUBTLE,
                ),
            }
        };

        button::Style {
            background: bg,
            text_color: palette::TEXT_PRIMARY,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius::MD.into(),
            },
            ..Default::default()
        }
    }
}

/// Danger-tinted inline notice banner (used for clipboard lock failures and Results errors).
pub fn danger_notice_container(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(palette::SEVERITY_DANGER_BG)),
        text_color: Some(palette::SEVERITY_DANGER),
        border: Border {
            color: palette::SEVERITY_DANGER_BORDER,
            width: 1.0,
            radius: radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Segmented option pill button style (used for Managed Game, Game Version, and Update Source).
pub fn option_pill_button(selected: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let (bg, text_color, border_color) = if selected {
            (
                palette::BG_SELECTED,
                palette::ACCENT_PRIMARY,
                palette::ACCENT_PRIMARY_BORDER,
            )
        } else {
            match status {
                button::Status::Hovered | button::Status::Pressed => (
                    palette::BG_HOVER,
                    palette::TEXT_PRIMARY,
                    palette::BORDER_STRONG,
                ),
                button::Status::Disabled => (
                    palette::BG_SURFACE,
                    palette::TEXT_MUTED,
                    palette::BORDER_SUBTLE,
                ),
                button::Status::Active => (
                    palette::BG_INPUT,
                    palette::TEXT_SECONDARY,
                    palette::BORDER_SUBTLE,
                ),
            }
        };

        button::Style {
            background: Some(Background::Color(bg)),
            text_color,
            border: Border {
                color: border_color,
                width: 1.0,
                radius: radius::SM.into(),
            },
            ..Default::default()
        }
    }
}

/// Command Workbench checkbox style for boolean User Settings toggles.
pub fn workbench_checkbox(_theme: &Theme, status: checkbox::Status) -> checkbox::Style {
    let is_checked = matches!(
        status,
        checkbox::Status::Active { is_checked: true }
            | checkbox::Status::Hovered { is_checked: true }
            | checkbox::Status::Disabled { is_checked: true }
    );
    let is_disabled = matches!(status, checkbox::Status::Disabled { .. });
    let is_hovered = matches!(status, checkbox::Status::Hovered { .. });

    let (bg, border_color, icon_color, text_color) = if is_disabled {
        (
            palette::BG_SURFACE,
            palette::BORDER_SUBTLE,
            palette::TEXT_MUTED,
            palette::TEXT_MUTED,
        )
    } else if is_checked {
        (
            if is_hovered {
                palette::ACCENT_PRIMARY_HOVER
            } else {
                palette::ACCENT_PRIMARY
            },
            palette::ACCENT_PRIMARY_BORDER,
            palette::ACCENT_PRIMARY_FG,
            palette::TEXT_PRIMARY,
        )
    } else {
        (
            if is_hovered {
                palette::BG_HOVER
            } else {
                palette::BG_INPUT
            },
            if is_hovered {
                palette::ACCENT_LINK
            } else {
                palette::BORDER_STRONG
            },
            palette::ACCENT_PRIMARY_FG,
            palette::TEXT_PRIMARY,
        )
    };

    checkbox::Style {
        background: Background::Color(bg),
        icon_color,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius::SM.into(),
        },
        text_color: Some(text_color),
    }
}

/// Clickable card surface button for the `Articles` 3×3 link grid.
pub fn article_card_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (bg, border_color) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (palette::BG_SURFACE_ELEVATED, palette::ACCENT_LINK)
        }
        button::Status::Disabled | button::Status::Active => {
            (palette::BG_SURFACE, palette::BORDER_SUBTLE)
        }
    };

    button::Style {
        background: Some(Background::Color(bg)),
        text_color: palette::TEXT_PRIMARY,
        border: Border {
            color: border_color,
            width: 1.0,
            radius: radius::LG.into(),
        },
        ..Default::default()
    }
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;

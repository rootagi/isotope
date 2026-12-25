//! Interactive Settings & Options modal adapted from `xai-org/grok-build`.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/settings_modal/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE v0.1.0.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{AppState, SidebarMode};
use crate::ui::glyphs;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

pub const SETTINGS_COUNT: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Theme,
    TextReveal,
    Sidebar,
    CompactMode,
    Timestamps,
    LogoRendering,
    AutoCopySelect,
    TranscriptLogging,
    RenderHud,
    PanicConfirm,
    CoverTraffic,
    DeadManTimeout,
    MouseCapture,
}

impl SettingRow {
    pub const ALL: &'static [SettingRow] = &[
        Self::Theme,
        Self::TextReveal,
        Self::Sidebar,
        Self::CompactMode,
        Self::Timestamps,
        Self::LogoRendering,
        Self::AutoCopySelect,
        Self::TranscriptLogging,
        Self::RenderHud,
        Self::PanicConfirm,
        Self::CoverTraffic,
        Self::DeadManTimeout,
        Self::MouseCapture,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Color Theme",
            Self::TextReveal => "Text Streaming Effect",
            Self::Sidebar => "Sidebar Panel (Ctrl+B)",
            Self::CompactMode => "Compact Density",
            Self::Timestamps => "Show Timestamps",
            Self::LogoRendering => "Logo Rendering",
            Self::AutoCopySelect => "Drag-Select Auto-Copy",
            Self::TranscriptLogging => "Encrypted Local Transcripts",
            Self::RenderHud => "Render Telemetry HUD",
            Self::PanicConfirm => "Panic Hotkey (Ctrl+X)",
            Self::CoverTraffic => "Cover Traffic (T1)",
            Self::DeadManTimeout => "Dead Man's Switch (A2)",
            Self::MouseCapture => "Mouse Capture",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Theme => "Live-switches palette across Auto, Obsidian Night, Oscura, Tokyo Night, Rose Pine, Daylight, or Terminal Native.",
            Self::TextReveal => "Smoothly streams incoming messages grapheme-by-grapheme (Smooth / Fast / Instant).",
            Self::Sidebar => "Auto collapses the left sidebar below 96 columns; Shown or Hidden pins it (quick toggle: Ctrl+B).",
            Self::CompactMode => "Reduces padding between messages to show more conversation lines on screen.",
            Self::Timestamps => "Display right-aligned timestamps on messages (hover expands full time + date).",
            Self::LogoRendering => "Choose between supersampled 2x4 HD Braille, TrueColor Half-Block HD, or Kitty graphics.",
            Self::AutoCopySelect => "Automatically copy highlighted text to clipboard + OSC 52 on mouse drag release.",
            Self::TranscriptLogging => "Persist encrypted chat transcripts inside the active HiddenVault volume (Off = RAM-only).",
            Self::RenderHud => "Show live floating FPS, frame latency (ms), and PTY byte telemetry overlay (/debug fps).",
            Self::PanicConfirm => "Double-Press requires pressing Ctrl+X twice within 2s; Instant shreds immediately.",
            Self::CoverTraffic => "Emit randomized dummy packets every 2-8s to resist traffic timing analysis.",
            Self::DeadManTimeout => "Auto-wipe local identity/vault and broadcast distress after inactivity.",
            Self::MouseCapture => "Enable mouse scrolling, room/pill clicks, and modal interactions (Off allows native terminal select).",
        }
    }
}

pub fn step_setting(app: &mut AppState, row_idx: usize, forward: bool) -> Option<String> {
    let row = *SettingRow::ALL.get(row_idx)?;
    let msg = match row {
        SettingRow::Theme => {
            app.settings.theme_kind = if forward {
                app.settings.theme_kind.next()
            } else {
                app.settings.theme_kind.prev()
            };
            app.theme = app.settings.theme_kind.resolve();
            format!("Theme: {}", app.settings.theme_kind.display_name())
        }
        SettingRow::TextReveal => {
            app.settings.reveal_mode = if forward {
                app.settings.reveal_mode.next()
            } else {
                app.settings.reveal_mode.prev()
            };
            format!("Text Reveal: {}", app.settings.reveal_mode.display_name())
        }
        SettingRow::Sidebar => {
            app.settings.sidebar_mode = if forward {
                app.settings.sidebar_mode.next()
            } else {
                app.settings.sidebar_mode.prev()
            };
            format!("Sidebar: {}", app.settings.sidebar_mode.display_name())
        }
        SettingRow::CompactMode => {
            app.settings.compact_mode = !app.settings.compact_mode;
            format!(
                "Compact Mode: {}",
                if app.settings.compact_mode {
                    "On"
                } else {
                    "Off"
                }
            )
        }
        SettingRow::Timestamps => {
            app.settings.show_timestamps = !app.settings.show_timestamps;
            format!(
                "Timestamps: {}",
                if app.settings.show_timestamps {
                    "On"
                } else {
                    "Off"
                }
            )
        }
        SettingRow::LogoRendering => {
            app.settings.graphics_mode = if forward {
                app.settings.graphics_mode.next()
            } else {
                app.settings.graphics_mode.prev()
            };
            app.graphics_mode = app.settings.graphics_mode;
            format!("Logo Rendering: {}", app.settings.graphics_mode.label())
        }
        SettingRow::AutoCopySelect => {
            app.settings.auto_copy_select = !app.settings.auto_copy_select;
            format!(
                "Drag-Select Auto-Copy: {}",
                if app.settings.auto_copy_select {
                    "On"
                } else {
                    "Off"
                }
            )
        }
        SettingRow::TranscriptLogging => {
            app.settings.transcript_logging = !app.settings.transcript_logging;
            app.transcript_logging = app.settings.transcript_logging;
            format!(
                "Encrypted Local Transcripts: {}",
                if app.settings.transcript_logging {
                    "On"
                } else {
                    "Off"
                }
            )
        }
        SettingRow::RenderHud => {
            let next = !(app.settings.show_fps_hud || app.show_fps_hud);
            app.settings.show_fps_hud = next;
            app.show_fps_hud = next;
            format!("Render Telemetry HUD: {}", if next { "On" } else { "Off" })
        }
        SettingRow::PanicConfirm => {
            app.settings.panic_double_press = !app.settings.panic_double_press;
            format!(
                "Ctrl+X Panic: {}",
                if app.settings.panic_double_press {
                    "Double-Press Confirm"
                } else {
                    "Instant Shred"
                }
            )
        }
        SettingRow::CoverTraffic => {
            app.settings.cover_traffic = !app.settings.cover_traffic;
            format!(
                "Cover Traffic: {}",
                if app.settings.cover_traffic {
                    "Enabled"
                } else {
                    "Paused"
                }
            )
        }
        SettingRow::DeadManTimeout => {
            let presets: &[u64] = &[300, 900, 1800, 0];
            let pos = presets
                .iter()
                .position(|&v| v == app.settings.dead_man_secs)
                .unwrap_or(0);
            let next_pos = if forward {
                (pos + 1) % presets.len()
            } else {
                (pos + presets.len() - 1) % presets.len()
            };
            app.settings.dead_man_secs = presets[next_pos];
            format!(
                "Dead Man's Switch: {}",
                format_dms(app.settings.dead_man_secs)
            )
        }
        SettingRow::MouseCapture => {
            app.settings.mouse_capture = !app.settings.mouse_capture;
            app.mouse_capture_dirty = true;
            format!(
                "Mouse Capture: {}",
                if app.settings.mouse_capture {
                    "On"
                } else {
                    "Off"
                }
            )
        }
    };
    Some(msg)
}

fn format_dms(secs: u64) -> &'static str {
    match secs {
        0 => "Off",
        300 => "5 min",
        900 => "15 min",
        1800 => "30 min",
        _ => "Custom",
    }
}

fn current_value(app: &AppState, row: SettingRow) -> String {
    match row {
        SettingRow::Theme => app.settings.theme_kind.display_name().to_string(),
        SettingRow::TextReveal => app.settings.reveal_mode.display_name().to_string(),
        SettingRow::Sidebar => match app.settings.sidebar_mode {
            SidebarMode::Auto => "Auto".to_string(),
            SidebarMode::Shown => "Shown".to_string(),
            SidebarMode::Hidden => "Hidden".to_string(),
        },
        SettingRow::CompactMode => if app.settings.compact_mode {
            "On"
        } else {
            "Off"
        }
        .to_string(),
        SettingRow::Timestamps => if app.settings.show_timestamps {
            "On"
        } else {
            "Off"
        }
        .to_string(),
        SettingRow::LogoRendering => app.settings.graphics_mode.label().to_string(),
        SettingRow::AutoCopySelect => if app.settings.auto_copy_select {
            "On"
        } else {
            "Off"
        }
        .to_string(),
        SettingRow::TranscriptLogging => {
            if app.settings.transcript_logging || app.transcript_logging {
                "On"
            } else {
                "Off"
            }
            .to_string()
        }
        SettingRow::RenderHud => if app.settings.show_fps_hud || app.show_fps_hud {
            "On"
        } else {
            "Off"
        }
        .to_string(),
        SettingRow::PanicConfirm => {
            if app.settings.panic_double_press {
                "Double-Press".to_string()
            } else {
                "Instant".to_string()
            }
        }
        SettingRow::CoverTraffic => if app.settings.cover_traffic {
            "On"
        } else {
            "Off"
        }
        .to_string(),
        SettingRow::DeadManTimeout => format_dms(app.settings.dead_man_secs).to_string(),
        SettingRow::MouseCapture => if app.settings.mouse_capture {
            "On"
        } else {
            "Off"
        }
        .to_string(),
    }
}

pub fn draw(buf: &mut Buffer, full_area: Rect, app: &mut AppState) -> ModalHitAreas {
    let theme = app.theme;
    let footer = &[
        ("↑/↓", "select"),
        ("←/→ / Enter", "change"),
        ("Esc", "close"),
    ];

    let Some(frame) = render_modal_window(
        buf,
        full_area,
        "Settings & Options (Ctrl+,)",
        footer,
        70,
        78,
        &theme,
    ) else {
        return ModalHitAreas::default();
    };

    let content = frame.content;
    if content.height < 5 || content.width < 24 {
        return frame.hits;
    }

    let sel = app.settings_selected.min(SettingRow::ALL.len() - 1);
    let list_h = content.height.saturating_sub(4).max(1) as usize;
    let total = SettingRow::ALL.len();
    let needs_sb = total > list_h;
    let scroll = if total <= list_h {
        0
    } else {
        sel.saturating_sub(list_h / 2)
            .min(total.saturating_sub(list_h))
    };
    let row_w = if needs_sb {
        content.width.saturating_sub(2)
    } else {
        content.width
    };

    app.settings_row_rects = vec![Rect::default(); total];

    for (vis_idx, idx) in (scroll..total).take(list_h).enumerate() {
        let row = SettingRow::ALL[idx];
        let y = content.y + vis_idx as u16;
        let is_sel = idx == sel;
        let row_rect = Rect {
            x: content.x,
            y,
            width: row_w,
            height: 1,
        };
        app.settings_row_rects[idx] = row_rect;

        let bg = if is_sel {
            theme.bg_visual
        } else {
            theme.bg_base
        };
        buf.set_style(row_rect, Style::default().bg(bg));

        let marker = if is_sel {
            Span::styled(
                format!("{} ", glyphs::selection_bar()),
                Style::default()
                    .fg(theme.accent_self)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled("  ", Style::default().bg(bg))
        };

        let label_style = if is_sel {
            Style::default()
                .fg(theme.text_primary)
                .bg(bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_secondary).bg(bg)
        };

        let val_str = format!("‹ {} ›", current_value(app, row));
        let val_style = Style::default()
            .fg(if is_sel {
                theme.accent_self
            } else {
                theme.accent_quantum
            })
            .bg(bg)
            .add_modifier(if is_sel {
                Modifier::BOLD
            } else {
                Modifier::empty()
            });

        let label = row.label();
        let used = 2 + label.width() + val_str.width();
        let gap = (row_w as usize).saturating_sub(used);

        let line = Line::from(vec![
            marker,
            Span::styled(label, label_style),
            Span::styled(" ".repeat(gap), Style::default().bg(bg)),
            Span::styled(val_str, val_style),
        ]);
        buf.set_line(content.x, y, &line, row_w);
    }

    if needs_sb {
        let sb_area = Rect {
            x: content.right().saturating_sub(1),
            y: content.y,
            width: 1,
            height: list_h as u16,
        };
        render_scrollbar_styled(
            buf,
            Some(sb_area),
            total as u16,
            list_h as u16,
            scroll as u16,
            Style::default().bg(theme.bg_dark),
            Style::default().fg(theme.gray_bright).bg(theme.bg_dark),
        );
    }

    // Bottom description card for currently highlighted setting
    let desc_y = content.bottom().saturating_sub(3);
    if desc_y > content.y + 1 {
        let rule = "─".repeat(content.width as usize);
        buf.set_string(
            content.x,
            desc_y,
            &rule,
            Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
        );
        let desc = SettingRow::ALL[sel].description();
        let wrapped = textwrap::wrap(desc, content.width as usize);
        for (i, l) in wrapped.iter().take(2).enumerate() {
            buf.set_span(
                content.x,
                desc_y + 1 + i as u16,
                &Span::styled(
                    l.as_ref(),
                    Style::default().fg(theme.gray).bg(theme.bg_base),
                ),
                content.width,
            );
        }
    }

    frame.hits
}

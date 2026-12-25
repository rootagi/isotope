//! Real-telemetry Intel HUD showing actual uptime, OS RSS memory, measured TX/RX throughput,
//! Kyber-1024 rekey epoch, proxy hop chain, behavioral anomaly status, and live event logs.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, Paragraph, Wrap};
use ratatui::Frame;

use crate::ui::app::AppState;
use crate::ui::glyphs;
use isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD;

fn format_uptime(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{}h {:02}m {:02}s", h, m, s)
    } else if m > 0 {
        format!("{}m {:02}s", m, s)
    } else {
        format!("{}s", s)
    }
}

fn format_rate(bps: f64) -> String {
    if bps < 1024.0 {
        format!("{:.0} B/s", bps)
    } else if bps < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bps / 1024.0)
    } else {
        format!("{:.2} MB/s", bps / (1024.0 * 1024.0))
    }
}

pub fn draw(f: &mut Frame, app: &AppState, area: Rect) {
    let theme = app.theme;
    f.buffer_mut()
        .set_style(area, Style::default().bg(theme.bg_base));

    let outer = Rect {
        x: area.x + 2,
        y: area.y + 1,
        width: area.width.saturating_sub(4),
        height: area.height.saturating_sub(2),
    };
    if outer.width < 24 || outer.height < 10 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Row 1: Cipher, Identity, Uptime, Real RSS RAM
            Constraint::Length(3), // Row 2: Throughput, Rekey Gauge, Tor Hops, Anomaly Guard
            Constraint::Min(5),    // System Event Log
        ])
        .split(outer);

    let card_block = |title: &'static str| {
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.prompt_border))
            .title(Span::styled(
                format!(" {} ", title),
                Style::default().fg(theme.gray_bright),
            ))
    };

    // Row 1
    let row1 = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
        ])
        .split(chunks[0]);

    let enc_color = if app.encryption_level.contains("KYBER") {
        theme.accent_quantum
    } else {
        theme.accent_warning
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(
                " {} (Epoch #{})",
                app.encryption_level, app.dashboard_state.rekey_epoch
            ),
            Style::default().fg(enc_color).add_modifier(Modifier::BOLD),
        )))
        .block(card_block("POST-QUANTUM CIPHER")),
        row1[0],
    );

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!(" {}", app.username),
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    " @ {}",
                    app.identity_fp.get(..8).unwrap_or(&app.identity_fp)
                ),
                Style::default().fg(theme.gray),
            ),
        ]))
        .block(card_block("IDENTITY")),
        row1[1],
    );

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {}", format_uptime(app.dashboard_state.uptime_secs())),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )))
        .block(card_block("SESSION UPTIME")),
        row1[2],
    );

    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {:.1} MB RSS", app.dashboard_state.ram_usage_mb),
            Style::default().fg(theme.text_primary),
        )))
        .block(card_block("PROCESS MEMORY")),
        row1[3],
    );

    // Row 2
    let row2 = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
        ])
        .split(chunks[1]);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" ↑ ", Style::default().fg(theme.accent_self)),
            Span::styled(
                format_rate(app.dashboard_state.upload_bps),
                Style::default().fg(theme.text_primary),
            ),
            Span::styled("  ↓ ", Style::default().fg(theme.accent_success)),
            Span::styled(
                format_rate(app.dashboard_state.download_bps),
                Style::default().fg(theme.text_primary),
            ),
        ]))
        .block(card_block("NETWORK I/O (LIVE)")),
        row2[0],
    );

    let used_msgs = REKEY_MESSAGE_THRESHOLD.saturating_sub(app.dashboard_state.msgs_until_rekey);
    let ratio = (used_msgs as f64 / REKEY_MESSAGE_THRESHOLD as f64).clamp(0.0, 1.0);
    f.render_widget(
        Gauge::default()
            .block(card_block("REKEY RATCHET"))
            .gauge_style(
                Style::default()
                    .fg(theme.accent_quantum)
                    .bg(theme.bg_highlight),
            )
            .ratio(ratio)
            .label(format!("{}/{} msgs", used_msgs, REKEY_MESSAGE_THRESHOLD)),
        row2[1],
    );

    let route_label = if app.is_demo_mode {
        "SIMULATED DEMO".to_string()
    } else if app.is_direct_mode {
        "DIRECT LOOPBACK".to_string()
    } else {
        format!(
            "{} ({} hop{})",
            app.dashboard_state.tor_status,
            app.dashboard_state.proxy_hops,
            if app.dashboard_state.proxy_hops == 1 {
                ""
            } else {
                "s"
            }
        )
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            format!(" {}", route_label),
            Style::default().fg(if app.is_direct_mode {
                theme.accent_warning
            } else {
                theme.accent_success
            }),
        )))
        .block(card_block("ROUTING")),
        row2[2],
    );

    let (anom_text, anom_color) = if app.dashboard_state.anomalies.is_empty() {
        (
            format!(" {} NOMINAL", glyphs::check_mark()),
            theme.accent_success,
        )
    } else {
        (
            format!(" ! {} ALERT(S)", app.dashboard_state.anomalies.len()),
            theme.accent_error,
        )
    };
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            anom_text,
            Style::default().fg(anom_color).add_modifier(Modifier::BOLD),
        )))
        .block(card_block("ANOMALY GUARD (D1)")),
        row2[3],
    );

    // Row 3: Live System Event Log
    let max_logs = chunks[2].height.saturating_sub(2) as usize;
    let logs: Vec<Line> = app
        .system_logs
        .iter()
        .rev()
        .take(max_logs.max(1))
        .rev()
        .map(|m| {
            Line::from(vec![
                Span::styled(
                    format!(
                        " [{}] ",
                        m.timestamp.with_timezone(&chrono::Local).format("%H:%M:%S")
                    ),
                    Style::default().fg(theme.gray_dim),
                ),
                Span::styled(m.content.clone(), Style::default().fg(theme.text_secondary)),
            ])
        })
        .collect();

    let log_widget = Paragraph::new(logs)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(theme.prompt_border))
                .title(Span::styled(
                    format!(" SYSTEM EVENT LOG ({}) ", app.system_logs.len()),
                    Style::default().fg(theme.gray_bright),
                )),
        )
        .wrap(Wrap { trim: true });

    f.render_widget(log_widget, chunks[2]);
}

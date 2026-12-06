//! Comprehensive Ratatui `TestBackend` snapshot & layout verification suite for
//! ISOTOPE v6.1 Fluid Workspace UI & Unified Shortcuts Redesign.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

use isotope_tui::ui::render::draw_ui;
use isotope_tui::ui::widgets::settings_modal::{step_setting, SettingRow, SETTINGS_COUNT};
use isotope_tui::ui::widgets::vault_preview::{VaultPreviewMode, VaultPreviewState};
use isotope_tui::ui::{
    ActiveModal, AppState, ConversationTarget, GraphicsMode, MessageKind, SearchScope,
    SidebarMode, Tab, ThemeKind,
};

fn buffer_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

fn sample_app() -> AppState {
    let mut app = AppState::new("ghost-f621".into(), "A1B2C3D4".into(), "ops".into());
    app.status = "ONLINE".into();
    app.encryption_level = "KYBER-1024".into();
    app.channels = vec!["general".into(), "ops".into(), "cryptography".into()];
    app.peers = vec!["Cipher".into(), "Valkyrie".into(), "Nyx".into()];
    app.active_target = ConversationTarget::Channel("ops".into());
    app.dashboard_state.rekey_epoch = 3;
    app.dashboard_state.msgs_until_rekey = 16;

    // Messages in active room `#ops`
    app.add_msg_in_room(
        1,
        "Cipher".into(),
        "Quantum tunnel established on Epoch #3.".into(),
        MessageKind::Normal,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );
    app.add_msg_in_room(
        2,
        "Valkyrie".into(),
        "Verified Ristretto255 SAG & GF(256) Shamir polynomial.".into(),
        MessageKind::Normal,
        Some(90),
        ConversationTarget::Channel("ops".into()),
        Some((1, "Cipher".into(), "Quantum tunnel established".into())),
    );
    app.add_msg_in_room(
        3,
        "Anonymous (1/4)".into(),
        "Zero-knowledge whistleblower dispatch verified.".into(),
        MessageKind::AnonRing,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );
    app.pinned_ids.insert(2);

    // Background unread messages in `#general` and `@Cipher` DM
    app.add_msg_in_room(
        4,
        "Nyx".into(),
        "Standby in general channel.".into(),
        MessageKind::Normal,
        None,
        ConversationTarget::Channel("general".into()),
        None,
    );
    app.add_msg_in_room(
        5,
        "Cipher".into(),
        "Private PQXDH DM check.".into(),
        MessageKind::DirectMessage,
        None,
        ConversationTarget::Direct("Cipher".into()),
        None,
    );

    // Vault demo files
    app.vault_available = true;
    app.vault_volume_label = "HIDDEN VOLUME".into();
    app.vault_files = vec![
        ("audit-report.md".into(), 48_910),
        ("exfil-coords.enc".into(), 14_320),
        ("recovery-shards.bin".into(), 4_096),
    ];
    app.vault_state.select(Some(0));
    app
}


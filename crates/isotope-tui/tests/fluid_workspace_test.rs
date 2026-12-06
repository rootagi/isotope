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

#[test]
fn test_v61_sidebar_channels_dms_unread_and_zen_toggle() {
    let mut app = sample_app();
    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();

    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("CHANNELS"), "Sidebar should render CHANNELS header");
    assert!(text.contains("DIRECT MESSAGES"), "Sidebar should render DIRECT MESSAGES header");
    assert!(text.contains("#ops"), "Sidebar should show active channel #ops");
    assert!(text.contains("@Cipher"), "Sidebar should show @Cipher DM");
    assert!(text.contains("(1)"), "Sidebar should show unread badge (1)");
    assert!(app.sidebar_visible_last_frame);
    assert_eq!(app.hit_areas.channel_rects.len(), 3);
    assert_eq!(app.hit_areas.dm_rects.len(), 3);
    assert!(app.hit_areas.join_channel_btn.is_some());

    // Ctrl+B Zen Mode toggle collapses sidebar and clears sidebar hitboxes
    app.toggle_sidebar();
    assert_eq!(app.settings.sidebar_mode, SidebarMode::Hidden);
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    assert!(!app.sidebar_visible_last_frame);
    assert!(app.hit_areas.channel_rects.is_empty());
    assert!(app.hit_areas.dm_rects.is_empty());

    // Switching to @Cipher DM clears unread badge and filters messages to DM stream
    app.open_dm("Cipher");
    assert_eq!(app.active_target, ConversationTarget::Direct("Cipher".into()));
    assert!(!app.unread_counts.contains_key(&ConversationTarget::Direct("Cipher".into())));
    assert_eq!(app.active_room_message_indices().len(), 1);
}

#[test]
fn test_v61_inline_search_bar_and_scopes() {
    let mut app = sample_app();
    app.open_inline_search();
    app.perform_search("Ristretto255".into());
    assert!(app.inline_search_open);
    assert_eq!(app.search_matches.len(), 1);
    assert_eq!(app.selected_msg_index, Some(1));

    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();

    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("Search:"), "Inline search bar must render");
    assert!(text.contains("Ristretto255"), "Inline search query must render");
    assert!(text.contains("(1/1)"), "Match counter must render");
    assert!(text.contains("[This Room ▾]"), "Scope toggle pill must render");
    assert!(app.hit_areas.search_scope_btn.is_some());
    assert!(app.hit_areas.search_prev_btn.is_some());
    assert!(app.hit_areas.search_next_btn.is_some());
    assert!(app.hit_areas.search_close_btn.is_some());

    // Scope -> All Rooms finds messages in #general and @Cipher too
    app.inline_search_scope = SearchScope::All;
    app.perform_search("PQXDH".into());
    assert_eq!(app.search_matches.len(), 1);
    assert_eq!(app.active_target, ConversationTarget::Direct("Cipher".into()));

    // Scope -> Vault finds vault filenames
    app.inline_search_scope = SearchScope::Vault;
    app.perform_search("audit".into());
    assert_eq!(app.search_matches, vec![0]);

    app.close_inline_search();
    assert!(!app.inline_search_open);
    assert!(app.search_matches.is_empty());
}


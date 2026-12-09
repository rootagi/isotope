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

#[test]
fn test_v61_composer_chips_reply_banner_and_clickable_selection_box() {
    let mut app = sample_app();
    app.anon_mode = true;
    app.cycle_composer_ttl(); // -> 30s
    assert_eq!(app.composer_ttl, Some(30));
    app.set_reply_to_message(1);
    assert!(app.reply_to.is_some());
    // Select message 1 in Message Action Mode
    app.selected_msg_index = Some(1);

    let backend = TestBackend::new(128, 42);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();

    let text = buffer_text(terminal.backend().buffer());
    // Composer Mode Chips & Reply Banner
    assert!(text.contains("ANON: ON"), "ANON chip must show ON state");
    assert!(text.contains("TTL: 30s"), "TTL chip must show 30s");
    assert!(text.contains("Replying to @Valkyrie"), "Reply banner must appear above composer");
    assert!(app.hit_areas.composer_chips.anon_chip.is_some());
    assert!(app.hit_areas.composer_chips.ttl_chip.is_some());
    assert!(app.hit_areas.composer_chips.attach_chip.is_some());
    assert!(app.hit_areas.composer_chips.cmds_chip.is_some());
    assert!(app.hit_areas.composer_chips.reply_clear_btn.is_some());

    // Distinct Quoted Reply Card + `↩ REPLY` header badge + `◄ REPLIED TO` parent badge!
    assert!(text.contains("Reply to @Cipher (#1)"), "Quoted reply card should name sender & #id");
    assert!(text.contains("↩ REPLY"), "Reply message header should display distinct ↩ REPLY badge");
    assert!(text.contains("◄ REPLIED TO"), "Original parent message should highlight ◄ REPLIED TO when its reply is selected");
    assert_eq!(app.hit_areas.reply_jump_rects.len(), 1);
    assert_eq!(app.hit_areas.reply_jump_rects[0].0, 1);

    // Clicking / jumping to parent message selects original message #1 (index 0)
    assert!(app.jump_to_message_id(1));
    assert_eq!(app.selected_msg_index, Some(0));

    // Wire encode/decode round-trip preserves reply context cleanly
    let encoded = isotope_tui::ui::app::encode_reply_wire_content(
        Some(&(1, "Cipher".into(), "Quantum tunnel established".into())),
        "Roger that!",
    );
    let (decoded_reply, decoded_body) = isotope_tui::ui::app::decode_reply_wire_content(&encoded);
    assert_eq!(
        decoded_reply,
        Some((1, "Cipher".into(), "Quantum tunnel established".into()))
    );
    assert_eq!(decoded_body, "Roger that!");

    // Clickable SelectionBox pills & message bounding boxes
    assert!(!app.hit_areas.message_rects.is_empty());
    assert!(app.hit_areas.selection_pills.copy_pill.is_some());
    assert!(app.hit_areas.selection_pills.reply_pill.is_some());
    assert!(app.hit_areas.selection_pills.pin_pill.is_some());
    assert!(app.hit_areas.selection_pills.inspect_pill.is_some());
    assert!(text.contains("[y Copy]"));
    assert!(text.contains("[r Reply]"));
    assert!(text.contains("[p Unpin]")); // message #2 is pinned
    assert!(text.contains("[o Inspect]"));

    // Verify zero legacy color chrome emojis in rendered UI
    assert!(!text.contains('📌'));
    assert!(!text.contains('⏱'));
    assert!(!text.contains('🚨'));
}

#[test]
fn test_v61_split_pane_vault_studio_modes_filter_and_zeroize_on_leave() {
    let mut app = sample_app();
    app.set_tab(Tab::Vault);
    app.vault_live_preview = Some(VaultPreviewState::new(
        "audit-report.md".into(),
        b"# Post-Quantum Audit\n\n- Kyber-1024 active\n```rust\nlet k = 1024;\n```\n".to_vec(),
    ));

    let backend = TestBackend::new(120, 38);
    let mut terminal = Terminal::new(backend).unwrap();

    // Test TextCode, HexDump, and Image preview modes in Split-Pane Vault Studio
    for mode in [VaultPreviewMode::TextCode, VaultPreviewMode::HexDump, VaultPreviewMode::Image] {
        if let Some(ref mut prev) = app.vault_live_preview {
            prev.mode = mode;
        }
        terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
        let text = buffer_text(terminal.backend().buffer());
        assert!(text.contains("HIDDEN VOLUME"));
        assert!(text.contains("audit-report.md"));
        assert!(text.contains("[m Mode]"));
        assert_eq!(app.hit_areas.vault_row_rects.len(), 3);
        assert!(app.hit_areas.vault_mode_btn.is_some());
        assert!(app.hit_areas.vault_add_btn.is_some());
        assert!(app.hit_areas.vault_extract_btn.is_some());
        assert!(app.hit_areas.vault_shred_btn.is_some());
    }

    // Inline filter narrows file list
    app.vault_filter = "shards".into();
    assert_eq!(app.filtered_vault_files().len(), 1);
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    assert_eq!(app.hit_areas.vault_row_rects.len(), 1);

    // Leaving Vault tab automatically zeroizes & drops the in-RAM live preview
    app.set_tab(Tab::Comms);
    assert!(app.vault_live_preview.is_none());
    assert!(app.vault_preview_filename.is_none());
}

#[test]
fn test_v61_settings_13_rows_and_updated_help_overlay() {
    assert_eq!(SETTINGS_COUNT, 13);
    assert_eq!(SettingRow::ALL.len(), 13);

    let mut app = sample_app();
    // Step all 13 settings forward & verify v6.1 fields update cleanly
    for idx in 0..SETTINGS_COUNT {
        let msg = step_setting(&mut app, idx, true);
        assert!(msg.is_some(), "Setting index {idx} should step cleanly");
    }
    assert_ne!(app.settings.graphics_mode, GraphicsMode::Auto);
    assert_eq!(app.graphics_mode, app.settings.graphics_mode);
    assert!(!app.settings.auto_copy_select);
    assert!(app.settings.transcript_logging);
    assert!(app.show_fps_hud);

    let backend = TestBackend::new(110, 34);
    let mut terminal = Terminal::new(backend).unwrap();

    app.active_modal = ActiveModal::Settings;
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    let s_text = buffer_text(terminal.backend().buffer());
    assert!(s_text.contains("Logo Rendering"));
    assert!(s_text.contains("Drag-Select Auto-Copy"));

    // Verify Help overlay contains all unified v6.1 shortcuts
    app.active_modal = ActiveModal::Help;
    for needle in ["Ctrl+K", "Ctrl+F", "Ctrl+B", "Ctrl+E", "Ctrl+L"] {
        app.help_search = needle.into();
        terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
        let h_text = buffer_text(terminal.backend().buffer());
        assert!(
            h_text.contains(needle),
            "Help overlay should contain unified shortcut {needle}"
        );
    }
}

#[test]
fn test_v61_user_picker_for_commands_and_at_mention_tagging() {
    use isotope_tui::ui::widgets::slash_dropdown::DropdownMode;

    let mut app = sample_app();
    app.peers = vec![
        "Cipher".into(),
        "Valkyrie".into(),
        "Nyx".into(),
        "ghost-e741".into(),
    ];

    // 1. Typing `/msg ` automatically opens the scrollable room-user picker!
    app.composer.set_text("/msg ");
    app.refresh_composer_dropdown();
    assert!(app.slash_dropdown.open);
    assert!(matches!(
        app.slash_dropdown.mode,
        DropdownMode::CommandUserArg { .. }
    ));
    assert_eq!(app.slash_dropdown.peer_matches.len(), 4);

    // Filtering `/msg gh` narrows down to `ghost-e741`, and Enter inserts `/msg ghost-e741 `
    app.composer.set_text("/msg gh");
    app.refresh_composer_dropdown();
    assert_eq!(app.slash_dropdown.peer_matches.len(), 1);
    assert_eq!(app.slash_dropdown.peer_matches[0].username, "ghost-e741");

    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    let txt = buffer_text(terminal.backend().buffer());
    assert!(txt.contains("Select Room User for /msg"));
    assert!(txt.contains("@ghost-e741"));

    let (applied, exec_now) = app.slash_dropdown.apply_selected("/msg gh").unwrap();
    assert_eq!(applied, "/msg ghost-e741 ");
    assert!(!exec_now);

    // Same for `/verify `, `/ttl `, `/kick `, `/ban `
    for cmd in ["/verify ", "/ttl ", "/kick ", "/ban "] {
        app.composer.set_text(cmd);
        app.refresh_composer_dropdown();
        assert!(app.slash_dropdown.open, "Expected user picker for {cmd}");
        assert_eq!(app.slash_dropdown.peer_matches.len(), 4);
    }

    // 2. Typing `@` anywhere in a message opens the `@mention` tagger dropdown!
    app.composer.set_text("hey @va");
    app.refresh_composer_dropdown();
    assert!(app.slash_dropdown.open);
    assert!(matches!(
        app.slash_dropdown.mode,
        DropdownMode::Mention { at_byte_start: 4 }
    ));
    assert_eq!(app.slash_dropdown.peer_matches[0].username, "Valkyrie");

    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    let mtxt = buffer_text(terminal.backend().buffer());
    assert!(mtxt.contains("Tag User @Mention"));
    assert!(mtxt.contains("@Valkyrie"));

    let (applied_mention, exec_mention) = app.slash_dropdown.apply_selected("hey @va").unwrap();
    assert_eq!(applied_mention, "hey @Valkyrie ");
    assert!(!exec_mention);

    // 3. Inbound message tagging `@ghost-f621` renders `@ YOU` header badge & highlighted mention
    app.composer.clear();
    app.refresh_composer_dropdown();
    app.add_msg_in_room(
        99,
        "Cipher".into(),
        "Heads up @ghost-f621 check @Valkyrie's audit!".into(),
        MessageKind::Normal,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );
    app.tick_reveals(std::time::Instant::now() + std::time::Duration::from_secs(2));
    terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
    let chat_txt = buffer_text(terminal.backend().buffer());
    assert!(chat_txt.contains("@ YOU"), "Self-mention message should display @ YOU badge");
    assert!(chat_txt.contains("@ghost-f621"));
    assert!(chat_txt.contains("@Valkyrie"));
}

#[test]
fn test_v61_responsive_sizes_and_all_7_themes() {
    assert_eq!(ThemeKind::ALL.len(), 7);
    for &tk in ThemeKind::ALL {
        let mut app = sample_app();
        app.settings.theme_kind = tk;
        app.theme = tk.resolve();
        app.inline_search_open = true;
        app.perform_search("Epoch".into());
        app.set_reply_to_message(0);
        app.anon_mode = true;

        for (w, h) in [(80u16, 24u16), (120, 40), (180, 50)] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();

            for tab in [Tab::Comms, Tab::Vault, Tab::Intel] {
                app.current_tab = tab;
                terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
            }
            app.current_tab = Tab::Comms;
            app.open_command_palette();
            terminal.draw(|f| { draw_ui(f, &mut app); }).unwrap();
            app.active_modal = ActiveModal::None;
        }
    }
}


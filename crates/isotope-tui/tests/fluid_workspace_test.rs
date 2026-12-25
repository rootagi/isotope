//! Comprehensive Ratatui `TestBackend` snapshot & layout verification suite for
//! ISOTOPE v0.1.0 Fluid Workspace UI & Unified Shortcuts Redesign.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

use isotope_tui::ui::render::draw_ui;
use isotope_tui::ui::widgets::settings_modal::{step_setting, SettingRow, SETTINGS_COUNT};
use isotope_tui::ui::widgets::vault_preview::{VaultPreviewMode, VaultPreviewState};
use isotope_tui::ui::{
    ActiveModal, AppState, ConversationTarget, GraphicsMode, MessageKind, SearchScope, SidebarMode,
    Tab, ThemeKind,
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    let text = buffer_text(terminal.backend().buffer());
    assert!(
        text.contains("CHANNELS"),
        "Sidebar should render CHANNELS header"
    );
    assert!(
        text.contains("DIRECT MESSAGES"),
        "Sidebar should render DIRECT MESSAGES header"
    );
    assert!(
        text.contains("#ops"),
        "Sidebar should show active channel #ops"
    );
    assert!(text.contains("@Cipher"), "Sidebar should show @Cipher DM");
    assert!(text.contains("(1)"), "Sidebar should show unread badge (1)");
    assert!(app.sidebar_visible_last_frame);
    assert_eq!(app.hit_areas.channel_rects.len(), 3);
    assert_eq!(app.hit_areas.dm_rects.len(), 3);
    assert!(app.hit_areas.join_channel_btn.is_some());

    // Ctrl+B Zen Mode toggle collapses sidebar and clears sidebar hitboxes
    app.toggle_sidebar();
    assert_eq!(app.settings.sidebar_mode, SidebarMode::Hidden);
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
    assert!(!app.sidebar_visible_last_frame);
    assert!(app.hit_areas.channel_rects.is_empty());
    assert!(app.hit_areas.dm_rects.is_empty());

    // Switching to @Cipher DM clears unread badge and filters messages to DM stream
    app.open_dm("Cipher");
    assert_eq!(
        app.active_target,
        ConversationTarget::Direct("Cipher".into())
    );
    assert!(!app
        .unread_counts
        .contains_key(&ConversationTarget::Direct("Cipher".into())));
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("Search:"), "Inline search bar must render");
    assert!(
        text.contains("Ristretto255"),
        "Inline search query must render"
    );
    assert!(text.contains("(1/1)"), "Match counter must render");
    assert!(
        text.contains("[This Room ▾]"),
        "Scope toggle pill must render"
    );
    assert!(app.hit_areas.search_scope_btn.is_some());
    assert!(app.hit_areas.search_prev_btn.is_some());
    assert!(app.hit_areas.search_next_btn.is_some());
    assert!(app.hit_areas.search_close_btn.is_some());

    // Scope -> All Rooms finds messages in #general and @Cipher too
    app.inline_search_scope = SearchScope::All;
    app.perform_search("PQXDH".into());
    assert_eq!(app.search_matches.len(), 1);
    assert_eq!(
        app.active_target,
        ConversationTarget::Direct("Cipher".into())
    );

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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    let text = buffer_text(terminal.backend().buffer());
    // Composer Mode Chips & Reply Banner
    assert!(text.contains("ANON: ON"), "ANON chip must show ON state");
    assert!(text.contains("TTL: 30s"), "TTL chip must show 30s");
    assert!(
        text.contains("Replying to @Valkyrie"),
        "Reply banner must appear above composer"
    );
    assert!(app.hit_areas.composer_chips.anon_chip.is_some());
    assert!(app.hit_areas.composer_chips.ttl_chip.is_some());
    assert!(app.hit_areas.composer_chips.attach_chip.is_some());
    assert!(app.hit_areas.composer_chips.cmds_chip.is_some());
    assert!(app.hit_areas.composer_chips.reply_clear_btn.is_some());

    // Distinct Quoted Reply Card + `↩ REPLY` header badge + `◄ REPLIED TO` parent badge!
    assert!(
        text.contains("Reply to @Cipher (#1)"),
        "Quoted reply card should name sender & #id"
    );
    assert!(
        text.contains("↩ REPLY"),
        "Reply message header should display distinct ↩ REPLY badge"
    );
    assert!(
        text.contains("◄ REPLIED TO"),
        "Original parent message should highlight ◄ REPLIED TO when its reply is selected"
    );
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
    for mode in [
        VaultPreviewMode::TextCode,
        VaultPreviewMode::HexDump,
        VaultPreviewMode::Image,
    ] {
        if let Some(ref mut prev) = app.vault_live_preview {
            prev.mode = mode;
        }
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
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
    // Step all 13 settings forward & verify v0.1.0 fields update cleanly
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
    let s_text = buffer_text(terminal.backend().buffer());
    assert!(s_text.contains("Logo Rendering"));
    assert!(s_text.contains("Drag-Select Auto-Copy"));

    // Verify Help overlay contains all unified v0.1.0 shortcuts
    app.active_modal = ActiveModal::Help;
    for needle in ["Ctrl+K", "Ctrl+F", "Ctrl+B", "Ctrl+E", "Ctrl+L"] {
        app.help_search = needle.into();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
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

    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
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
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
    let chat_txt = buffer_text(terminal.backend().buffer());
    assert!(
        chat_txt.contains("@ YOU"),
        "Self-mention message should display @ YOU badge"
    );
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
                terminal
                    .draw(|f| {
                        draw_ui(f, &mut app);
                    })
                    .unwrap();
            }
            app.current_tab = Tab::Comms;
            app.open_command_palette();
            terminal
                .draw(|f| {
                    draw_ui(f, &mut app);
                })
                .unwrap();
            app.active_modal = ActiveModal::None;
        }
    }
}

#[test]
fn test_v61_audit_p0_p1_p2_and_new_features() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use isotope_crypto::{SafetyNumber, TrustState};
    use isotope_tui::ui::smooth_text::render_markdown_message;
    use isotope_tui::ui::widgets::shortcuts_bar::render_shortcuts_bar;
    use isotope_tui::ui::widgets::vault_preview::SafetyVerifyModalState;
    use isotope_tui::ui::wizards::auth::{
        render_auth_wizard, AuthOutcome, AuthScreen, AuthWizardState,
    };
    use isotope_vault::{is_protected_vault_entry, TransportKind};
    use ratatui::layout::Rect;
    use syntect::highlighting::ThemeSet;
    use syntect::parsing::SyntaxSet;

    // 1. Typed (non-bracketed) isotope:// URI parsing, ↑/↓ nav, and Ghost mode hides bookmark
    let dir = tempfile::tempdir().unwrap();
    let mut wiz = AuthWizardState::new(dir.path().to_path_buf());
    wiz.screen = AuthScreen::HubConnect;
    wiz.is_ghost = true;
    wiz.hub_focus = 1;
    let typed_uri = "isotope://127.0.0.1:17878?fp=TESTFP999&ch=ops";
    for ch in typed_uri.chars() {
        let res = wiz.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        assert!(res.is_none());
    }
    // Typing must NOT prematurely split the URI before Enter/Tab!
    assert_eq!(wiz.hub_address, typed_uri);

    // Pressing Down moves cleanly between fields (never stuck on field 1!) and skips Save Bookmark in Ghost mode
    wiz.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(wiz.hub_address, "127.0.0.1:17878");
    assert_eq!(wiz.hub_channel, "ops");
    assert_eq!(wiz.hub_fingerprint, "TESTFP999");
    assert_eq!(wiz.hub_focus, 2); // Moved from 1 -> 2 (Transport)

    // Render Ghost HubConnect and verify Save Bookmark is hidden
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| render_auth_wizard(&wiz, f.area(), f.buffer_mut()))
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(
            !txt.contains("Save Bookmark"),
            "Ghost mode must hide Save Bookmark"
        );
    }

    // Invalid port shows inline error instead of returning AuthOutcome::Connect
    wiz.hub_address = "127.0.0.1:999999".into();
    let bad = wiz.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(
        bad.is_none(),
        "Malformed port must show inline error instead of crashing"
    );

    // Valid address connects cleanly
    wiz.hub_address = "127.0.0.1:17878".into();
    let ok = wiz.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    match ok {
        Some(AuthOutcome::Connect(params)) => {
            assert_eq!(params.address, "127.0.0.1:17878");
            assert_eq!(params.channel, "ops");
            assert_eq!(params.peer_fingerprint, "TESTFP999");
            assert_eq!(params.transport, TransportKind::Direct);
        }
        _ => panic!("Expected AuthOutcome::Connect for valid typed URI"),
    }

    // 2. ShamirBackup renders all 5 shards on single lines + pinned Continue footer
    wiz.screen = AuthScreen::ShamirBackup;
    wiz.generated_shards = (1..=5)
        .map(|i| format!("ISO-SHARD-3OF5-{i}-ABCDEF1234567890ABCDEF1234567890ABCDEF1234567890"))
        .collect();
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| render_auth_wizard(&wiz, f.area(), f.buffer_mut()))
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(txt.contains("#1/5") && txt.contains("#5/5"));
        assert!(
            txt.contains("Continue"),
            "Continue action must stay pinned and visible"
        );
    }

    // 3. Protected Vault metadata dotfiles are hidden by default and non-deletable
    assert!(is_protected_vault_entry(".isotope_bookmarks.json"));
    assert!(is_protected_vault_entry(".isotope_profile.json"));
    assert!(is_protected_vault_entry(".isotope_trust.json"));
    assert!(is_protected_vault_entry(".isotope_transcripts.json"));
    assert!(!is_protected_vault_entry("audit.md"));

    let mut app = sample_app();
    app.vault_files
        .insert(0, (".isotope_bookmarks.json".into(), 256));
    app.vault_files
        .insert(1, (".isotope_profile.json".into(), 128));
    app.vault_files
        .insert(2, (".isotope_trust.json".into(), 64));
    assert_eq!(
        app.filtered_vault_files().len(),
        3,
        "Internal .isotope_*.json dotfiles must be hidden by default"
    );
    app.vault_show_system_files = true;
    assert_eq!(app.filtered_vault_files().len(), 6);
    app.vault_show_system_files = false;

    // 4. SafetyVerify renders all 60 digits at 120×36 without clipping
    let sn = SafetyNumber::compute(b"alice_key_bytes_1234", b"bob_key_bytes_5678");
    let groups: Vec<String> = sn
        .numeric
        .split_whitespace()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(groups.len(), 12);
    app.safety_verify = Some(SafetyVerifyModalState {
        peer_handle: "Bob".into(),
        peer_fp: "deadbeef".into(),
        safety: sn,
        trust_state: TrustState::TofuPinned,
    });
    app.active_modal = ActiveModal::SafetyVerify;
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        for g in &groups {
            assert!(
                txt.contains(g),
                "Safety Number group {g} was clipped in modal!"
            );
        }
    }
    app.active_modal = ActiveModal::None;

    // 5. SelectionBox clean right edge, no spurious Scrolled up banner,
    //    interactive `[a Accept]` pill on file offer & `[e Edit]`/`[x Del]` pills on own message
    app.add_msg_in_room(
        50,
        app.username.clone(),
        "My editable dispatch".into(),
        MessageKind::Normal,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );
    let own_idx = app.messages.len() - 1;
    app.selected_msg_index = Some(own_idx);
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(
            txt.contains("[e Edit]"),
            "Own message should show [e Edit] pill"
        );
        assert!(
            txt.contains("[x Del]"),
            "Own message should show [x Del] pill"
        );
        assert!(app.hit_areas.selection_pills.edit_pill.is_some());
        assert!(app.hit_areas.selection_pills.delete_pill.is_some());
        // No `:┆` timestamp bleed on right dashed border
        assert!(
            !txt.contains(":┆"),
            "Timestamp bled across SelectionBox right border!"
        );
    }

    // Replying when messages fit in viewport must NOT leave spurious `⇣ Scrolled up` banner
    app.set_reply_to_message(own_idx);
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(
            !txt.contains("Scrolled up"),
            "Spurious Scrolled up banner when viewport fits all messages"
        );
    }
    app.clear_reply_to();

    // File offer message exposes `[a Accept]` pill
    app.add_msg_in_room(
        51,
        "SYSTEM".into(),
        "**Cipher** offered `secret.txt` (128 B).".into(),
        MessageKind::System,
        None,
        ConversationTarget::Channel("ops".into()),
        None,
    );
    let offer_idx = app.messages.len() - 1;
    app.messages[offer_idx].file_offer_id = Some(5721);
    app.selected_msg_index = Some(offer_idx);
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(
            txt.contains("[a Accept]"),
            "File offer message should show [a Accept] pill"
        );
        assert!(app.hit_areas.selection_pills.accept_pill.is_some());
    }
    app.selected_msg_index = None;

    // 6. ShortcutsBar never leaves a dangling trailing `│`
    {
        let mut buf = Buffer::empty(Rect::new(0, 0, 56, 1));
        render_shortcuts_bar(
            &mut buf,
            Rect::new(0, 0, 56, 1),
            &app.theme,
            &[
                ("Enter", "send"),
                ("Ctrl+K", "switch"),
                ("Ctrl+F", "search"),
                ("Ctrl+E", "anon"),
                ("Ctrl+L", "lock"),
            ],
            None,
            Some("Night · ONLINE"),
        );
        let row_txt = buffer_text(&buf);
        let left_part = row_txt.split("Night").next().unwrap_or("").trim_end();
        assert!(
            !left_part.ends_with('│'),
            "ShortcutsBar left dangling separator: '{left_part}'"
        );
    }

    // 7. Exact `/verify Cipher` executes on single Enter
    app.composer.set_text("/verify Cipher");
    app.refresh_composer_dropdown();
    let (applied, exec_now) = app.slash_dropdown.apply_selected("/verify Cipher").unwrap();
    assert_eq!(applied, "/verify Cipher");
    assert!(
        exec_now,
        "Exact /verify match must execute immediately on Enter"
    );

    // 8. HexDump switches to 8 bytes/row when width < 78
    let hex_prev = VaultPreviewState::new("shards.bin".into(), vec![0x41u8; 32]);
    let narrow_hex = hex_prev.format_hex_lines_for_width(32, 72);
    assert_eq!(narrow_hex.len(), 4, "32 bytes at 8 B/row = 4 rows");
    assert!(
        narrow_hex[0].width() <= 50,
        "8-byte hex row must fit inside 72 cols"
    );
    let wide_hex = hex_prev.format_hex_lines_for_width(32, 82);
    assert_eq!(wide_hex.len(), 2, "32 bytes at 16 B/row = 2 rows");

    // 9. Word-boundary wrapping never splits "ISOTOPE" mid-word
    let ss = SyntaxSet::load_defaults_newlines();
    let ts = ThemeSet::load_defaults();
    let wrapped = render_markdown_message(
        "Copy invite URI and paste into any ISOTOPE client now",
        38,
        &app.theme,
        &ss,
        &ts,
    );
    let joined: Vec<String> = wrapped.iter().map(|l| l.to_string()).collect();
    assert!(
        joined.iter().any(|l| l.contains("ISOTOPE")),
        "Word wrapping must not split ISOTOPE mid-word: {joined:?}"
    );

    // 10. `1 peer` singular grammar, `/leave`, Pinned Messages Drawer, and `You DM` label
    app.channel_members
        .insert("ops".into(), vec![app.username.clone(), "Cipher".into()]);
    assert_eq!(app.active_channel_peer_count(), 1);
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(
            txt.contains("1 peer") && !txt.contains("1 peers"),
            "Singular 1 peer grammar"
        );
        assert!(
            app.hit_areas.room_pinned_btn.is_some(),
            "◆ pinned badge must be clickable"
        );
    }

    // Open Pinned Messages Drawer
    app.active_modal = ActiveModal::PinnedDrawer;
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(txt.contains("Pinned Messages"));
        assert!(!app.hit_areas.pinned_row_rects.is_empty());
    }
    app.active_modal = ActiveModal::None;

    // Leave secondary channel `#ops` (primary `#general` cannot be left)
    assert!(
        app.leave_channel("general").is_none(),
        "Cannot leave primary channel"
    );
    assert_eq!(app.leave_channel("ops"), Some("ops".into()));
    assert!(!app.channels.contains(&"ops".to_string()));

    // Inside `@Cipher` DM room, outbound DM displays `You DM` (not `You -> Cipher DM`)
    app.open_dm("Cipher");
    app.add_msg_in_room(
        77,
        "You -> Cipher".into(),
        "Direct hello".into(),
        MessageKind::DirectMessage,
        None,
        ConversationTarget::Direct("Cipher".into()),
        None,
    );
    {
        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                draw_ui(f, &mut app);
            })
            .unwrap();
        let txt = buffer_text(terminal.backend().buffer());
        assert!(txt.contains("You DM"), "DM room should display 'You DM'");
        assert!(
            !txt.contains("You -> Cipher DM"),
            "DM room should not display 'You -> Cipher DM'"
        );
    }
}

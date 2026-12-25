use chrono::Utc;
use isotope_crypto::ring_sig::{derive_ring_public_key, ring_sign, ring_verify};
use isotope_crypto::PLAINTEXT_SIZE;
use isotope_crypto::{AnomalyType, BehaviorProfile, Identity, NoiseSession};
use isotope_net::onion::{build_onion_packet, peel_onion_layer, Hop};
use isotope_net::{
    parse_onion_address, parse_proxy_chain, parse_target_address, read_http_message, read_packet,
    write_packet_as_client,
};
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};
use isotope_server::run_with_listener;
use isotope_tui::ui::render::draw_ui;
use isotope_tui::ui::{ActiveModal, AppState, MessageKind, RevealMode, Tab, ThemeKind};
use isotope_vault::{HiddenVault, Vault};
use pqcrypto_kyber::kyber1024::*;
use pqcrypto_traits::kem::{Ciphertext, PublicKey, SharedSecret};
use ratatui::backend::TestBackend;
use ratatui::Terminal;
use snow::Builder;
use std::fs;
use std::time::{Duration, Instant};
use tokio::net::{TcpListener, TcpStream};
use x25519_dalek::PublicKey as DhPublicKey;

fn unique_tmp(prefix: &str, ext: &str) -> String {
    format!(
        "{}/{}_{}_{}.{}",
        std::env::temp_dir().to_string_lossy(),
        prefix,
        std::process::id(),
        rand::random::<u32>(),
        ext
    )
}

#[test]
fn test_identity_dual_slot_and_distinct_passwords() {
    let path = unique_tmp("isotope_id", "id");
    let pass_ops = "OpsSecret123";
    let pass_casual = "CasualPass456";

    // Reject identical passwords
    assert!(Identity::setup_dual(&path, pass_ops, pass_ops).is_err());

    // Setup valid dual-slot identity
    Identity::setup_dual(&path, pass_ops, pass_casual).expect("Setup failed");

    let id_ops = Identity::load(&path, pass_ops).expect("Failed to load Ops");
    assert_eq!(id_ops.profile_type, "ops");

    let id_casual = Identity::load(&path, pass_casual).expect("Failed to load Casual");
    assert_eq!(id_casual.profile_type, "casual");
    assert_ne!(id_ops.fingerprint(), id_casual.fingerprint());

    assert!(Identity::load(&path, "WrongPass999").is_err());
    let _ = fs::remove_file(&path);
}

#[test]
fn test_packet_serialization_and_oversize_rejection() {
    let msg = WireMessage::Chat {
        id: 42,
        channel: "general".to_string(),
        sender: "Alice".to_string(),
        content: "Hello Quantum World".to_string(),
        timestamp: Utc::now(),
        ttl: None,
    };

    let data = bincode::serialize(&msg).unwrap();
    let packet = IsotopePacket::new(&data).unwrap();
    let wire_bytes = packet.to_bytes().unwrap();
    assert_eq!(wire_bytes.len(), PLAINTEXT_SIZE);

    let restored = IsotopePacket::from_bytes(&wire_bytes).unwrap();
    let restored_msg: WireMessage = bincode::deserialize(&restored.payload).unwrap();
    match restored_msg {
        WireMessage::Chat {
            id,
            sender,
            content,
            ..
        } => {
            assert_eq!(id, 42);
            assert_eq!(sender, "Alice");
            assert_eq!(content, "Hello Quantum World");
        }
        _ => panic!("Wrong message type"),
    }

    let huge = vec![0u8; PLAINTEXT_SIZE + 1000];
    assert!(IsotopePacket::new(&huge).is_err());
}

#[test]
fn test_ristretto_ring_signature_and_forgery_resistance() {
    let id1 = Identity::generate("m1").unwrap();
    let id2 = Identity::generate("m2").unwrap();
    let id3 = Identity::generate("m3").unwrap();
    let outsider = Identity::generate("attacker").unwrap();

    let ring = vec![
        derive_ring_public_key(&id1.keypair.private),
        derive_ring_public_key(&id2.keypair.private),
        derive_ring_public_key(&id3.keypair.private),
    ];

    let message = b"Anonymous post-quantum group attestation";
    let sig = ring_sign(message, &id2.keypair.private, &ring);

    assert!(!sig.is_empty());
    assert!(
        ring_verify(message, &sig, &ring),
        "Valid ring signature must verify"
    );
    assert!(
        !ring_verify(b"Tampered", &sig, &ring),
        "Tampered message must fail"
    );

    // Outsider cannot sign for the ring
    let outsider_sig = ring_sign(message, &outsider.keypair.private, &ring);
    assert!(
        outsider_sig.is_empty(),
        "Non-member must not produce a signature"
    );

    // Forged arbitrary bytes of exact valid length must fail verification
    let mut forged = vec![0x42u8; 32 + ring.len() * 32];
    assert!(
        !ring_verify(message, &forged, &ring),
        "Forged signature must fail"
    );

    // Bit-flip on valid signature must fail
    let mut mutated = sig.clone();
    mutated[5] ^= 0x01;
    assert!(
        !ring_verify(message, &mutated, &ring),
        "Mutated signature must fail"
    );
    forged[0] ^= 1;
    assert!(!ring_verify(message, &forged, &ring));
}

#[test]
fn test_vault_crud_and_delete_block_reclamation() {
    let path = unique_tmp("isotope_vault", "vault");
    let pass = "VaultSecret1";

    {
        let mut v = Vault::open(&path, pass).expect("Create failed");
        v.write_file("file1.txt", b"Data One").unwrap();
        v.write_file("file2.bin", &[0xAA; 9000]).unwrap();
        assert_eq!(v.list_files(), vec!["file1.txt", "file2.bin"]);
        v.delete_file("file2.bin").expect("Delete failed");
        assert_eq!(v.list_files(), vec!["file1.txt"]);
        assert!(v.read_file("file2.bin").is_err());

        // Writing a new file reuses reclaimed blocks instead of growing unboundedly
        let blocks_before = v.total_blocks;
        v.write_file("file3.bin", &[0xBB; 8000]).unwrap();
        assert_eq!(v.total_blocks, blocks_before);
    }

    {
        let mut v = Vault::open(&path, pass).expect("Reopen failed");
        assert_eq!(v.read_file("file1.txt").unwrap(), b"Data One");
        assert_eq!(v.read_file("file3.bin").unwrap(), vec![0xBB; 8000]);
    }

    assert!(Vault::open(&path, "WrongPass1").is_err());
    let _ = fs::remove_file(&path);
}

#[test]
fn test_hidden_vault_dual_region_plausible_deniability() {
    let path = unique_tmp("isotope_hidden", "vault");
    let outer_pass = "DecoyOuter1";
    let inner_pass = "RealHidden2";

    // Create fixed-size 32-block dual-region container
    let initial_len = {
        let mut hidden = HiddenVault::create(&path, outer_pass, inner_pass, 32)
            .expect("HiddenVault::create failed");
        assert!(hidden.is_inner());
        hidden
            .write_file("real_secret.txt", b"TOP SECRET INNER PAYLOAD")
            .expect("Write inner failed");
        fs::metadata(&path).unwrap().len()
    };

    // Open outer decoy volume and write decoy data
    {
        let mut outer = HiddenVault::open(&path, outer_pass).expect("Open outer failed");
        assert!(!outer.is_inner());
        assert!(outer.list_files().is_empty());
        outer
            .write_file("groceries.txt", b"Milk, Bread, Coffee")
            .expect("Write outer failed");
    }

    // Container file size MUST remain strictly constant after both inner and outer writes
    assert_eq!(
        fs::metadata(&path).unwrap().len(),
        initial_len,
        "Container size grew — plausible deniability broken!"
    );

    // Re-open BOTH volumes independently and verify zero cross-corruption
    {
        let mut outer = HiddenVault::open(&path, outer_pass).expect("Reopen outer failed");
        assert!(!outer.is_inner());
        assert_eq!(
            outer.read_file("groceries.txt").unwrap(),
            b"Milk, Bread, Coffee"
        );
        assert!(outer.read_file("real_secret.txt").is_err());
    }
    {
        let mut inner = HiddenVault::open(&path, inner_pass).expect("Reopen inner failed");
        assert!(inner.is_inner());
        assert_eq!(
            inner.read_file("real_secret.txt").unwrap(),
            b"TOP SECRET INNER PAYLOAD"
        );
        assert!(inner.read_file("groceries.txt").is_err());
    }

    assert!(HiddenVault::open(&path, "BadPassword9").is_err());
    let _ = fs::remove_file(&path);
}

#[test]
fn test_onion_3hop_build_and_peel_roundtrip() {
    let s1 = isotope_crypto::e2ee::random_x25519_secret();
    let s2 = isotope_crypto::e2ee::random_x25519_secret();
    let s3 = isotope_crypto::e2ee::random_x25519_secret();

    let hops = vec![
        Hop {
            pk: *DhPublicKey::from(&s1).as_bytes(),
            addr: "entry.onion:9001".into(),
        },
        Hop {
            pk: *DhPublicKey::from(&s2).as_bytes(),
            addr: "middle.onion:9002".into(),
        },
        Hop {
            pk: *DhPublicKey::from(&s3).as_bytes(),
            addr: "exit.onion:9003".into(),
        },
    ];

    let payload = b"Deep onion encrypted payload".to_vec();
    let pkt1 = build_onion_packet(payload.clone(), &hops).unwrap();

    let (next1, pkt2) = peel_onion_layer(&pkt1, &s1).unwrap();
    assert_eq!(next1.as_deref(), Some("middle.onion:9002"));

    let (next2, pkt3) = peel_onion_layer(&pkt2, &s2).unwrap();
    assert_eq!(next2.as_deref(), Some("exit.onion:9003"));

    let (next3, final_payload) = peel_onion_layer(&pkt3, &s3).unwrap();
    assert_eq!(next3, None);
    assert_eq!(final_payload, payload);
}

#[test]
fn test_address_and_proxy_parsing() {
    let (h, p) = parse_onion_address("abc123.onion:7878").unwrap();
    assert_eq!((h.as_str(), p), ("abc123.onion", 7878));
    assert!(parse_onion_address("127.0.0.1:7878").is_err());
    assert!(parse_target_address("127.0.0.1:7878", true).is_ok());
    assert!(parse_target_address("example.com:7878", true).is_err());

    let chain = parse_proxy_chain("127.0.0.1:9050, 127.0.0.1:9051").unwrap();
    assert_eq!(chain.len(), 2);
}

#[test]
fn test_anomaly_rapid_commands() {
    let mut profile = BehaviorProfile::new();
    profile.start_session();
    for _ in 0..35 {
        profile.record_command();
    }
    let alerts = profile.check_anomalies();
    assert!(
        alerts
            .iter()
            .any(|a| matches!(a, AnomalyType::RapidCommands { .. })),
        "Rapid command burst should trigger AnomalyType::RapidCommands"
    );
}

#[tokio::test]
async fn test_http_content_length_oom_dos_rejected() {
    let evil = b"POST /api HTTP/1.1\r\nContent-Length: 999999999999\r\n\r\n";
    let mut cursor = std::io::Cursor::new(evil.as_slice());
    let res = read_http_message(&mut cursor).await;
    assert!(
        res.is_err(),
        "Huge Content-Length must be rejected before allocation"
    );
    assert!(res.unwrap_err().to_string().contains("exceeds maximum"));
}

async fn connect_test_client(
    addr: std::net::SocketAddr,
    id: &Identity,
    username: &str,
    group: &str,
) -> (TcpStream, NoiseSession) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let mut hs = Builder::new("Noise_XX_25519_ChaChaPoly_BLAKE2b".parse().unwrap())
        .local_private_key(&id.keypair.private)
        .unwrap()
        .build_initiator()
        .unwrap();
    let mut buf = vec![0u8; 65535];

    let len = hs.write_message(&[], &mut buf).unwrap();
    write_packet_as_client(&mut stream, &buf[..len])
        .await
        .unwrap();
    let msg = read_packet(&mut stream).await.unwrap();
    hs.read_message(&msg, &mut buf).unwrap();
    let len = hs.write_message(&[], &mut buf).unwrap();
    write_packet_as_client(&mut stream, &buf[..len])
        .await
        .unwrap();

    let mut session = NoiseSession::new(hs).unwrap();

    // Kyber-1024 KEM
    let wire = read_packet(&mut stream).await.unwrap();
    let plain = session.decrypt(&wire).unwrap();
    let pkt = IsotopePacket::from_bytes(&plain).unwrap();
    let WireMessage::PQInit { public_key } = bincode::deserialize(&pkt.payload).unwrap() else {
        panic!("Expected PQInit");
    };
    let pk = PublicKey::from_bytes(&public_key).unwrap();
    let (ss, ct) = encapsulate(&pk);
    let fin = bincode::serialize(&WireMessage::PQFinish {
        ciphertext: ct.as_bytes().to_vec(),
    })
    .unwrap();
    let enc = session
        .encrypt(&IsotopePacket::new(&fin).unwrap().to_bytes().unwrap())
        .unwrap();
    write_packet_as_client(&mut stream, &enc).await.unwrap();
    session.upgrade_to_pq(ss.as_bytes(), true);

    // Join
    let join = bincode::serialize(&WireMessage::Join {
        username: username.to_string(),
        did: id.did(),
        group: group.to_string(),
    })
    .unwrap();
    let enc = session
        .encrypt(&IsotopePacket::new(&join).unwrap().to_bytes().unwrap())
        .unwrap();
    write_packet_as_client(&mut stream, &enc).await.unwrap();

    (stream, session)
}

async fn send_wire(stream: &mut TcpStream, session: &mut NoiseSession, msg: &WireMessage) {
    let data = bincode::serialize(msg).unwrap();
    let bytes = IsotopePacket::new(&data).unwrap().to_bytes().unwrap();
    let enc = session.encrypt(&bytes).unwrap();
    write_packet_as_client(stream, &enc).await.unwrap();
}

async fn recv_wire(stream: &mut TcpStream, session: &mut NoiseSession) -> WireMessage {
    let wire = tokio::time::timeout(Duration::from_secs(5), read_packet(stream))
        .await
        .expect("recv timed out")
        .expect("read failed");
    let plain = session.decrypt(&wire).expect("decrypt failed");
    let pkt = IsotopePacket::from_bytes(&plain).unwrap();
    bincode::deserialize(&pkt.payload).unwrap()
}

#[tokio::test]
async fn test_e2e_server_chat_rekey_duress_reactions_and_isolation() {
    let server_id = Identity::generate("server").unwrap();
    let alice_id = Identity::generate("alice").unwrap();
    let bob_id = Identity::generate("bob").unwrap();
    let eve_id = Identity::generate("eve").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let server_handle = tokio::spawn(async move {
        let _ = run_with_listener(listener, server_id, vec![], false).await;
    });

    let (mut alice_s, mut alice_sess) =
        connect_test_client(addr, &alice_id, "Alice", "alpha").await;
    let (mut bob_s, mut bob_sess) = connect_test_client(addr, &bob_id, "Bob", "alpha").await;
    let (mut eve_s, mut eve_sess) = connect_test_client(addr, &eve_id, "Eve", "beta").await;

    // 1. Alice sends Chat -> Bob receives canonical server-assigned ID + content
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::Chat {
            id: 0,
            channel: "alpha".into(),
            sender: "Alice".into(),
            content: "Hello Bob".into(),
            timestamp: Utc::now(),
            ttl: None,
        },
    )
    .await;

    let mut received_chat_id = 0u64;
    for _ in 0..8 {
        let m = recv_wire(&mut bob_s, &mut bob_sess).await;
        if let WireMessage::Chat {
            id,
            sender,
            content,
            ..
        } = m
        {
            assert_eq!(sender, "Alice");
            assert_eq!(content, "Hello Bob");
            assert!(id > 0);
            received_chat_id = id;
            break;
        }
    }
    assert!(received_chat_id > 0, "Bob never received Alice's Chat");

    // 2. Bob sends Reaction & Typing -> Alice receives both!
    send_wire(
        &mut bob_s,
        &mut bob_sess,
        &WireMessage::Reaction {
            message_id: received_chat_id,
            emoji: "🔥".into(),
            sender: "Bob".into(),
        },
    )
    .await;

    let mut got_reaction = false;
    for _ in 0..8 {
        let m = recv_wire(&mut alice_s, &mut alice_sess).await;
        if let WireMessage::Reaction {
            message_id,
            emoji,
            sender,
        } = m
        {
            assert_eq!(message_id, received_chat_id);
            assert_eq!(emoji, "🔥");
            assert_eq!(sender, "Bob");
            got_reaction = true;
            break;
        }
    }
    assert!(got_reaction, "Alice never received Bob's Reaction");

    // 3. Full-duplex 3-way Kyber-1024 PQ Key Rotation!
    let (rekey_pk, rekey_sk) = keypair();
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::PQRekey {
            public_key: rekey_pk.as_bytes().to_vec(),
        },
    )
    .await;

    let mut rekey_done = false;
    for _ in 0..8 {
        let m = recv_wire(&mut alice_s, &mut alice_sess).await;
        if let WireMessage::PQRekeyFinish { ciphertext } = m {
            let ct = Ciphertext::from_bytes(&ciphertext).unwrap();
            let ss = decapsulate(&ct, &rekey_sk);
            alice_sess.upgrade_pq_rx(ss.as_bytes(), true);
            send_wire(&mut alice_s, &mut alice_sess, &WireMessage::PQRekeyAck).await;
            alice_sess.upgrade_pq_tx(ss.as_bytes(), true);
            assert_eq!(alice_sess.rekey_epoch, 2);
            rekey_done = true;
            break;
        }
    }
    assert!(rekey_done, "PQ Rekey handshake did not complete");

    // 4. Send post-rekey Duress Signal from Alice -> Bob receives DuressAlert!
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::Signal(SignalType::Duress),
    )
    .await;

    let mut got_duress = false;
    for _ in 0..8 {
        let m = recv_wire(&mut bob_s, &mut bob_sess).await;
        if let WireMessage::DuressAlert { sender, group } = m {
            assert_eq!(sender, "Alice");
            assert_eq!(group, "alpha");
            got_duress = true;
            break;
        }
    }
    assert!(
        got_duress,
        "Bob never received Alice's post-rekey DuressAlert"
    );

    // 5. Cross-group isolation: Eve (in group "beta") must NOT receive alpha's DuressAlert
    // Send a chat from Eve in beta and ensure Eve only sees beta messages (not Alice's)
    send_wire(
        &mut eve_s,
        &mut eve_sess,
        &WireMessage::Chat {
            id: 0,
            channel: "beta".into(),
            sender: "Eve".into(),
            content: "Beta only".into(),
            timestamp: Utc::now(),
            ttl: None,
        },
    )
    .await;
    for _ in 0..5 {
        let m = recv_wire(&mut eve_s, &mut eve_sess).await;
        assert!(
            !matches!(m, WireMessage::DuressAlert { .. }),
            "Cross-group DuressAlert leaked to Eve!"
        );
        if let WireMessage::Chat { content, .. } = m {
            assert_eq!(content, "Beta only");
            break;
        }
    }

    server_handle.abort();
}

#[test]
fn test_tui_renders_cleanly_across_themes_modals_and_sizes() {
    for &kind in ThemeKind::ALL {
        let mut app = AppState::new("Ghost".into(), "A1B2C3D4".into(), "ops".into());
        app.settings.theme_kind = kind;
        app.theme = kind.resolve();
        app.status = "ONLINE".into();
        app.encryption_level = "KYBER-1024".into();
        app.peers = vec!["Cipher".into(), "Nyx".into()];

        // Empty chat -> renders Hero Card with shimmering Braille logo
        for (w, h) in [(48u16, 16u16), (110, 34), (160, 48)] {
            let backend = TestBackend::new(w, h);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|f| {
                    draw_ui(f, &mut app);
                })
                .unwrap();
        }

        // Smooth text reveal + Markdown + code block + reactions + slash dropdown
        app.settings.reveal_mode = RevealMode::Smooth;
        let id = app.add_msg_with_id(
            1,
            "Cipher".into(),
            "Hello **post-quantum** `world`!\n```rust\nlet x = 42;\n```".into(),
            MessageKind::Normal,
            None,
        );
        assert!(app.has_active_reveal());
        app.tick_reveals(Instant::now() + Duration::from_secs(2));
        assert!(!app.has_active_reveal());

        app.add_reaction(id, "🛡️".into(), "Nyx".into());
        app.composer.set_text("/va");
        app.slash_dropdown.update_for_input("/va");
        assert!(app.slash_dropdown.open);
        assert!(!app.slash_dropdown.matches.is_empty());

        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();

        // Render COMMS, VAULT, INTEL, Settings modal, and Help modal
        for tab in [Tab::Comms, Tab::Vault, Tab::Intel] {
            app.current_tab = tab;
            terminal
                .draw(|f| {
                    draw_ui(f, &mut app);
                })
                .unwrap();
        }
        app.current_tab = Tab::Comms;
        for modal in [ActiveModal::Settings, ActiveModal::Help] {
            app.active_modal = modal;
            terminal
                .draw(|f| {
                    draw_ui(f, &mut app);
                })
                .unwrap();
        }
    }
}

#[tokio::test]
async fn test_v6_zero_knowledge_e2ee_hub_double_ratchet_sender_keys_and_anon_ring() {
    use isotope_crypto::{
        ring_sign, ChannelSenderKey, DoubleRatchetSession, E2eeIdentity, PeerSenderKeyState,
        RingKeypair,
    };
    use isotope_server::{spawn_hub, HubConfig};

    let server_id = Identity::generate("HUB").unwrap();
    let mut hub = spawn_hub(
        HubConfig {
            bind_addr: "127.0.0.1".into(),
            port: 0,
            persist_state: false,
            auto_onion: false,
            ..HubConfig::default()
        },
        server_id,
    )
    .await
    .unwrap();

    let alice_id = Identity::generate("ALICE").unwrap();
    let bob_id = Identity::generate("BOB").unwrap();
    let (mut alice_s, mut alice_sess) =
        connect_test_client(hub.local_addr, &alice_id, "alice", "ops").await;
    let (mut bob_s, mut bob_sess) =
        connect_test_client(hub.local_addr, &bob_id, "bob", "ops").await;

    // 1. Bob publishes his signed PQXDH PreKeyBundle to the untrusted Hub
    let mut bob_e2ee = E2eeIdentity::generate();
    send_wire(
        &mut bob_s,
        &mut bob_sess,
        &WireMessage::PreKeyBundlePublish {
            bundle: bob_e2ee.export_bundle("bob"),
        },
    )
    .await;
    tokio::time::sleep(Duration::from_millis(40)).await;

    // 2. Alice requests Bob's PreKeyBundle from the Hub
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::PreKeyBundleRequest {
            target: "bob".into(),
        },
    )
    .await;

    let mut fetched_bundle = None;
    for _ in 0..8 {
        if let WireMessage::PreKeyBundleResponse { bundle, .. } =
            recv_wire(&mut alice_s, &mut alice_sess).await
        {
            fetched_bundle = bundle;
            break;
        }
    }
    let bundle = fetched_bundle.expect("Hub must serve Bob's signed PreKeyBundle");

    // 3. Alice sends a Zero-Knowledge PQXDH + Double Ratchet Direct Message through the Hub
    let mut alice_dr = DoubleRatchetSession::init_alice(&bundle).unwrap();
    let secret_dm = b"TOP-SECRET-E2EE-PAYLOAD-ZERO-KNOWLEDGE";
    let env = alice_dr.encrypt(secret_dm).unwrap();
    // Prove the wire ciphertext leaks zero plaintext bytes to the Hub!
    assert!(!env.ciphertext.windows(6).any(|w| w == b"SECRET"));
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::E2eeDirectMessage {
            id: 0,
            sender: "alice".into(),
            target: "bob".into(),
            envelope: env,
            timestamp: Utc::now(),
            ttl: None,
        },
    )
    .await;

    let mut decrypted_dm = None;
    for _ in 0..8 {
        if let WireMessage::E2eeDirectMessage { envelope, .. } =
            recv_wire(&mut bob_s, &mut bob_sess).await
        {
            let init = envelope.pqxdh.as_ref().unwrap();
            let mut bob_dr = DoubleRatchetSession::init_bob(&mut bob_e2ee, init).unwrap();
            decrypted_dm = Some(bob_dr.decrypt(&envelope).unwrap());
            break;
        }
    }
    assert_eq!(decrypted_dm.as_deref(), Some(secret_dm.as_slice()));

    // 4. Sender Keys Zero-Knowledge #channel broadcast + Ristretto255 SAG /anon verification
    let mut alice_sk = ChannelSenderKey::generate("ops", "alice", 1);
    let mut bob_rx_sk = PeerSenderKeyState::from_distribution(&alice_sk.distribution()).unwrap();
    let sk_msg = alice_sk.encrypt(b"opaque channel msg").unwrap();
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::E2eeChannelMessage {
            id: 0,
            channel: "ops".into(),
            msg: sk_msg,
            reply_to: None,
            timestamp: Utc::now(),
        },
    )
    .await;

    let mut decrypted_chan = None;
    for _ in 0..8 {
        if let WireMessage::E2eeChannelMessage { msg, .. } =
            recv_wire(&mut bob_s, &mut bob_sess).await
        {
            decrypted_chan = Some(bob_rx_sk.decrypt(&msg).unwrap());
            break;
        }
    }
    assert_eq!(
        decrypted_chan.as_deref(),
        Some(b"opaque channel msg".as_slice())
    );

    // 5. Ring-Signed Anonymous /anon frame verified by Hub and broadcast to channel
    let rk_a = RingKeypair::generate();
    let signer_seed: [u8; 32] = rand::random();
    let pk_b: [u8; 32] = isotope_crypto::derive_ring_public_key(&signer_seed)
        .try_into()
        .unwrap();
    let rk_c = RingKeypair::generate();
    let ring_vecs = vec![rk_a.public.to_vec(), pk_b.to_vec(), rk_c.public.to_vec()];
    let anon_body = b"whistleblower anonymous report";
    let sig = ring_sign(anon_body, &signer_seed, &ring_vecs);
    assert!(
        !sig.is_empty(),
        "ring_sign must produce a non-empty SAG proof"
    );
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::AnonRingMessage {
            id: 0,
            channel: "ops".into(),
            payload: anon_body.to_vec(),
            ring_keys: vec![rk_a.public, pk_b, rk_c.public],
            signature: sig,
            timestamp: Utc::now(),
        },
    )
    .await;

    let mut got_anon = false;
    for _ in 0..8 {
        if let WireMessage::AnonRingMessage { payload, .. } =
            recv_wire(&mut bob_s, &mut bob_sess).await
        {
            assert_eq!(payload, anon_body);
            got_anon = true;
            break;
        }
    }
    assert!(
        got_anon,
        "Verified Ristretto255 SAG /anon frame must reach channel peers"
    );
    assert!(
        hub.state
            .e2ee_frames_routed
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 2
    );
    assert!(
        hub.state
            .anon_frames_routed
            .load(std::sync::atomic::Ordering::Relaxed)
            >= 1
    );
    hub.shutdown();
}

#[test]
fn test_v6_ui_modals_vault_preview_bookmarks_and_wizards() {
    use isotope_crypto::{SafetyNumber, TrustState};
    use isotope_tui::ui::widgets::vault_preview::{
        SafetyVerifyModalState, VaultPreviewMode, VaultPreviewState,
    };
    use isotope_vault::{
        load_bookmarks, upsert_bookmark, HiddenVault, HubBookmark, TranscriptEntry,
        TranscriptStore, TransportKind, DEFAULT_HIDDEN_VAULT_BLOCKS,
    };

    // 1. Real vs Duress Vault Bookmarks & Transcript Isolation
    let dir = tempfile::tempdir().unwrap();
    let vp = dir.path().join("test.vault");
    let _ =
        HiddenVault::create(&vp, "OuterPass1", "InnerPass2", DEFAULT_HIDDEN_VAULT_BLOCKS).unwrap();

    let mut real_v = HiddenVault::open(&vp, "InnerPass2").unwrap();
    upsert_bookmark(
        real_v.vault_mut(),
        HubBookmark {
            label: "SecretOpsHub".into(),
            address: "secretv3.onion:7878".into(),
            pinned_fingerprint: "FP_SECRET".into(),
            default_channel: "ops".into(),
            transport: TransportKind::default(),
            cover_traffic: true,
            last_connected_unix: Some(1234),
        },
    )
    .unwrap();
    let mut ts = TranscriptStore::load_from_vault(real_v.vault_mut(), true);
    ts.append(
        TranscriptEntry {
            id: "1".into(),
            channel: "ops".into(),
            sender: "alice".into(),
            body: "quantum rendezvous".into(),
            timestamp: Utc::now(),
            e2ee_verified: true,
            is_anon_ring: false,
        },
        Some(real_v.vault_mut()),
    )
    .unwrap();
    assert_eq!(ts.search("rendezvous", 10).len(), 1);
    drop(real_v);

    // Duress password sees ZERO Real bookmarks and ZERO Real transcripts!
    let mut decoy_v = HiddenVault::open(&vp, "OuterPass1").unwrap();
    assert!(load_bookmarks(decoy_v.vault_mut()).is_empty());
    let decoy_ts = TranscriptStore::load_from_vault(decoy_v.vault_mut(), true);
    assert!(decoy_ts.entries.is_empty());

    // 2. Render ALL new v0.1.0 TUI Modals, Timeline Rail, Sticky Header, SelectionBox & FPS HUD
    let mut app = AppState::new("Ghost".into(), "A1B2C3D4".into(), "ops".into());
    app.show_fps_hud = true;
    app.follow_tail = false;
    app.peers = vec!["Cipher".into(), "Nyx".into()];
    app.vault_files = vec![("notes.md".into(), 512), ("logo.png".into(), 4096)];
    let mid = app.add_msg_with_id(
        42,
        "Cipher".into(),
        "| A | B |\n|---|---|\n| $E=mc^2$ | `kyber` |".into(),
        MessageKind::AnonRing,
        None,
    );
    app.pinned_ids.insert(mid);
    app.selected_msg_index = Some(0);
    app.open_command_palette();

    let backend = TestBackend::new(120, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    app.open_history_search();
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    app.active_modal = ActiveModal::MessageInspect;
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    app.vault_preview = Some(VaultPreviewState::new(
        "audit.rs".into(),
        b"fn main() { println!(\"zero-disk\"); }".to_vec(),
    ));
    app.active_modal = ActiveModal::VaultPreview;
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
    if let Some(ref mut prev) = app.vault_preview {
        prev.mode = VaultPreviewMode::HexDump;
    }
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();

    app.safety_verify = Some(SafetyVerifyModalState {
        peer_handle: "Cipher".into(),
        peer_fp: "AABBCCDD".into(),
        safety: SafetyNumber::compute(b"local", b"peer"),
        trust_state: TrustState::Verified,
    });
    app.active_modal = ActiveModal::SafetyVerify;
    terminal
        .draw(|f| {
            draw_ui(f, &mut app);
        })
        .unwrap();
}

#[tokio::test]
async fn test_p0_cross_channel_isolation_ttl_members_dm_ack_and_edit_retract() {
    use isotope_server::{spawn_hub, HubConfig};

    let server_id = Identity::generate("HUB").unwrap();
    let mut hub = spawn_hub(
        HubConfig {
            bind_addr: "127.0.0.1".into(),
            port: 0,
            persist_state: false,
            auto_onion: false,
            ..HubConfig::default()
        },
        server_id,
    )
    .await
    .unwrap();

    let alice_id = Identity::generate("ALICE").unwrap();
    let bob_id = Identity::generate("BOB").unwrap();
    let charlie_id = Identity::generate("CHARLIE").unwrap();

    let (mut alice_s, mut alice_sess) =
        connect_test_client(hub.local_addr, &alice_id, "Alice", "general").await;
    let (mut bob_s, mut bob_sess) =
        connect_test_client(hub.local_addr, &bob_id, "Bob", "general").await;
    let (mut charlie_s, mut charlie_sess) =
        connect_test_client(hub.local_addr, &charlie_id, "Charlie", "general").await;

    // Alice & Charlie subscribe to secondary channel `#ops`; Bob stays ONLY in `#general`
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::ChannelSubscribe {
            channel: "ops".into(),
        },
    )
    .await;
    send_wire(
        &mut charlie_s,
        &mut charlie_sess,
        &WireMessage::ChannelSubscribe {
            channel: "ops".into(),
        },
    )
    .await;
    tokio::time::sleep(Duration::from_millis(60)).await;

    // 1. Alice sends a secret `#ops` message with TTL=45s
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::Chat {
            id: 0,
            channel: "ops".into(),
            sender: "Alice".into(),
            content: "TOP SECRET OPS ONLY MESSAGE".into(),
            timestamp: Utc::now(),
            ttl: Some(45),
        },
    )
    .await;

    // Charlie (subscribed to `#ops`) MUST receive it with channel="ops" and ttl=Some(45)
    let mut ops_msg_id = 0u64;
    let mut saw_ops_members = false;
    for _ in 0..16 {
        let m = recv_wire(&mut charlie_s, &mut charlie_sess).await;
        match m {
            WireMessage::ChannelMembers { channel, members } if channel == "ops" => {
                if members == vec!["Alice".to_string(), "Charlie".to_string()] {
                    saw_ops_members = true;
                }
            }
            WireMessage::Chat {
                id,
                channel,
                sender,
                content,
                ttl,
                ..
            } if channel == "ops" => {
                assert_eq!(sender, "Alice");
                assert_eq!(content, "TOP SECRET OPS ONLY MESSAGE");
                assert_eq!(ttl, Some(45));
                ops_msg_id = id;
                break;
            }
            _ => {}
        }
    }
    assert!(ops_msg_id > 0, "Charlie never received #ops message");
    assert!(
        saw_ops_members,
        "Hub should broadcast sorted ChannelMembers for #ops"
    );

    // 2. Alice then sends a `#general` message; Bob must ONLY see `#general`, NEVER `#ops`!
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::Chat {
            id: 0,
            channel: "general".into(),
            sender: "Alice".into(),
            content: "Public general ping".into(),
            timestamp: Utc::now(),
            ttl: None,
        },
    )
    .await;

    let mut bob_got_general = false;
    let mut bob_peer_list_sorted = false;
    for _ in 0..16 {
        let m = recv_wire(&mut bob_s, &mut bob_sess).await;
        match m {
            WireMessage::PeerList { peers } => {
                let mut sorted = peers.clone();
                sorted.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
                assert_eq!(peers, sorted, "PeerList must be sorted alphabetically");
                if peers.len() == 2 {
                    bob_peer_list_sorted = true;
                }
            }
            WireMessage::Chat {
                channel, content, ..
            } => {
                assert_ne!(
                    content, "TOP SECRET OPS ONLY MESSAGE",
                    "#ops message must not leak into #general"
                );
                assert_eq!(channel, "general");
                if content == "Public general ping" {
                    bob_got_general = true;
                    break;
                }
            }
            _ => {}
        }
    }
    assert!(bob_got_general, "Bob must receive #general message");
    assert!(bob_peer_list_sorted, "Bob must receive sorted PeerList");

    // 3. DirectMessage ID reconciliation (DirectMessageAck) & ReadReceipt back to sender
    let local_dm_id = 1_000_042u64;
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::DirectMessage {
            id: local_dm_id,
            sender: "Alice".into(),
            target: "Bob".into(),
            content: "Secret DM".into(),
            timestamp: Utc::now(),
            ttl: Some(30),
        },
    )
    .await;

    let mut canonical_dm_id = 0u64;
    for _ in 0..16 {
        if let WireMessage::DirectMessageAck {
            local_id,
            message_id,
        } = recv_wire(&mut alice_s, &mut alice_sess).await
        {
            assert_eq!(local_id, local_dm_id);
            assert!(message_id > 0);
            canonical_dm_id = message_id;
            break;
        }
    }
    assert!(
        canonical_dm_id > 0,
        "Alice must receive DirectMessageAck with canonical ID"
    );

    let mut bob_dm_id = 0u64;
    for _ in 0..10 {
        if let WireMessage::DirectMessage { id, content, .. } =
            recv_wire(&mut bob_s, &mut bob_sess).await
        {
            assert_eq!(content, "Secret DM");
            bob_dm_id = id;
            break;
        }
    }
    assert_eq!(bob_dm_id, canonical_dm_id);

    send_wire(
        &mut bob_s,
        &mut bob_sess,
        &WireMessage::ReadReceipt {
            message_id: bob_dm_id,
            reader: "Bob".into(),
        },
    )
    .await;

    let mut alice_got_dm_receipt = false;
    for _ in 0..10 {
        if let WireMessage::ReadReceipt { message_id, reader } =
            recv_wire(&mut alice_s, &mut alice_sess).await
        {
            if message_id == canonical_dm_id && reader == "Bob" {
                alice_got_dm_receipt = true;
                break;
            }
        }
    }
    assert!(
        alice_got_dm_receipt,
        "Alice must receive Bob's DM ReadReceipt matching canonical ID"
    );

    // 4. MessageEdit & MessageRetract in `#ops` reach Charlie
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::MessageEdit {
            message_id: ops_msg_id,
            channel: "ops".into(),
            sender: "Alice".into(),
            new_content: "UPDATED OPS INTEL".into(),
        },
    )
    .await;
    send_wire(
        &mut alice_s,
        &mut alice_sess,
        &WireMessage::MessageRetract {
            message_id: ops_msg_id,
            channel: "ops".into(),
            sender: "Alice".into(),
        },
    )
    .await;

    let mut saw_edit = false;
    let mut saw_retract = false;
    for _ in 0..10 {
        match recv_wire(&mut charlie_s, &mut charlie_sess).await {
            WireMessage::MessageEdit {
                message_id,
                new_content,
                ..
            } if message_id == ops_msg_id && new_content == "UPDATED OPS INTEL" => {
                saw_edit = true;
            }
            WireMessage::MessageRetract { message_id, .. } if message_id == ops_msg_id => {
                saw_retract = true;
                break;
            }
            _ => {}
        }
    }
    assert!(
        saw_edit && saw_retract,
        "Charlie must receive MessageEdit and MessageRetract"
    );

    hub.shutdown();
}

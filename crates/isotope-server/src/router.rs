use anyhow::{anyhow, bail, Result};
use chrono::{Local, Utc};
use crossterm::style::Stylize;
use pqcrypto_kyber::kyber1024::*;
use pqcrypto_traits::kem::{Ciphertext, PublicKey, SharedSecret};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio::time::{timeout, Duration};

use super::admin::handle_admin_command;
use super::handshake::perform_server_handshake;
use super::state::{
    ClientOut, ServerState, StoredMessage, UserSession, CLIENT_CHANNEL_CAPACITY,
    MAX_MAILBOX_PER_USER, MAX_MAILBOX_TOTAL,
};
use isotope_crypto::defaults::READ_TIMEOUT_SEC;
use isotope_crypto::Identity;
use isotope_net::{read_packet, write_packet_as_server};
use isotope_protocol::{IsotopePacket, SignalType, WireMessage};

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};

static TUI_STDOUT_SUPPRESSED: AtomicBool = AtomicBool::new(false);

/// Suppress raw stdout logging while the interactive Server Operations TUI owns the terminal.
pub fn set_tui_stdout_suppressed(suppressed: bool) {
    TUI_STDOUT_SUPPRESSED.store(suppressed, AtomicOrdering::Relaxed);
}

pub fn log_event(addr: SocketAddr, icon: &str, title: &str, details: String) {
    if TUI_STDOUT_SUPPRESSED.load(AtomicOrdering::Relaxed) {
        return;
    }
    let time = Local::now().format("%H:%M:%S").to_string().dim();
    println!(
        "{} {} | {} {:<5} | {}",
        time,
        addr.to_string().dim(),
        icon,
        title,
        details
    );
}

pub async fn handle_client(
    mut stream: TcpStream,
    id: Arc<Identity>,
    state: Arc<ServerState>,
    addr: SocketAddr,
) -> Result<()> {
    let (session, fp) = perform_server_handshake(&mut stream, &id, addr).await?;

    // Check fingerprint ban immediately after authenticated Noise handshake
    if let Some(reason) = state.blacklist.get(&fp) {
        log_event(
            addr,
            "🚫",
            "BANNED",
            format!(
                "Fingerprint {} rejected ({})",
                &fp[..fp.len().min(8)],
                reason.value()
            ),
        );
        bail!("Fingerprint banned");
    }

    let (client_tx, mut client_rx) = mpsc::channel::<ClientOut>(CLIENT_CHANNEL_CAPACITY);

    let username: String;
    let user_did: String;
    let group: String;
    {
        let wire_buf = timeout(
            Duration::from_secs(READ_TIMEOUT_SEC),
            read_packet(&mut stream),
        )
        .await??;
        let decrypted = session
            .lock()
            .map_err(|e| anyhow!("Lock poisoned: {}", e))?
            .decrypt(&wire_buf)?;
        let packet = IsotopePacket::from_bytes(&decrypted)?;

        if let Ok(WireMessage::Join {
            username: u,
            did: d,
            group: g,
        }) = bincode::deserialize(&packet.payload)
        {
            username = u
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .take(32)
                .collect();

            if username.is_empty() {
                bail!("Invalid username");
            }
            user_did = d;
            group = if g.trim().is_empty() {
                "public".to_string()
            } else {
                g.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .take(32)
                    .collect()
            };

            if let Some(reason) = state.blacklist.get(&username) {
                log_event(
                    addr,
                    "🚫",
                    "BANNED",
                    format!(
                        "Fingerprint {} rejected ({})",
                        &fp[..fp.len().min(8)],
                        reason.value()
                    ),
                );
                bail!("User Banned");
            }

            // Enforce unique active usernames (prevents impersonation & mailbox theft)
            let duplicate = state
                .users
                .iter()
                .any(|u| u.value().username.eq_ignore_ascii_case(&username) && u.key() != &fp);
            if duplicate {
                let err_msg = WireMessage::System {
                    content: format!("Username '{}' is already active on this hub.", username),
                };
                if let Ok(data) = bincode::serialize(&err_msg) {
                    if let Ok(pkt) = IsotopePacket::new(&data) {
                        if let Ok(bytes) = pkt.to_bytes() {
                            let enc_opt = session
                                .lock()
                                .map_err(|e| anyhow!("Lock poisoned: {}", e))?
                                .encrypt(&bytes)
                                .ok();
                            if let Some(enc) = enc_opt {
                                let _ = write_packet_as_server(&mut stream, &enc).await;
                            }
                        }
                    }
                }
                bail!("Duplicate username: {}", username);
            }

            state.users.insert(
                fp.clone(),
                UserSession {
                    username: username.clone(),
                    group: group.clone(),
                    fp: fp.clone(),
                    tx: client_tx.clone(),
                },
            );

            log_event(
                addr,
                "●",
                "JOINED",
                format!("Client {} authenticated", &fp[..fp.len().min(8)]),
            );
            state.push_log(
                "●",
                "JOIN",
                format!(
                    "**@{}** authenticated in `#{}` · key `{}…`",
                    username,
                    group,
                    &fp[..fp.len().min(10)]
                ),
            );

            state.send_to_group(
                &group,
                WireMessage::Join {
                    username: username.clone(),
                    did: user_did.clone(),
                    group: group.clone(),
                },
                None,
            );
            state.broadcast_peer_list(&group);
            state.broadcast_channel_members(&group);

            // Deliver offline mailbox (keyed by fingerprint first, fallback username)
            let stored_msgs = state
                .mailbox
                .remove(&fp)
                .map(|(_, v)| v)
                .or_else(|| state.mailbox.remove(&username).map(|(_, v)| v));

            if let Some(stored_msgs) = stored_msgs {
                let now = Instant::now();
                let original_count = stored_msgs.len();
                let valid_msgs: Vec<_> = stored_msgs
                    .into_iter()
                    .filter(|sm| sm.expires_at.map_or(true, |exp| exp > now))
                    .collect();

                let expired = original_count - valid_msgs.len();
                if expired > 0 {
                    log_event(
                        addr,
                        "🗑️",
                        "TTL",
                        format!("Discarded {} expired messages", expired),
                    );
                }

                if !valid_msgs.is_empty() {
                    log_event(
                        addr,
                        "📬",
                        "MAILBOX",
                        format!(
                            "Delivered {} queued messages to {}",
                            valid_msgs.len(),
                            &fp[..fp.len().min(8)]
                        ),
                    );
                    for sm in valid_msgs {
                        let data = bincode::serialize(&sm.msg)?;
                        let pkt = IsotopePacket::new(&data)?;
                        let enc = session
                            .lock()
                            .map_err(|e| anyhow!("Lock poisoned: {}", e))?
                            .encrypt(&pkt.to_bytes()?)?;
                        write_packet_as_server(&mut stream, &enc).await?;
                    }
                }
            }
        } else {
            bail!("Expected JOIN");
        }
    }

    let (mut reader, mut writer) = stream.into_split();
    let sess_read = session.clone();
    let sess_write = session.clone();

    let my_fp = fp.clone();
    let my_username = username.clone();
    let my_group = group.clone();
    let state_inner = state.clone();
    let my_tx = client_tx.clone();

    // Pending RX shared secret awaiting client's PQRekeyAck for race-free full-duplex ratchet
    let mut pending_rx_rekey_ss: Option<Vec<u8>> = None;

    tokio::select! {
        _ = async {
            loop {
                let wire_res = timeout(Duration::from_secs(READ_TIMEOUT_SEC), read_packet(&mut reader)).await;
                let Ok(Ok(wire)) = wire_res else { break };

                let plain = {
                    let mut lock = match sess_read.lock() {
                        Ok(l) => l,
                        Err(_) => break,
                    };
                    match lock.decrypt(&wire) {
                        Ok(p) => p,
                        Err(_) => break, // Fatal AEAD error — close connection
                    }
                };

                let Ok(pkt) = IsotopePacket::from_bytes(&plain) else { continue };
                let Ok(msg) = bincode::deserialize::<WireMessage>(&pkt.payload) else { continue };

                match msg {
                    WireMessage::Heartbeat | WireMessage::Dummy { .. } | WireMessage::Version { .. } => {}

                    WireMessage::Chat {
                        channel,
                        content,
                        ttl,
                        ..
                    } => {
                        let target_chan = {
                            let clean = channel.trim().trim_start_matches('#');
                            if clean.is_empty() {
                                my_group.clone()
                            } else {
                                clean.to_string()
                            }
                        };
                        if state_inner.is_in_channel(&target_chan, &my_fp) {
                            let id = state_inner.alloc_msg_id();
                            state_inner
                                .total_frames_routed
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            state_inner.send_to_channel(
                                &target_chan,
                                WireMessage::Chat {
                                    id,
                                    channel: target_chan.clone(),
                                    sender: my_username.clone(),
                                    content,
                                    timestamp: Utc::now(),
                                    ttl,
                                },
                                None,
                            );
                        }
                    }

                    WireMessage::DirectMessage {
                        id: local_id,
                        target,
                        content,
                        timestamp,
                        ttl,
                        ..
                    } => {
                        let id = state_inner.alloc_msg_id();
                        state_inner.record_dm_sender(id, my_fp.clone());
                        if local_id > 0 {
                            state_inner.send_to_fp(
                                &my_fp,
                                ClientOut::Message(WireMessage::DirectMessageAck {
                                    local_id,
                                    message_id: id,
                                }),
                            );
                        }
                        let safe_msg = WireMessage::DirectMessage {
                            id,
                            sender: my_username.clone(),
                            target: target.clone(),
                            content,
                            timestamp,
                            ttl,
                        };

                        if !state_inner.send_to_username(&target, safe_msg.clone()) {
                            if state_inner.total_mailbox_count() < MAX_MAILBOX_TOTAL {
                                let expires_at = ttl.map(|secs| Instant::now() + Duration::from_secs(secs));
                                let mut entry = state_inner
                                    .mailbox
                                    .entry(target.clone())
                                    .or_default();
                                if entry.len() < MAX_MAILBOX_PER_USER {
                                    entry.push(StoredMessage { msg: safe_msg, expires_at });
                                    log_event(
                                        addr,
                                        "📥",
                                        "SAVED",
                                        format!("Queued offline DM (TTL: {:?})", ttl),
                                    );
                                }
                            }
                        }
                    }

                    WireMessage::Signal(SignalType::Duress) => {
                        log_event(
                            addr,
                            "🚨",
                            "DURESS",
                            format!(
                                "Emergency distress signal from {}",
                                &my_fp[..my_fp.len().min(8)]
                            ),
                        );
                        state_inner.send_to_group(
                            &my_group,
                            WireMessage::DuressAlert {
                                sender: my_username.clone(),
                                group: my_group.clone(),
                            },
                            Some(&my_fp),
                        );
                    }

                    WireMessage::Typing { is_typing, .. } => {
                        state_inner.send_to_group(
                            &my_group,
                            WireMessage::Typing {
                                user: my_username.clone(),
                                is_typing,
                            },
                            Some(&my_fp),
                        );
                    }

                    WireMessage::ReadReceipt { message_id, .. } => {
                        let rr = WireMessage::ReadReceipt {
                            message_id,
                            reader: my_username.clone(),
                        };
                        if let Some(dm_sender_fp) = state_inner
                            .dm_senders
                            .get(&message_id)
                            .map(|r| r.value().clone())
                        {
                            if dm_sender_fp != my_fp {
                                state_inner.send_to_fp(&dm_sender_fp, ClientOut::Message(rr));
                            }
                        } else {
                            state_inner.send_to_group(&my_group, rr.clone(), Some(&my_fp));
                            let sub_chans: Vec<String> = state_inner
                                .channel_members
                                .iter()
                                .filter(|e| e.key() != &my_group && e.value().contains(&my_fp))
                                .map(|e| e.key().clone())
                                .collect();
                            for ch in sub_chans {
                                state_inner.send_to_channel(&ch, rr.clone(), Some(&my_fp));
                            }
                        }
                    }

                    WireMessage::Reaction { message_id, emoji, .. } => {
                        let safe_emoji: String = emoji.chars().take(8).collect();
                        if !safe_emoji.is_empty() {
                            state_inner.send_to_group(
                                &my_group,
                                WireMessage::Reaction {
                                    message_id,
                                    emoji: safe_emoji,
                                    sender: my_username.clone(),
                                },
                                None,
                            );
                        }
                    }

                    WireMessage::PQRekey { public_key } => {
                        if public_key.len() == pqcrypto_kyber::kyber1024::public_key_bytes() {
                            if let Ok(pk) = PublicKey::from_bytes(&public_key) {
                                let (ss, ct) = encapsulate(&pk);
                                let ss_bytes = ss.as_bytes().to_vec();
                                pending_rx_rekey_ss = Some(ss_bytes.clone());
                                let _ = my_tx
                                    .send(ClientOut::RekeyFinish {
                                        ciphertext: ct.as_bytes().to_vec(),
                                        shared_secret: ss_bytes,
                                    })
                                    .await;
                                log_event(
                                    addr,
                                    "🔑",
                                    "REKEY",
                                    format!(
                                        "Rotated Kyber-1024 session key for {}",
                                        &my_fp[..my_fp.len().min(8)]
                                    ),
                                );
                            }
                        }
                    }

                    WireMessage::PQRekeyAck => {
                        if let Some(ss) = pending_rx_rekey_ss.take() {
                            if let Ok(mut lock) = sess_read.lock() {
                                lock.upgrade_pq_rx(&ss, false);
                            }
                        }
                    }

                    WireMessage::FileOffer {
                        file_name,
                        file_size,
                        id,
                        blake3_hash,
                        ..
                    } => {
                        state_inner.file_offers.insert(id, (my_fp.clone(), my_group.clone()));
                        log_event(
                            addr,
                            "📎",
                            "FILE",
                            format!(
                                "Client {} relayed file offer ({} B)",
                                &my_fp[..my_fp.len().min(8)],
                                file_size
                            ),
                        );
                        state_inner.send_to_group(
                            &my_group,
                            WireMessage::FileOffer {
                                sender: my_username.clone(),
                                file_name,
                                file_size,
                                id,
                                blake3_hash,
                            },
                            Some(&my_fp),
                        );
                    }

                    WireMessage::FileRequest { file_id, receiver } => {
                        // Record this requester as authorized to receive chunks for `file_id`
                        let allowed = state_inner
                            .file_offers
                            .get(&file_id)
                            .map(|entry| entry.value().1 == my_group)
                            .unwrap_or(false);
                        if allowed {
                            state_inner
                                .file_downloaders
                                .entry(file_id)
                                .or_insert_with(HashSet::new)
                                .insert(my_fp.clone());
                            // Route request to the file offerer
                            if let Some(offer) = state_inner.file_offers.get(&file_id) {
                                let offerer_fp = offer.value().0.clone();
                                state_inner.send_to_fp(
                                    &offerer_fp,
                                    ClientOut::Message(WireMessage::FileRequest {
                                        file_id,
                                        receiver: my_username.clone(),
                                    }),
                                );
                            } else {
                                state_inner.send_to_username(
                                    &receiver,
                                    WireMessage::FileRequest {
                                        file_id,
                                        receiver: my_username.clone(),
                                    },
                                );
                            }
                        }
                    }

                    WireMessage::FileChunk {
                        file_id,
                        chunk_index,
                        total_chunks,
                        data,
                    } => {
                        if data.len() > 3072 {
                            continue;
                        }
                        // Unicast ONLY to peers in the same group who explicitly requested `file_id`
                        let recipients: Vec<String> = state_inner
                            .file_downloaders
                            .get(&file_id)
                            .map(|set| set.value().iter().cloned().collect())
                            .unwrap_or_default();

                        let chunk_msg = WireMessage::FileChunk {
                            file_id,
                            chunk_index,
                            total_chunks,
                            data,
                        };
                        for dest_fp in recipients {
                            if let Some(sess) = state_inner.users.get(&dest_fp) {
                                let tx = sess.tx.clone();
                                drop(sess);
                                // Use async send with timeout so file transfers backpressure cleanly without dropping chunks
                                let _ = timeout(
                                    Duration::from_secs(5),
                                    tx.send(ClientOut::Message(chunk_msg.clone())),
                                )
                                .await;
                            }
                        }
                        if total_chunks > 0 && chunk_index + 1 >= total_chunks {
                            state_inner.file_downloaders.remove(&file_id);
                        }
                    }

                    WireMessage::AdminCommand { command, target } => {
                        handle_admin_command(
                            command,
                            target,
                            &my_username,
                            &my_fp,
                            &my_group,
                            addr,
                            &state_inner,
                            log_event,
                        )
                        .await;
                    }

                    WireMessage::VoicePacket { data } => {
                        state_inner.send_to_group(
                            &my_group,
                            WireMessage::VoicePacket { data },
                            Some(&my_fp),
                        );
                    }

                    // --- ISOTOPE v0.1.0 Zero-Knowledge E2EE, Multi-Channel & Ring-Signed Anon ---
                    WireMessage::PreKeyBundlePublish { bundle } => {
                        if bundle.verify_signatures().is_ok() {
                            state_inner
                                .prekey_bundles
                                .insert(my_username.clone(), bundle);
                            state_inner.push_log(
                                "◆",
                                "PREKEY",
                                format!("`@{}` published signed **PQXDH** prekey bundle (`Ed25519` + `Kyber-1024`)", my_username),
                            );
                        }
                    }

                    WireMessage::PreKeyBundleRequest { target } => {
                        let bundle = state_inner
                            .prekey_bundles
                            .get(&target)
                            .map(|r| r.value().clone());
                        state_inner.send_to_fp(
                            &my_fp,
                            ClientOut::Message(WireMessage::PreKeyBundleResponse { target, bundle }),
                        );
                    }

                    WireMessage::E2eeDirectMessage {
                        target,
                        envelope,
                        ttl,
                        ..
                    } => {
                        let msg_id = state_inner.alloc_msg_id();
                        let out = WireMessage::E2eeDirectMessage {
                            id: msg_id,
                            sender: my_username.clone(),
                            target: target.clone(),
                            envelope,
                            timestamp: Utc::now(),
                            ttl,
                        };
                        state_inner
                            .e2ee_frames_routed
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        state_inner
                            .total_frames_routed
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if !state_inner.send_to_username(&target, out.clone()) {
                            // Store opaque E2EE ciphertext in offline mailbox
                            if state_inner.total_mailbox_count() < super::state::MAX_MAILBOX_TOTAL {
                                let mut box_entry = state_inner.mailbox.entry(target).or_default();
                                if box_entry.len() < super::state::MAX_MAILBOX_PER_USER {
                                    let exp = ttl.map(|s| Instant::now() + Duration::from_secs(s));
                                    box_entry.push(StoredMessage {
                                        msg: out,
                                        expires_at: exp,
                                    });
                                }
                            }
                        }
                    }

                    WireMessage::SenderKeyDistribute {
                        target,
                        channel,
                        envelope,
                        ..
                    } => {
                        let out = WireMessage::SenderKeyDistribute {
                            sender: my_username.clone(),
                            target: target.clone(),
                            channel,
                            envelope,
                        };
                        state_inner
                            .e2ee_frames_routed
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let _ = state_inner.send_to_username(&target, out);
                    }

                    WireMessage::E2eeChannelMessage {
                        channel,
                        msg,
                        reply_to,
                        ..
                    } => {
                        let msg_id = state_inner.alloc_msg_id();
                        state_inner
                            .e2ee_frames_routed
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        state_inner
                            .total_frames_routed
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let out = WireMessage::E2eeChannelMessage {
                            id: msg_id,
                            channel: channel.clone(),
                            msg,
                            reply_to,
                            timestamp: Utc::now(),
                        };
                        state_inner.send_to_channel(&channel, out, Some(&my_fp));
                    }

                    WireMessage::RingKeyPublish { ring_pk } => {
                        state_inner.ring_keys.insert(my_fp.clone(), ring_pk);
                        state_inner.broadcast_ring_roster(&my_group);
                    }

                    WireMessage::AnonRingMessage {
                        channel,
                        payload,
                        ring_keys,
                        signature,
                        ..
                    } => {
                        // Verify Ristretto255 SAG ring signature without learning WHICH member signed!
                        let ring_vecs: Vec<Vec<u8>> =
                            ring_keys.iter().map(|k| k.to_vec()).collect();
                        if isotope_crypto::ring_verify(&payload, &signature, &ring_vecs) {
                            let msg_id = state_inner.alloc_msg_id();
                            state_inner
                                .anon_frames_routed
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            state_inner
                                .total_frames_routed
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            state_inner.push_log(
                                "◈",
                                "ANON",
                                format!("Verified **Ristretto255 SAG** ring frame (`1/{}`) routed to `#{}`", ring_keys.len(), channel),
                            );
                            let out = WireMessage::AnonRingMessage {
                                id: msg_id,
                                channel: channel.clone(),
                                payload,
                                ring_keys,
                                signature,
                                timestamp: Utc::now(),
                            };
                            state_inner.send_to_channel(&channel, out, None);
                        }
                    }

                    WireMessage::ChannelSubscribe { channel } => {
                        let clean = channel.trim_start_matches('#').to_string();
                        if !clean.is_empty() {
                            state_inner.subscribe_channel(&clean, &my_fp);
                            state_inner.broadcast_ring_roster(&clean);
                            state_inner.broadcast_channel_members(&clean);
                            state_inner.push_log(
                                "●",
                                "CHAN",
                                format!("`@{}` subscribed to channel `#{}`", my_username, clean),
                            );
                        }
                    }

                    WireMessage::ChannelUnsubscribe { channel } => {
                        let clean = channel.trim_start_matches('#');
                        state_inner.unsubscribe_channel(clean, &my_fp);
                        state_inner.broadcast_ring_roster(clean);
                        state_inner.broadcast_channel_members(clean);
                        state_inner.push_log(
                            "○",
                            "CHAN",
                            format!("`@{}` left channel `#{}`", my_username, clean),
                        );
                    }

                    WireMessage::MessageEdit {
                        message_id,
                        channel,
                        new_content,
                        ..
                    } => {
                        let out = WireMessage::MessageEdit {
                            message_id,
                            channel: channel.clone(),
                            sender: my_username.clone(),
                            new_content,
                        };
                        if let Some(peer) = channel.strip_prefix('@') {
                            let _ = state_inner.send_to_username(peer, out);
                        } else {
                            state_inner.send_to_channel(&channel, out, Some(&my_fp));
                        }
                    }

                    WireMessage::MessageRetract {
                        message_id,
                        channel,
                        ..
                    } => {
                        let out = WireMessage::MessageRetract {
                            message_id,
                            channel: channel.clone(),
                            sender: my_username.clone(),
                        };
                        if let Some(peer) = channel.strip_prefix('@') {
                            let _ = state_inner.send_to_username(peer, out);
                        } else {
                            state_inner.send_to_channel(&channel, out, Some(&my_fp));
                        }
                    }

                    WireMessage::MessagePin {
                        message_id,
                        channel,
                        pinned,
                        ..
                    } => {
                        let out = WireMessage::MessagePin {
                            message_id,
                            channel: channel.clone(),
                            pinned_by: my_username.clone(),
                            pinned,
                        };
                        state_inner.send_to_channel(&channel, out, Some(&my_fp));
                    }

                    _ => {}
                }
            }
        } => {}

        _ = async {
            while let Some(out) = client_rx.recv().await {
                match out {
                    ClientOut::Message(msg) => {
                        if let Ok(data) = bincode::serialize(&msg) {
                            if let Ok(pkt) = IsotopePacket::new(&data) {
                                if let Ok(bytes) = pkt.to_bytes() {
                                    let enc = {
                                        let mut lock = match sess_write.lock() {
                                            Ok(l) => l,
                                            Err(_) => break,
                                        };
                                        lock.encrypt(&bytes)
                                    };
                                    if let Ok(enc_bytes) = enc {
                                        if write_packet_as_server(&mut writer, &enc_bytes).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ClientOut::RekeyFinish { ciphertext, shared_secret } => {
                        let msg = WireMessage::PQRekeyFinish { ciphertext };
                        if let Ok(data) = bincode::serialize(&msg) {
                            if let Ok(pkt) = IsotopePacket::new(&data) {
                                if let Ok(bytes) = pkt.to_bytes() {
                                    let enc = {
                                        let mut lock = match sess_write.lock() {
                                            Ok(l) => l,
                                            Err(_) => break,
                                        };
                                        let res = lock.encrypt(&bytes);
                                        if res.is_ok() {
                                            // Ratchet server TX key right after encrypting PQRekeyFinish
                                            lock.upgrade_pq_tx(&shared_secret, false);
                                        }
                                        res
                                    };
                                    if let Ok(enc_bytes) = enc {
                                        if write_packet_as_server(&mut writer, &enc_bytes).await.is_err() {
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ClientOut::Kick(msg) => {
                        if let Ok(data) = bincode::serialize(&msg) {
                            if let Ok(pkt) = IsotopePacket::new(&data) {
                                if let Ok(bytes) = pkt.to_bytes() {
                                    let enc = {
                                        let mut lock = match sess_write.lock() {
                                            Ok(l) => l,
                                            Err(_) => break,
                                        };
                                        lock.encrypt(&bytes)
                                    };
                                    if let Ok(enc_bytes) = enc {
                                        let _ = write_packet_as_server(&mut writer, &enc_bytes).await;
                                    }
                                }
                            }
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        break;
                    }
                }
            }
        } => {}
    }

    state.users.remove(&my_fp);
    let left_channels = state.unsubscribe_all(&my_fp);
    // Clean up any file offers owned by this disconnected client
    state
        .file_offers
        .retain(|_, (owner_fp, _)| owner_fp != &my_fp);
    state.push_log(
        "○",
        "LEFT",
        format!("`@{}` disconnected from `#{}`", my_username, my_group),
    );

    log_event(
        addr,
        "🔴",
        "LEFT",
        format!("Client {} disconnected", &my_fp[..my_fp.len().min(8)]),
    );
    state.broadcast_peer_list(&my_group);
    state.broadcast_channel_members(&my_group);
    for ch in left_channels {
        state.broadcast_channel_members(&ch);
        state.broadcast_ring_roster(&ch);
    }
    state.send_to_group(
        &my_group,
        WireMessage::System {
            content: format!("{} left #{}", my_username, my_group),
        },
        None,
    );
    bail!("Connection closed normally");
}

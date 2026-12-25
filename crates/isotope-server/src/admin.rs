use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::state::{save_disk_state, ClientOut, ServerState};
use isotope_protocol::WireMessage;

#[allow(clippy::too_many_arguments)]
pub async fn handle_admin_command(
    command: String,
    target: String,
    _my_username: &str,
    my_fp: &str,
    my_group: &str,
    addr: SocketAddr,
    state: &Arc<ServerState>,
    log_event: impl Fn(SocketAddr, &str, &str, String),
) {
    if !state.admins.contains_key(my_fp) {
        log_event(
            addr,
            "⚠️",
            "AUTH",
            format!(
                "Non-admin {} denied command '{}'",
                &my_fp[..my_fp.len().min(8)],
                command
            ),
        );
        state.send_to_fp(
            my_fp,
            ClientOut::Message(WireMessage::System {
                content: "Permission denied: your fingerprint is not an admin.".to_string(),
            }),
        );
        return;
    }

    let now = Instant::now();
    let mut allowed = true;
    if let Some(mut last) = state.admin_rate_limit.get_mut(my_fp) {
        if last.elapsed() < Duration::from_secs(2) {
            log_event(addr, "⚠️", "RATE", "Admin rate limit hit".into());
            allowed = false;
        } else {
            *last = now;
        }
    } else {
        state.admin_rate_limit.insert(my_fp.to_string(), now);
    }

    if !allowed {
        return;
    }

    log_event(
        addr,
        "⚡",
        "ADMIN",
        format!(
            "Admin {} executed '{}'",
            &my_fp[..my_fp.len().min(8)],
            command
        ),
    );

    // Resolve target session by username OR cryptographic fingerprint
    let resolved = state
        .users
        .iter()
        .find(|u| u.value().username == target || u.key().as_str() == target)
        .map(|u| {
            (
                u.key().clone(),
                u.value().username.clone(),
                u.value().group.clone(),
            )
        });

    match command.as_str() {
        "kick" => {
            if let Some((target_fp, target_name, target_group)) = resolved {
                state.send_to_group(
                    &target_group,
                    WireMessage::System {
                        content: format!("{} was kicked by admin.", target_name),
                    },
                    None,
                );
                state.send_to_fp(
                    &target_fp,
                    ClientOut::Kick(WireMessage::AdminCommand {
                        command: "kick".to_string(),
                        target: target_name,
                    }),
                );
            } else {
                state.send_to_fp(
                    my_fp,
                    ClientOut::Message(WireMessage::System {
                        content: format!("User '{}' not found online.", target),
                    }),
                );
            }
        }
        "ban" => {
            if let Some((target_fp, target_name, target_group)) = resolved {
                // Ban by cryptographic fingerprint so renaming --username cannot bypass it
                state.blacklist.insert(
                    target_fp.clone(),
                    format!("Banned by Admin ({})", target_name),
                );
                save_disk_state(state).await;

                state.send_to_group(
                    &target_group,
                    WireMessage::System {
                        content: format!(
                            "{} was BANNED by admin (fingerprint locked).",
                            target_name
                        ),
                    },
                    None,
                );
                state.send_to_fp(
                    &target_fp,
                    ClientOut::Kick(WireMessage::AdminCommand {
                        command: "kick".to_string(),
                        target: target_name,
                    }),
                );
            } else {
                // Allow banning a known fingerprint directly even when offline
                state
                    .blacklist
                    .insert(target.clone(), "Banned by Admin".to_string());
                save_disk_state(state).await;
                state.send_to_group(
                    my_group,
                    WireMessage::System {
                        content: format!("Fingerprint/target '{}' added to ban list.", target),
                    },
                    None,
                );
            }
        }
        _ => {
            state.send_to_fp(
                my_fp,
                ClientOut::Message(WireMessage::System {
                    content: format!("Unknown admin command: {}", command),
                }),
            );
        }
    }
}

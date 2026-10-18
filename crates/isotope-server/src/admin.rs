use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::state::{ClientOut, ServerState, save_disk_state};
use isotope_protocol::WireMessage;

#[allow(clippy::too_many_arguments)]
pub async fn handle_admin_command(
    command: String,
    target: String,
    my_username: &str,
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
            format!("{} tried admin command '{}' but is not admin", my_username, command),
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


//! # isotope-net
//!
//! Hardened Tor SOCKS5 client, multi-hop proxy chains, HTTP mimicry framing,
//! packet transport, and multi-hop onion packet routing for ISOTOPE v0.1.0.

pub mod address;
pub mod control_port;
pub mod error;
pub mod http;
pub mod onion;
pub mod padding;
pub mod socks5;
pub mod transport;

pub use address::{parse_onion_address, parse_proxy_chain, parse_target_address};
pub use control_port::{ControlAuth, ProvisionedOnion, TorControlClient};
pub use error::NetworkError;
pub use http::{read_http_message, write_http_request, write_http_response, MAX_HTTP_BODY_SIZE};
pub use onion::{build_onion_packet, peel_onion_layer};
pub use padding::{pad_to_bucket, sample_cover_delay, unpad_bucket, PAD_BUCKETS};
pub use socks5::{connect_multi_hop, connect_socks5};
pub use transport::{read_packet, write_packet_as_client, write_packet_as_server};

//! # isotope-protocol
//!
//! Wire protocol framing, serialization, and HTTP mimicry envelopes for ISOTOPE v0.1.0.

pub mod error;
pub mod protocol;

pub use error::ProtocolError;
pub use protocol::*;

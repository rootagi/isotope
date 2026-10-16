//! Traffic-analysis resistance: fixed-bucket payload padding & Poisson cover-traffic pacing.

use rand::rngs::OsRng;
use rand::{Rng, RngCore};
use tokio::time::Duration;

/// Fixed bucket boundaries (bytes) so wire envelopes hide exact plaintext message lengths.
pub const PAD_BUCKETS: [usize; 3] = [512, 2048, 3968];


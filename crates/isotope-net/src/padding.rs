//! Traffic-analysis resistance: fixed-bucket payload padding & Poisson cover-traffic pacing.

use rand::rngs::OsRng;
use rand::{Rng, RngCore};
use tokio::time::Duration;


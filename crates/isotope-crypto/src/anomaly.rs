use chrono::Timelike;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const RAPID_COMMAND_WINDOW: Duration = Duration::from_secs(60);
const RAPID_COMMAND_THRESHOLD: usize = 30;


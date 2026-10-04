use chrono::Timelike;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const RAPID_COMMAND_WINDOW: Duration = Duration::from_secs(60);
const RAPID_COMMAND_THRESHOLD: usize = 30;

#[derive(Default, Serialize, Deserialize)]
pub struct BehaviorProfile {
    avg_messages_per_session: f64,
    avg_session_duration_secs: u64,
    active_hours: [u32; 24],
    sessions_counted: u32,
    #[serde(skip)]
    current_session_messages: u32,
    #[serde(skip)]
    current_session_start: Option<Instant>,
    #[serde(skip)]
    recent_commands: VecDeque<Instant>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AnomalyType {
    HighMessageVolume { current: u32, expected: f64 },
    UnusualActiveHour { hour: u8 },
    ExtendedSession { duration_secs: u64, expected: u64 },
    RapidCommands { commands_per_min: u32 },
}


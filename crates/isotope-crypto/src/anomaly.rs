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

impl std::fmt::Display for AnomalyType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AnomalyType::HighMessageVolume { current, expected } => {
                write!(f, "High volume ({} msgs vs avg {:.1})", current, expected)
            }
            AnomalyType::UnusualActiveHour { hour } => {
                write!(f, "Unusual active hour ({:02}:00)", hour)
            }
            AnomalyType::ExtendedSession { duration_secs, expected } => {
                write!(f, "Extended session ({}s vs avg {}s)", duration_secs, expected)
            }
            AnomalyType::RapidCommands { commands_per_min } => {
                write!(f, "Rapid command burst ({}/min)", commands_per_min)
            }
        }
    }
}


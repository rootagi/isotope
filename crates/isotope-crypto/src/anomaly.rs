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
            AnomalyType::ExtendedSession {
                duration_secs,
                expected,
            } => {
                write!(
                    f,
                    "Extended session ({}s vs avg {}s)",
                    duration_secs, expected
                )
            }
            AnomalyType::RapidCommands { commands_per_min } => {
                write!(f, "Rapid command burst ({}/min)", commands_per_min)
            }
        }
    }
}

impl BehaviorProfile {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_session(&mut self) {
        self.current_session_messages = 0;
        self.current_session_start = Some(Instant::now());
        self.recent_commands.clear();

        let hour = chrono::Local::now().hour() as usize;
        if hour < 24 {
            self.active_hours[hour] += 1;
        }
    }

    pub fn record_message(&mut self) {
        self.current_session_messages = self.current_session_messages.saturating_add(1);
    }

    pub fn record_command(&mut self) {
        let now = Instant::now();
        self.recent_commands.push_back(now);
        while let Some(&front) = self.recent_commands.front() {
            if now.duration_since(front) > RAPID_COMMAND_WINDOW {
                self.recent_commands.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn current_commands_per_min(&mut self) -> u32 {
        let now = Instant::now();
        while let Some(&front) = self.recent_commands.front() {
            if now.duration_since(front) > RAPID_COMMAND_WINDOW {
                self.recent_commands.pop_front();
            } else {
                break;
            }
        }
        self.recent_commands.len() as u32
    }

    pub fn end_session(&mut self) {
        if self.sessions_counted > 0 {
            let total_messages = self.avg_messages_per_session * self.sessions_counted as f64;
            self.avg_messages_per_session = (total_messages + self.current_session_messages as f64)
                / (self.sessions_counted + 1) as f64;

            if let Some(start) = self.current_session_start {
                let duration = start.elapsed().as_secs();
                let total_duration = self.avg_session_duration_secs * self.sessions_counted as u64;
                self.avg_session_duration_secs =
                    (total_duration + duration) / (self.sessions_counted + 1) as u64;
            }
        } else {
            self.avg_messages_per_session = self.current_session_messages as f64;
            if let Some(start) = self.current_session_start {
                self.avg_session_duration_secs = start.elapsed().as_secs();
            }
        }
        self.sessions_counted += 1;
    }

    pub fn check_anomalies(&self) -> Vec<AnomalyType> {
        let mut anomalies = Vec::new();

        // In-session rapid command detection (works even on session 1)
        let now = Instant::now();
        let recent_count = self
            .recent_commands
            .iter()
            .filter(|t| now.duration_since(**t) <= RAPID_COMMAND_WINDOW)
            .count();
        if recent_count >= RAPID_COMMAND_THRESHOLD {
            anomalies.push(AnomalyType::RapidCommands {
                commands_per_min: recent_count as u32,
            });
        }

        if self.sessions_counted >= 5 {
            let expected = (self.avg_messages_per_session * 3.0).max(25.0);
            if self.current_session_messages as f64 > expected {
                anomalies.push(AnomalyType::HighMessageVolume {
                    current: self.current_session_messages,
                    expected: self.avg_messages_per_session,
                });
            }
        }

        let current_hour = chrono::Local::now().hour() as usize;
        if current_hour < 24 && self.sessions_counted >= 10 {
            let hour_activity = self.active_hours[current_hour];
            let avg_activity: u32 = self.active_hours.iter().sum::<u32>() / 24;
            if hour_activity == 0 && avg_activity > 2 {
                anomalies.push(AnomalyType::UnusualActiveHour {
                    hour: current_hour as u8,
                });
            }
        }

        if let Some(start) = self.current_session_start {
            let duration = start.elapsed().as_secs();
            if self.sessions_counted >= 5
                && self.avg_session_duration_secs > 0
                && duration > self.avg_session_duration_secs * 3
            {
                anomalies.push(AnomalyType::ExtendedSession {
                    duration_secs: duration,
                    expected: self.avg_session_duration_secs,
                });
            }
        }

        anomalies
    }
}

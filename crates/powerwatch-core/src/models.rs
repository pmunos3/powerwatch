//! Shared telemetry / event models.

use serde::{Deserialize, Serialize};

/// High-level power state derived from raw telemetry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerState {
    Online,
    OnBattery,
    Fault,
    Unknown,
}

impl std::fmt::Display for PowerState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PowerState::Online => write!(f, "Online"),
            PowerState::OnBattery => write!(f, "On Battery"),
            PowerState::Fault => write!(f, "Fault"),
            PowerState::Unknown => write!(f, "Unknown"),
        }
    }
}

/// One polling cycle of UPS telemetry, normalized across drivers.
///
/// `Option` fields mean "the driver could not read this value this cycle";
/// booleans come from explicit status bits.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Telemetry {
    pub timestamp_utc: String,
    pub driver: String,

    // Status bits (HID Power Device PresentStatus)
    pub ac_present: bool,
    pub discharging: bool,
    pub charging: bool,
    pub fully_charged: bool,
    pub below_capacity_limit: bool,
    pub shutdown_imminent: bool,
    pub internal_failure: bool,
    pub need_replacement: bool,
    pub overload: Option<bool>,
    pub over_temperature: Option<bool>,

    // Analog values
    pub battery_charge_percent: Option<u8>,
    pub battery_voltage: Option<f32>,
    pub runtime_to_empty_minutes: Option<u16>,
    pub input_voltage: Option<f32>,
    pub input_frequency_hz: Option<f32>,
    pub output_voltage: Option<f32>,
    pub output_frequency_hz: Option<f32>,
    pub load_percent: Option<u8>,
}

impl Telemetry {
    /// Derive the high-level power state.
    pub fn classify(&self) -> PowerState {
        if self.internal_failure || self.need_replacement {
            PowerState::Fault
        } else if self.ac_present && !self.discharging {
            PowerState::Online
        } else if !self.ac_present || self.discharging {
            PowerState::OnBattery
        } else {
            PowerState::Unknown
        }
    }

    /// Human-readable one-line status summary.
    pub fn status_line(&self) -> String {
        let mut parts = vec![self.classify().to_string()];
        if let Some(c) = self.battery_charge_percent {
            parts.push(format!("battery {c}%"));
        }
        if let Some(l) = self.load_percent {
            parts.push(format!("load {l}%"));
        }
        if let Some(v) = self.input_voltage {
            parts.push(format!("in {v:.1}V"));
        }
        if let Some(v) = self.output_voltage {
            parts.push(format!("out {v:.1}V"));
        }
        if let Some(m) = self.runtime_to_empty_minutes {
            parts.push(format!("runtime {m}m"));
        }
        parts.join(" · ")
    }
}

/// Alert event kinds produced by the state machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    AcLost,
    AcRestored,
    LowBattery,
    CriticalBattery,
    FaultRaised,
    FaultCleared,
    Test,
}

impl EventKind {
    pub fn title(&self) -> &'static str {
        match self {
            EventKind::AcLost => "AC power lost",
            EventKind::AcRestored => "AC power restored",
            EventKind::LowBattery => "UPS battery low",
            EventKind::CriticalBattery => "UPS battery critical",
            EventKind::FaultRaised => "UPS fault",
            EventKind::FaultCleared => "UPS fault cleared",
            EventKind::Test => "PowerWatch test alert",
        }
    }

    /// Severity used for alert priority mapping and log level.
    pub fn severity(&self) -> Severity {
        match self {
            EventKind::AcLost | EventKind::CriticalBattery | EventKind::FaultRaised => {
                Severity::Critical
            }
            EventKind::LowBattery => Severity::Warning,
            EventKind::AcRestored | EventKind::FaultCleared | EventKind::Test => Severity::Info,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Critical,
}

impl std::fmt::Display for Severity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Severity::Info => write!(f, "info"),
            Severity::Warning => write!(f, "warning"),
            Severity::Critical => write!(f, "critical"),
        }
    }
}

/// A dispatched (or dispatchable) power event.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PowerEvent {
    pub kind: EventKind,
    pub timestamp_utc: String,
    pub title: String,
    pub message: String,
    pub telemetry: Option<Telemetry>,
}

impl PowerEvent {
    pub fn new(kind: EventKind, message: impl Into<String>, telemetry: Option<Telemetry>) -> Self {
        Self {
            kind,
            timestamp_utc: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            title: kind.title().to_string(),
            message: message.into(),
            telemetry,
        }
    }
}

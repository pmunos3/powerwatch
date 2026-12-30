//! Power-state machine: turns a stream of [`Telemetry`] samples into
//! deduplicated [`PowerEvent`]s with cooldown suppression.
//!
//! Pure logic, no I/O — fully unit-testable.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::models::{EventKind, PowerEvent, PowerState, Telemetry};

pub struct StateMachine {
    cooldown: Duration,
    last_state: PowerState,
    last_fault: bool,
    /// kind -> last fired instant
    last_fired: HashMap<EventKind, Instant>,
    /// Latched low-battery flag (fires once per discharge cycle).
    low_fired: bool,
    critical_fired: bool,
}

impl StateMachine {
    pub fn new(cooldown: Duration) -> Self {
        Self {
            cooldown,
            last_state: PowerState::Unknown,
            last_fault: false,
            last_fired: HashMap::new(),
            low_fired: false,
            critical_fired: false,
        }
    }

    /// Feed one telemetry sample; returns zero or more events to dispatch.
    pub fn update(&mut self, t: &Telemetry) -> Vec<PowerEvent> {
        let mut out = Vec::new();
        let state = t.classify();

        // --- AC power transitions ---
        match (self.last_state, state) {
            (_, PowerState::OnBattery) if self.last_state != PowerState::OnBattery => {
                out.extend(self.maybe_emit(
                    EventKind::AcLost,
                    format!(
                        "AC power lost — UPS now on battery{}",
                        t.battery_charge_percent
                            .map(|c| format!(" ({c}%)"))
                            .unwrap_or_default()
                    ),
                    t,
                ));
            }
            (PowerState::OnBattery, PowerState::Online) => {
                out.extend(self.maybe_emit(
                    EventKind::AcRestored,
                    "AC power restored — UPS back online, charging".to_string(),
                    t,
                ));
                self.low_fired = false;
                self.critical_fired = false;
            }
            _ => {}
        }

        // --- Fault transitions ---
        let fault = state == PowerState::Fault;
        if fault && !self.last_fault {
            out.extend(self.maybe_emit(
                EventKind::FaultRaised,
                "UPS reports internal fault or battery-replacement needed".to_string(),
                t,
            ));
        } else if !fault && self.last_fault {
            out.extend(self.maybe_emit(
                EventKind::FaultCleared,
                "UPS fault condition cleared".to_string(),
                t,
            ));
        }
        self.last_fault = fault;

        // --- Battery thresholds (only meaningful while discharging) ---
        if state == PowerState::OnBattery {
            if let Some(charge) = t.battery_charge_percent {
                if charge <= 15 && !self.critical_fired {
                    self.critical_fired = true;
                    self.low_fired = true;
                    out.extend(self.maybe_emit(
                        EventKind::CriticalBattery,
                        format!("CRITICAL: battery at {charge}% — shut down soon"),
                        t,
                    ));
                } else if charge <= 30 && !self.low_fired {
                    self.low_fired = true;
                    out.extend(self.maybe_emit(
                        EventKind::LowBattery,
                        format!("battery low: {charge}%"),
                        t,
                    ));
                }
            }
        }

        self.last_state = state;
        out
    }

    /// Cooldown-gated event construction. Returns None when suppressed.
    fn maybe_emit(
        &mut self,
        kind: EventKind,
        message: String,
        t: &Telemetry,
    ) -> Option<PowerEvent> {
        if let Some(last) = self.last_fired.get(&kind) {
            if last.elapsed() < self.cooldown {
                log::debug!("suppressing {kind:?} (cooldown)");
                return None;
            }
        }
        self.last_fired.insert(kind, Instant::now());
        Some(PowerEvent::new(kind, message, Some(t.clone())))
    }

    /// Inject a test event bypassing cooldown bookkeeping for other kinds.
    pub fn test_event(&mut self, message: impl Into<String>) -> PowerEvent {
        PowerEvent::new(EventKind::Test, message, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(ac: bool, discharging: bool, charge: Option<u8>, fault: bool) -> Telemetry {
        Telemetry {
            timestamp_utc: "2026-12-30T00:00:00Z".into(),
            driver: "test".into(),
            ac_present: ac,
            discharging,
            charging: !ac && !discharging,
            fully_charged: false,
            below_capacity_limit: false,
            shutdown_imminent: false,
            internal_failure: fault,
            need_replacement: false,
            overload: None,
            over_temperature: None,
            battery_charge_percent: charge,
            battery_voltage: None,
            runtime_to_empty_minutes: None,
            input_voltage: None,
            input_frequency_hz: None,
            output_voltage: None,
            output_frequency_hz: None,
            load_percent: None,
        }
    }

    #[test]
    fn ac_lost_and_restored() {
        let mut sm = StateMachine::new(Duration::ZERO);
        sm.update(&sample(true, false, Some(100), false));
        let evs = sm.update(&sample(false, true, Some(99), false));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, EventKind::AcLost);
        let evs = sm.update(&sample(true, false, Some(100), false));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, EventKind::AcRestored);
    }

    #[test]
    fn steady_online_emits_nothing() {
        let mut sm = StateMachine::new(Duration::ZERO);
        for _ in 0..10 {
            assert!(sm.update(&sample(true, false, Some(100), false)).is_empty());
        }
    }

    #[test]
    fn low_battery_fires_once_per_cycle() {
        let mut sm = StateMachine::new(Duration::ZERO);
        sm.update(&sample(false, true, Some(31), false)); // AcLost
        let evs: Vec<_> = sm
            .update(&sample(false, true, Some(29), false))
            .into_iter()
            .filter(|e| e.kind == EventKind::LowBattery)
            .collect();
        assert_eq!(evs.len(), 1);
        // repeated low samples do not re-fire
        for _ in 0..5 {
            let evs: Vec<_> = sm
                .update(&sample(false, true, Some(28), false))
                .into_iter()
                .filter(|e| e.kind == EventKind::LowBattery)
                .collect();
            assert!(evs.is_empty());
        }
        // restore resets the latch
        sm.update(&sample(true, false, Some(100), false));
        let evs: Vec<_> = sm
            .update(&sample(false, true, Some(29), false))
            .into_iter()
            .filter(|e| e.kind == EventKind::LowBattery)
            .collect();
        assert_eq!(evs.len(), 1);
    }

    #[test]
    fn critical_skips_low() {
        let mut sm = StateMachine::new(Duration::ZERO);
        let kinds: Vec<_> = sm
            .update(&sample(false, true, Some(10), false))
            .into_iter()
            .map(|e| e.kind)
            .collect();
        assert!(kinds.contains(&EventKind::CriticalBattery));
        assert!(!kinds.contains(&EventKind::LowBattery));
    }

    #[test]
    fn fault_raise_and_clear() {
        let mut sm = StateMachine::new(Duration::ZERO);
        let evs = sm.update(&sample(true, false, Some(100), true));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, EventKind::FaultRaised);
        let evs = sm.update(&sample(true, false, Some(100), false));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].kind, EventKind::FaultCleared);
    }

    #[test]
    fn cooldown_suppresses_rapid_repeats() {
        let mut sm = StateMachine::new(Duration::from_secs(3600));
        sm.update(&sample(true, false, Some(100), false));
        let evs = sm.update(&sample(false, true, Some(99), false));
        assert_eq!(evs.len(), 1);
        // restore + re-loss within cooldown: AcRestored fires (different kind),
        // but a second AcLost is suppressed.
        sm.update(&sample(true, false, Some(100), false));
        let evs = sm.update(&sample(false, true, Some(99), false));
        assert!(evs.is_empty(), "AcLost should be cooldown-suppressed");
    }
}

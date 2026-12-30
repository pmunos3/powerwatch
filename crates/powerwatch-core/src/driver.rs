//! The modular UPS driver trait (Phase 2 extensibility point).
//!
//! Implementations live in `drivers/<name>` crates and are registered by
//! the daemon at build time (cfg-gated per platform). The trait is
//! intentionally transport-agnostic: a driver owns its device handle and
//! returns normalized [`Telemetry`] each poll.

use crate::error::Result;
use crate::models::Telemetry;

pub trait UpsDriver: Send {
    /// Human-readable driver name (e.g. "vertiv-psa").
    fn name(&self) -> &'static str;

    /// One polling cycle: read all reports and return normalized telemetry.
    ///
    /// Implementations should be cheap and non-blocking-ish; the daemon
    /// calls this on a fixed interval and treats errors as retryable
    /// (device may be unplugged mid-session).
    fn read_telemetry(&mut self) -> Result<Telemetry>;
}

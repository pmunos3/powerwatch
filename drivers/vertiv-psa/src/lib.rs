//! Vertiv Liebert PSA / PSA6 USB HID driver (USB `10af:0002`).
//!
//! Protocol facts (verified against the NUT `usbhid-ups` 2.8.5 debug oracle
//! on b550 and live device reads, 2026-12-30 — see vault `01-Protocol-Logs.md`):
//!
//! * The device exposes two HID interfaces; telemetry is **polled via HID
//!   class control transfers (GET_REPORT)** against interface 0. This unit
//!   does NOT stream spontaneously: the NUT oracle log shows
//!   `nut_libusb_get_interrupt: Input/Output Error` and NUT itself advises
//!   the `pollonly` flag for this VID:PID — the control-poll model below is
//!   the proven one (`nut_libusb_get_report: Success` in the same log).
//! * NUT's `usb_hid_rep_index=1` hint for this VID:PID is the **wIndex of
//!   GET_REPORT control transfers** (probe-verified 2026-12-30: wIndex=0
//!   returns an empty data stage for every report; wIndex=1 returns it).
//!   The report-type byte is ignored by this unit's firmware, but the
//!   correct HID-spec constants are kept for other devices.
//! * Scaling conventions (probe-verified against live raw bytes,
//!   2026-12-30): voltage reports are 0.1 V units (raw 1218 → 121.8 V),
//!   frequency reports are 0.1 Hz units (raw 598 → 59.8 Hz), charge/load
//!   are plain percent. NUT's oracle log shows frequency as 5970 — that is
//!   NUT's own post-mapping scaling (its display scaling is known-suspect,
//!   nut#2271); we derive everything from raw device bytes instead.
//!
//! Report map (payload = bytes after the report-ID byte):
//!
//! | ID    | Payload | Meaning                                        |
//! |-------|---------|------------------------------------------------|
//! | 0x32  | 3 B     | PowerSummary PresentStatus bits                |
//! | 0x34  | 1 B     | RemainingCapacity (percent)                    |
//! | 0x35  | 2 B     | RunTimeToEmpty (minutes; 0xFFFF = unknown)     |
//! | 0x18  | 2 B     | Input.Voltage (0.1 V)                          |
//! | 0x19  | 2 B     | Input.Frequency (0.1 Hz)                       |
//! | 0x1b  | 2 B     | Output.Voltage (0.1 V)                         |
//! | 0x1c  | 2 B     | Output.Frequency (0.1 Hz)                      |
//! | 0x1e  | 1 B     | Outlet.PercentLoad (percent)                   |
//! | 0x20  | 2 B     | Battery.Voltage (0.1 V)                        |
//! | 0x22  | 2 B     | PowerConverter PresentStatus bits              |
//!
//! Status bit offsets (NUT bit-offset numbering, LSB-first per byte):
//! 0x32: 7 InternalFailure, 9 ShutdownImminent, 16 ACPresent,
//!       18 BelowRemainingCapacityLimit, 19 FullyCharged, 20 Charging,
//!       21 Discharging, 22 FullyDischarged, 23 NeedReplacement.
//! 0x22: 0 VoltageOutOfRange, 1 Buck, 2 Boost, 4 Overload, 5 Used,
//!       6 OverTemperature, 7 InternalFailure, 14 AwaitingPower.

use std::time::Duration;

use chrono::Utc;
use rusb::{DeviceHandle, GlobalContext};

use powerwatch_core::driver::UpsDriver;
use powerwatch_core::error::{Error, Result};
use powerwatch_core::models::Telemetry;

const REPORT_STATUS: u8 = 0x32;
const REPORT_REMAINING_CAP: u8 = 0x34;
const REPORT_RUNTIME: u8 = 0x35;
const REPORT_IN_VOLTAGE: u8 = 0x18;
const REPORT_IN_FREQ: u8 = 0x19;
const REPORT_OUT_VOLTAGE: u8 = 0x1b;
const REPORT_OUT_FREQ: u8 = 0x1c;
const REPORT_LOAD: u8 = 0x1e;
const REPORT_BATT_VOLTAGE: u8 = 0x20;
const REPORT_CONV_STATUS: u8 = 0x22;

/// HID report-type byte for the GET_REPORT wValue high byte (HID spec:
/// 1 = Input, 2 = Output, 3 = Feature).
const RTYPE_INPUT: u16 = 0x01;
const RTYPE_FEATURE: u16 = 0x03;

const XFER_TIMEOUT: Duration = Duration::from_millis(300);

/// wIndex for GET_REPORT control transfers on this unit (NUT's
/// `usb_hid_rep_index=1` hint — probe-verified, see get_report docs).
const REPORT_INDEX: u16 = 1;

pub struct VertivPsa {
    handle: DeviceHandle<GlobalContext>,
    // Kept for future reconnection logic (driver currently opens once).
    #[allow(dead_code)]
    interface: u8,
    #[allow(dead_code)]
    vid: u16,
    #[allow(dead_code)]
    pid: u16,
}

impl VertivPsa {
    /// Find and claim the UPS by VID:PID.
    pub fn open(vid: u16, pid: u16) -> Result<Self> {
        let handle = rusb::open_device_with_vid_pid(vid, pid).ok_or(Error::NotDetected)?;

        // Some stacks leave the device unconfigured; pick its first config.
        if handle.active_configuration().unwrap_or(0) == 0 {
            let dev = handle.device();
            if let Ok(desc) = dev.device_descriptor() {
                for i in 0..desc.num_configurations() {
                    if let Ok(cfg) = dev.config_descriptor(i) {
                        let _ = handle.set_active_configuration(cfg.number());
                        break;
                    }
                }
            }
        }

        // Locate the first HID (class 0x03) interface.
        let config = handle
            .device()
            .active_config_descriptor()
            .map_err(|e| Error::usb(format!("config descriptor: {e}")))?;
        let interface = config
            .interfaces()
            .find(|i| i.descriptors().any(|d| d.class_code() == 0x03))
            .map(|i| i.number())
            .ok_or_else(|| Error::usb("device has no HID interface"))?;

        // Detach the kernel HID driver if it owns our interface, then claim.
        if handle.kernel_driver_active(interface).unwrap_or(false) {
            handle
                .detach_kernel_driver(interface)
                .map_err(|e| Error::usb(format!("detach kernel driver: {e}")))?;
        }
        handle
            .claim_interface(interface)
            .map_err(|e| Error::usb(format!("claim interface {interface}: {e}")))?;

        log::info!("opened Vertiv Liebert PSA ({vid:04x}:{pid:04x}) on HID interface {interface}");
        Ok(Self {
            handle,
            interface,
            vid,
            pid,
        })
    }

    /// GET_REPORT with retry across report-type bytes (input, then feature).
    /// `buf` must be payload_len + 1; buf[0] receives the report ID.
    ///
    /// NOTE: wIndex must be 1 (NUT's `usb_hid_rep_index=1` hint for this
    /// VID:PID). Live-probed 2026-12-30: wIndex=0 yields an empty data
    /// stage (Ok(0)) for every report; wIndex=1 returns the report
    /// regardless of the report-type byte (device ignores it).
    fn get_report(&mut self, report_id: u8, buf: &mut [u8]) -> Result<()> {
        let mut last_err = String::new();
        for rtype in [RTYPE_INPUT, RTYPE_FEATURE] {
            let value = (rtype << 8) | report_id as u16;
            match self.handle.read_control(
                0xa1, // bmRequestType: IN | Class | Interface
                0x01, // GET_REPORT
                value,
                REPORT_INDEX,
                buf,
                XFER_TIMEOUT,
            ) {
                Ok(n) if n >= buf.len() => return Ok(()),
                Ok(n) => {
                    last_err = format!("short read: got {n}, want {}", buf.len());
                }
                Err(e) => {
                    last_err = format!("{e} (rtype {rtype:#04x})");
                }
            }
        }
        Err(Error::Hid {
            report_id,
            message: last_err,
        })
    }

    fn read_u8(&mut self, report_id: u8) -> Option<u8> {
        let mut buf = [0u8; 2];
        self.get_report(report_id, &mut buf).ok()?;
        Some(buf[1])
    }

    fn read_u16_le(&mut self, report_id: u8) -> Option<u16> {
        let mut buf = [0u8; 3];
        self.get_report(report_id, &mut buf).ok()?;
        Some(u16::from_le_bytes([buf[1], buf[2]]))
    }

    fn read_bits(&mut self, report_id: u8, payload_len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; payload_len + 1];
        self.get_report(report_id, &mut buf)?;
        buf.remove(0); // drop report-ID echo
        Ok(buf)
    }
}

/// Extract bit `offset` (NUT numbering: byte = offset/8, bit = offset%8).
fn bit(payload: &[u8], offset: usize) -> bool {
    payload
        .get(offset / 8)
        .is_some_and(|b| (b >> (offset % 8)) & 1 == 1)
}

impl UpsDriver for VertivPsa {
    fn name(&self) -> &'static str {
        "vertiv-psa"
    }

    fn read_telemetry(&mut self) -> Result<Telemetry> {
        // Status report is mandatory: without it the cycle is meaningless.
        let status = self.read_bits(REPORT_STATUS, 3)?;

        let mut t = Telemetry {
            timestamp_utc: Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            driver: self.name().to_string(),
            ac_present: bit(&status, 16),
            discharging: bit(&status, 21),
            charging: bit(&status, 20),
            fully_charged: bit(&status, 19),
            below_capacity_limit: bit(&status, 18),
            shutdown_imminent: bit(&status, 9),
            internal_failure: bit(&status, 7),
            need_replacement: bit(&status, 23),
            overload: None,
            over_temperature: None,
            battery_charge_percent: None,
            battery_voltage: None,
            runtime_to_empty_minutes: None,
            input_voltage: None,
            input_frequency_hz: None,
            output_voltage: None,
            output_frequency_hz: None,
            load_percent: None,
        };

        // Optional analog values: warn-and-continue on individual failure.
        if let Some(c) = self.read_u8(REPORT_REMAINING_CAP) {
            t.battery_charge_percent = Some(c);
        } else {
            log::warn!("report 0x34 (RemainingCapacity) unreadable");
        }
        if let Some(m) = self.read_u16_le(REPORT_RUNTIME) {
            if m != 0xFFFF {
                t.runtime_to_empty_minutes = Some(m);
            }
        }
        if let Some(v) = self.read_u16_le(REPORT_IN_VOLTAGE) {
            t.input_voltage = Some(v as f32 / 10.0);
        }
        if let Some(f) = self.read_u16_le(REPORT_IN_FREQ) {
            t.input_frequency_hz = Some(f as f32 / 10.0);
        }
        if let Some(v) = self.read_u16_le(REPORT_OUT_VOLTAGE) {
            t.output_voltage = Some(v as f32 / 10.0);
        }
        if let Some(f) = self.read_u16_le(REPORT_OUT_FREQ) {
            t.output_frequency_hz = Some(f as f32 / 10.0);
        }
        if let Some(l) = self.read_u8(REPORT_LOAD) {
            t.load_percent = Some(l);
        }
        if let Some(v) = self.read_u16_le(REPORT_BATT_VOLTAGE) {
            t.battery_voltage = Some(v as f32 / 10.0);
        }
        if let Ok(conv) = self.read_bits(REPORT_CONV_STATUS, 2) {
            t.overload = Some(bit(&conv, 4));
            t.over_temperature = Some(bit(&conv, 6));
            if bit(&conv, 7) {
                t.internal_failure = true;
            }
        }

        Ok(t)
    }
}

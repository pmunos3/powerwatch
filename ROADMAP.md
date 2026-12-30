# PowerWatch Roadmap

Milestones M0–M7. Status as of v0.1.0 (2026-12-30).

## M0 — Discovery & protocol oracle ✅

- Enumerate the Vertiv Liebert PSA6 (`10af:0002`) on USB; confirm HID Power
  Device class, hidraw nodes, by-id symlinks.
- Run NUT `usbhid-ups` 2.8.5 as a protocol oracle; extract the report-ID →
  variable map and scaling hints (nut#2271 caveats documented).
- Decide backend: rusb (libusb) over hidapi; egui/eframe for the GUI.

## M1 — Device access ✅

- udev rules for user-space USB access (uaccess + optional ACL rule).
- HID report descriptor mapping validated against the oracle log.

## M2 — Core workspace ✅

- `powerwatch-core`: models, config (TOML), state machine with latched
  battery thresholds + cooldown dedupe, alert dispatch (ntfy / SMTP /
  webhook), length-prefixed JSON IPC.
- `vertiv-psa` driver: GET_REPORT-based telemetry reads with per-report
  warn-and-continue.
- `powerwatchd`, `powerwatch` CLI, `powerwatch-gui` stub.
- Unit tests for state machine, config, IPC framing.

## M3 — First release ✅ (this tag)

- Apache-2.0, README, CONTRIBUTING, CI (build+test matrix), first GitHub
  release with Linux binaries.

## M4 — Field validation (next)

- Live AC-loss test on the PSA6: verify OnBattery transition, LowBattery /
  CriticalBattery events, restore event, and alert delivery end-to-end.
- Validate voltage/frequency scaling against a multimeter (0.1 V / 0.01 Hz
  assumptions are oracle-derived, not yet meter-confirmed).
- Decide interrupt-IN endpoint reads as a fallback if control GET_REPORT
  stalls on any unit.

## M5 — Packaging & services

- systemd system unit (reviewed install), user-service fallback.
- Debian package + Windows installer scaffolding.
- GUI polish: tray icon, history sparkline, event log view.

## M6 — More drivers

- APC Back-UPS series (HID + serial), CyberPower, Eaton USB HID.
- Tripp Lite (HID), and a NUT bridge driver (talk to upsds via NUT's
  upscli protocol) for everything NUT already supports.
- Driver auto-detection by VID:PID with explicit override.

## M7 — Alerting depth

- Twilio SMS sink.
- Alert routing rules (severity → channel matrix), quiet hours.
- Event history persistence (SQLite) + GUI timeline.
- Home Assistant / MQTT discovery hooks.

## Non-goals (for now)

- SNMP / network UPS cards.
- Cloud dependency — everything runs locally; ntfy/SMTP/webhooks are
  opt-in egress.
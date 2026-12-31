# PowerWatch

Cross-platform UPS monitoring and alerting, written in Rust.

PowerWatch watches a connected UPS over USB HID, tracks power state
(on-line / on-battery / fault), and fires deduplicated, throttled alerts
through the channels you configure — so a power event reaches your phone
before the battery does.

![PowerWatch GUI status panel](assets/powerwatch-gui.png)

*`powerwatch-gui` dashboard reading live telemetry from `powerwatchd`
over the local IPC socket — Vertiv Liebert PSA6, Online, battery 100%,
load 15%.*

**Phase 1 hardware:** Vertiv Liebert PSA6 (`PSA6E-1500LVT`, USB `10af:0002`),
verified against the NUT `usbhid-ups` protocol oracle. More drivers are
planned (APC, CyberPower, Eaton, Tripp Lite, and a NUT bridge) — see
[ROADMAP.md](ROADMAP.md).

## Components

| Crate | What it is |
|---|---|
| `powerwatch-core` | Shared models, config, state machine, alert dispatch, IPC protocol |
| `powerwatchd` | Daemon: polls the UPS, evaluates thresholds, dispatches alerts, serves a local IPC socket |
| `powerwatch` | CLI: `powerwatch status`, `powerwatch test-alert`, `powerwatch daemon` |
| `powerwatch-gui` | egui/eframe desktop dashboard: status banner, battery/load bars, telemetry grid (reads the daemon over IPC) |
| `vertiv-psa` | USB HID driver for the Vertiv Liebert PSA/PSA6 family |

## Alert channels

- **ntfy.sh** — push notifications (primary; instant, free, self-hostable)
- **SMTP** — email, including carrier email-to-SMS gateways
  (`number@vtext.com`, `number@tmomail.net`, `number@txt.att.net`)
- **Webhook** — Discord / Slack / anything that accepts JSON POST
- **Twilio SMS** — stubbed, planned

Alerts are deduplicated per event kind and throttled by a cooldown window
(default 300 s) so a flapping power line cannot flood your phone.

## Building

Requires a Rust toolchain (2021 edition; tested with 1.100) and libusb:

```sh
# Arch / Omarchy
sudo pacman -S libusb
# Debian / Ubuntu
sudo apt install libusb-1.0-0-dev
# Fedora
sudo dnf install libusb1-devel

cargo build --release --workspace
```

Binaries land in `target/release/`: `powerwatchd` (daemon), `powerwatch`
(CLI), `powerwatch-gui` (GUI).

## USB permissions (Linux)

The daemon talks to the UPS through libusb. Grant your desktop user access
without running everything as root:

```sh
sudo tee /etc/udev/rules.d/99-powerwatch.rules <<'EOF'
# Vertiv Liebert PSA/PSA6
SUBSYSTEM=="usb", ATTRS{idVendor}=="10af", ATTRS{idProduct}=="0002", MODE="0660", TAG+="uaccess"
EOF
sudo udevadm control --reload && sudo udevadm trigger
```

`TAG+="uaccess"` grants the active local seat access. For headless/SSH
setups, add an explicit ACL rule instead (see `packaging/`).

## Running

```sh
# one-shot status read
powerwatch status

# run the daemon in the foreground
powerwatchd --config /etc/powerwatch/config.toml

# send a test alert through every enabled channel
powerwatch test-alert
```

Configuration lives in a TOML file; see
[`packaging/config.toml.example`](packaging/config.toml.example). Secrets
(SMTP password) are read from an environment variable, never stored in the
file.

A systemd system unit example ships in [`packaging/`](packaging/). It is a
*system-level* unit — install it only after review.

## Protocol notes

The PSA6 speaks USB HID Power Device class. Report IDs, payload layouts and
scaling conventions were reverse-engineered with NUT's `usbhid-ups` in debug
mode and are documented in the driver header
(`drivers/vertiv-psa/src/lib.rs`) and the project vault. Known-suspect
areas (voltage/frequency scaling, nut#2271) are called out there.

## License

Apache-2.0 — see [LICENSE](LICENSE).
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

## Notification setup

PowerWatch fans each power event out to every channel you enable. All
configuration lives in one TOML file; unknown keys are rejected so typos
surface immediately.

```sh
# create the default config (refuses to overwrite) and open it in $EDITOR
powerwatch config init
powerwatch config edit

# where the file lives / what the daemon actually parsed
powerwatch config path
powerwatch config show
```

Default locations, in order: `--config <path>` on the command line, then
`$XDG_CONFIG_HOME/powerwatch/config.toml`
(`~/.config/powerwatch/config.toml` here). The system-unit example in
[`packaging/`](packaging/) uses `/etc/powerwatch/config.toml`.

Alerts are deduplicated per event kind and throttled by a cooldown window
(`alerts.cooldown_secs`, default 300 s) so a flapping power line cannot
flood your phone. Battery thresholds (`low_battery_percent` 30,
`critical_battery_percent` 15) are configurable under `[thresholds]`.

### ntfy.sh — push (primary)

Fastest path to your phone: install the ntfy app (iOS/Android) or use the
web client, pick a **private random topic string** (anyone who knows the
topic can read it), and subscribe:

```toml
[alerts.ntfy]
enabled = true
topic = "your-private-random-string"   # the secret URL path
server = "https://ntfy.sh"             # or your self-hosted ntfy
```

Messages carry `Priority` 3–5 mapped from event severity and the
`electric_plug,battery` tags. A self-hosted ntfy server works identically —
just change `server`.

### Webhook — Discord / Slack / anything

POSTs `{"content": "**title** — message"}`, which Discord and Slack accept
directly:

```toml
[alerts.webhook]
enabled = true
url = "https://discord.com/api/webhooks/xxx/yyy"
```

### SMTP — email and carrier SMS gateways

Works with plain email and US carrier email-to-SMS gateways
(Verizon `<number>@vtext.com`, T-Mobile `<number>@tmomail.net`,
AT&T `<number>@txt.att.net`). The password is **never stored in the
config** — it is read at send time from the environment variable named by
`password_env`:

```toml
[alerts.smtp]
enabled = true
host = "smtp.gmail.com"
port = 587
username = "you@example.com"
password_env = "POWERWATCH_SMTP_PASSWORD"   # env var holding the password
from = "you@example.com"
to = ["you@example.com", "5551234567@vtext.com"]
```

For Gmail use an app password, not your account password. Under systemd,
supply the variable via the unit's `EnvironmentFile` (see the commented
line in [`packaging/powerwatch.service`](packaging/powerwatch.service)) —
never on the command line:

```sh
# /etc/powerwatch/env, mode 0600, owned by root
POWERWATCH_SMTP_PASSWORD=your-app-password
```

If the variable is missing when an alert fires, that sink fails with
`env var POWERWATCH_SMTP_PASSWORD not set` — counted in
`sinks_failed`, never fatal to the other channels.

### Twilio SMS

Stubbed (trait reserved in `powerwatch-core`), planned for Phase 2+.

### Verify your setup

With the daemon running, push a test alert through every enabled channel:

```sh
powerwatch test-alert "hello from powerwatch"
# test alert dispatched (sinks ok: 1, failed: 0)
```

`sinks ok / failed` counts come from the daemon's live fan-out, so a `0`
here with channels configured means check the config (`powerwatch config
show`) and the daemon log for per-sink errors. The daemon logs
`N alert sink(s)` at startup — `0` means nothing is enabled (or a topic /
URL / recipient list is empty).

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
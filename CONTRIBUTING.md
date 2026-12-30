# Contributing to PowerWatch

Thanks for considering a contribution! PowerWatch is a small Rust
workspace; the bar for changes is "does it make UPS monitoring more
reliable or more portable", not "is it clever".

## Ground rules

- **Rust, edition 2021, no unsafe outside driver code.** The `vertiv-psa`
  driver is the only crate allowed to grow `unsafe` (and it currently has
  none — rusb covers it).
- **Zero-cost alerting.** Alert paths must not allocate in the poll loop
  beyond what the message itself needs, and must never block the daemon
  forever: every network sink has a timeout.
- **No secrets in config files.** Passwords/tokens come from environment
  variables named in the config (`password_env`, `token_env` patterns).
- **Dedupe by default.** Anything user-visible goes through the state
  machine's cooldown/latch machinery, not ad-hoc timers.

## Workspace layout

```
crates/powerwatch-core   models, config, state machine, alerts, IPC
crates/powerwatchd       daemon binary
crates/powerwatch        CLI binary
crates/powerwatch-gui    egui/eframe GUI
drivers/vertiv-psa       Vertiv Liebert PSA/PSA6 USB HID driver
```

New drivers go under `drivers/<name>/` and implement
`powerwatch_core::driver::UpsDriver`. Keep protocol findings in the
driver's module header comment — future-us will thank you.

## Before opening a PR

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --workspace
```

CI runs build+test on Ubuntu, Windows, and macOS (macOS is a Tier-2 stub —
best effort, may lag).

## Protocol work (drivers)

If you're adding or fixing a UPS protocol:

1. Capture ground truth first — NUT's `usbhid-ups -DDD` debug log is the
   oracle we trust most; note the NUT version and any relevant issue
   numbers (e.g. nut#2271 for PSA scaling).
2. Document report IDs, payload layouts, and scaling in the driver header.
3. Mark unverified assumptions explicitly (`UNVERIFIED:` comments) rather
   than baking them in silently.
4. If you can test against real hardware, do — and record what you tested
   (model, firmware, what event you induced) in the PR.

## Commit style

- Imperative subject lines, ≤ 72 chars.
- One logical change per commit; explain *why* in the body when it isn't
  obvious from the diff.

## License

By contributing, you agree that your contributions are licensed under
Apache-2.0.
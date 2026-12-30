//! powerwatchd — PowerWatch daemon.
//!
//! Polls the UPS through the configured driver, runs the state machine,
//! dispatches alerts, and serves local IPC for the CLI/GUI.
//! Designed to run as a systemd **user** service (Linger=yes).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use clap::Parser;

use powerwatch_core::alert::Dispatcher;
use powerwatch_core::config;
use powerwatch_core::driver::UpsDriver;
use powerwatch_core::ipc::{Request, Response, StatusSnapshot};
use powerwatch_core::models::{EventKind, PowerEvent};
use powerwatch_core::state::StateMachine;

// IpcServer is unix-only (named pipes land with the Windows phase).
#[cfg(unix)]
use powerwatch_core::ipc::IpcServer;

#[cfg(unix)]
use vertiv_psa::VertivPsa;

#[derive(Parser)]
#[command(name = "powerwatchd", version, about = "PowerWatch UPS daemon")]
struct Args {
    /// Path to config file (default: $XDG_CONFIG_HOME/powerwatch/config.toml)
    #[arg(long)]
    config: Option<std::path::PathBuf>,
}

struct Shared {
    snapshot: Mutex<StatusSnapshot>,
    dispatcher: Arc<Dispatcher>,
}

fn handle_request(req: &Request, shared: &Arc<Shared>) -> Response {
    match req.cmd.as_str() {
        "ping" => Response::ok(serde_json::json!({
            "pong": true,
            "version": powerwatch_core::VERSION,
        })),
        "status" => {
            let snap = shared.snapshot.lock().unwrap();
            Response::ok(serde_json::to_value(&*snap).unwrap_or_default())
        }
        "test_alert" => {
            let msg = req
                .message
                .clone()
                .unwrap_or_else(|| "PowerWatch test alert".to_string());
            let ev = PowerEvent::new(EventKind::Test, msg, None);
            let (ok, failed) = shared.dispatcher.dispatch(&ev);
            Response::ok(serde_json::json!({
                "dispatched": true,
                "sinks_ok": ok,
                "sinks_failed": failed,
            }))
        }
        other => Response::err(format!("unknown command '{other}'")),
    }
}

#[cfg(unix)]
fn open_driver(vid: u16, pid: u16) -> Option<Box<dyn UpsDriver>> {
    loop {
        match VertivPsa::open(vid, pid) {
            Ok(d) => return Some(Box::new(d)),
            Err(e) => {
                log::warn!("UPS not available ({e}); retrying in 5s");
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    }
}

#[cfg(not(unix))]
fn open_driver(_vid: u16, _pid: u16) -> Option<Box<dyn UpsDriver>> {
    log::error!("no UPS driver compiled for this platform yet (Phase 1 = Linux/USB HID)");
    // Throttle the main loop's retry path — returning None immediately
    // would spin without sleeping.
    std::thread::sleep(Duration::from_secs(30));
    None
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let args = Args::parse();

    let cfg = match config::load(args.config.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            log::error!("config: {e}");
            std::process::exit(2);
        }
    };
    let (vid, pid) = cfg.device_ids().unwrap_or((0x10af, 0x0002));
    let dispatcher = Arc::new(Dispatcher::from_config(&cfg));
    log::info!(
        "powerwatchd {} starting (poll {}s, {} alert sink(s))",
        powerwatch_core::VERSION,
        cfg.polling.interval_secs,
        dispatcher.sink_count()
    );

    let start = Instant::now();
    let shared = Arc::new(Shared {
        snapshot: Mutex::new(StatusSnapshot {
            version: powerwatch_core::VERSION.to_string(),
            uptime_secs: 0,
            polls: 0,
            last_poll_utc: None,
            state: "unknown".to_string(),
            telemetry: None,
            events_fired: 0,
            alerts_ok: 0,
            alerts_failed: 0,
        }),
        dispatcher: dispatcher.clone(),
    });

    // IPC listener thread (binds before driver open so the daemon answers
    // `status`/`ping` even while the UPS is absent).
    #[cfg(unix)]
    {
        let ipc_shared = shared.clone();
        std::thread::spawn(move || {
            let server = match IpcServer::bind() {
                Ok(s) => s,
                Err(e) => {
                    log::error!("IPC bind failed: {e}");
                    return;
                }
            };
            log::info!("IPC listening on {}", server.path.display());
            loop {
                let sh = ipc_shared.clone();
                if let Err(e) = server.handle_connection(move |req| handle_request(req, &sh)) {
                    log::error!("IPC connection error: {e}");
                }
            }
        });
    }

    let mut driver = open_driver(vid, pid);
    let mut sm = StateMachine::new(Duration::from_secs(cfg.alerts.cooldown_secs.max(1)));
    let interval = Duration::from_secs(cfg.polling.interval_secs.max(1));

    loop {
        if driver.is_none() {
            driver = open_driver(vid, pid);
            continue;
        }
        let drv = driver.as_mut().unwrap();
        match drv.read_telemetry() {
            Ok(t) => {
                let events = sm.update(&t);
                let json = serde_json::to_value(&t).unwrap_or_default();
                {
                    let mut snap = shared.snapshot.lock().unwrap();
                    snap.polls += 1;
                    snap.last_poll_utc = Some(t.timestamp_utc.clone());
                    snap.state = t.classify().to_string();
                    snap.telemetry = Some(json);
                    snap.uptime_secs = start.elapsed().as_secs();
                }
                for ev in events {
                    log::info!("event: {:?} — {}", ev.kind, ev.message);
                    let (ok, failed) = shared.dispatcher.dispatch(&ev);
                    let mut snap = shared.snapshot.lock().unwrap();
                    snap.events_fired += 1;
                    snap.alerts_ok += ok as u64;
                    snap.alerts_failed += failed as u64;
                }
            }
            Err(e) => {
                log::warn!("telemetry read failed: {e} — dropping device, will re-open");
                driver = None;
            }
        }
        std::thread::sleep(interval);
    }
}

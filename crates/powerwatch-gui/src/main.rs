//! powerwatch-gui — egui/eframe UPS dashboard.
//!
//! Connects to `powerwatchd` over the local IPC socket and renders a
//! human-readable dashboard (status banner, battery/load bars, telemetry
//! grid), refreshing every 2 s. History sparklines / event log / tray are
//! Phase 3+ — see ROADMAP.md.

use std::time::Duration;

use powerwatch_core::ipc::{self, Request};
use powerwatch_core::models::Telemetry;

// ---------------------------------------------------------------------------
// View model
// ---------------------------------------------------------------------------

/// Everything the UI draws, parsed from the daemon's status snapshot.
#[derive(Default)]
struct View {
    state: String,
    telemetry: Option<Telemetry>,
    polls: u64,
    last_poll_utc: Option<String>,
    uptime_secs: u64,
    events_fired: u64,
    alerts_ok: u64,
    alerts_failed: u64,
    /// Raw JSON kept for the "raw" debug disclosure.
    raw: String,
}

impl View {
    fn from_data(data: serde_json::Value) -> Self {
        let raw = serde_json::to_string_pretty(&data).unwrap_or_default();
        let tele = data
            .get("telemetry")
            .filter(|v| !v.is_null())
            .and_then(|v| serde_json::from_value::<Telemetry>(v.clone()).ok());
        Self {
            state: data["state"].as_str().unwrap_or("?").to_string(),
            telemetry: tele,
            polls: data["polls"].as_u64().unwrap_or(0),
            last_poll_utc: data["last_poll_utc"].as_str().map(str::to_string),
            uptime_secs: data["uptime_secs"].as_u64().unwrap_or(0),
            events_fired: data["events_fired"].as_u64().unwrap_or(0),
            alerts_ok: data["alerts_ok"].as_u64().unwrap_or(0),
            alerts_failed: data["alerts_failed"].as_u64().unwrap_or(0),
            raw,
        }
    }

    fn uptime(&self) -> String {
        let s = self.uptime_secs;
        let (h, m) = (s / 3600, (s % 3600) / 60);
        if h > 0 {
            format!("{h}h {m}m")
        } else if m > 0 {
            format!("{m}m {}s", s % 60)
        } else {
            format!("{s}s")
        }
    }
}

// ---------------------------------------------------------------------------
// App
// ---------------------------------------------------------------------------

struct App {
    view: View,
    error: Option<String>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            view: View::default(),
            error: Some("connecting to powerwatchd…".to_string()),
        }
    }
}

impl App {
    fn fetch(&mut self) {
        match ipc::request(&Request {
            cmd: "status".to_string(),
            message: None,
        }) {
            Ok(r) if r.ok => {
                self.error = None;
                self.view = View::from_data(r.data.unwrap_or_default());
            }
            Ok(r) => {
                self.error = Some(r.error.unwrap_or_else(|| "daemon error".into()));
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

// ---------------------------------------------------------------------------
// UI helpers
// ---------------------------------------------------------------------------

fn state_color(state: &str) -> eframe::egui::Color32 {
    match state {
        "Online" => eframe::egui::Color32::LIGHT_GREEN,
        "On Battery" => eframe::egui::Color32::LIGHT_RED,
        "Fault" => eframe::egui::Color32::RED,
        _ => eframe::egui::Color32::GRAY,
    }
}

fn bar_color(pct: f32, invert: bool) -> eframe::egui::Color32 {
    // `invert = true` means a HIGH value is bad (load). Battery passes
    // invert=false: high charge is good, so "badness" is 1 - pct.
    let bad = if invert { pct } else { 1.0 - pct };
    if bad < 0.25 {
        eframe::egui::Color32::LIGHT_GREEN
    } else if bad < 0.5 {
        eframe::egui::Color32::LIGHT_YELLOW
    } else {
        eframe::egui::Color32::LIGHT_RED
    }
}

use eframe::egui::{self, RichText};

/// Grid cell pair: a bold label followed by a monospace value.
/// Must be called directly inside `Grid::show` (each call advances a column).
fn kv_row(ui: &mut egui::Ui, key: &str, value: String) {
    ui.label(RichText::new(format!("{key}:")).strong().small());
    ui.monospace(value);
}

fn opt_f32(v: Option<f32>, unit: &str, dp: usize) -> String {
    v.map(|x| format!("{x:.dp$}{unit}")).unwrap_or("—".into())
}

fn status_bit(on: bool, label: &str) -> RichText {
    RichText::new(format!("{} {}", if on { "●" } else { "○" }, label)).color(if on {
        egui::Color32::LIGHT_GREEN
    } else {
        egui::Color32::GRAY
    })
}

fn optional_bit(v: Option<bool>, label: &str) -> RichText {
    match v {
        Some(true) => RichText::new(format!("▲ {}", label)).color(egui::Color32::LIGHT_RED),
        Some(false) => RichText::new(format!("○ {}", label)).color(egui::Color32::GRAY),
        None => RichText::new(format!("— {}", label)).color(egui::Color32::DARK_GRAY),
    }
}

// ---------------------------------------------------------------------------
// UI sections
// ---------------------------------------------------------------------------

fn draw_status_banner(ui: &mut egui::Ui, v: &View) {
    ui.horizontal(|ui| {
        let dot = egui::Color32::from_rgba_unmultiplied(
            state_color(&v.state).r(),
            state_color(&v.state).g(),
            state_color(&v.state).b(),
            255,
        );
        ui.painter()
            .circle_filled(ui.cursor().left_top() + egui::vec2(7.0, 9.0), 7.0, dot);
        ui.add_space(20.0);
        ui.label(
            RichText::new(&v.state)
                .size(22.0)
                .strong()
                .color(state_color(&v.state)),
        );
        if let Some(t) = &v.telemetry {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(t.driver.as_str())
                        .small()
                        .color(egui::Color32::GRAY),
                );
            });
        }
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("uptime {}", v.uptime())).small());
        ui.separator();
        ui.label(RichText::new(format!("{} polls", v.polls)).small());
        ui.separator();
        ui.label(
            RichText::new(format!(
                "last {}",
                v.last_poll_utc.as_deref().unwrap_or("—")
            ))
            .small(),
        );
    });
    ui.add_space(6.0);
}

fn draw_bars(ui: &mut egui::Ui, v: &View) {
    let tele = match &v.telemetry {
        Some(t) => t,
        None => {
            ui.label(RichText::new("(waiting for first sample…)").italics());
            return;
        }
    };
    if let Some(pct) = tele.battery_charge_percent {
        ui.horizontal(|ui| {
            ui.set_min_width(64.0);
            ui.label("Battery");
            ui.add(
                egui::ProgressBar::new(pct as f32 / 100.0)
                    .fill(bar_color(pct as f32 / 100.0, false))
                    .show_percentage()
                    .desired_width(220.0),
            );
            if let Some(m) = tele.runtime_to_empty_minutes {
                ui.label(
                    RichText::new(if tele.discharging {
                        format!("~{m} min left")
                    } else {
                        format!("runtime {m} min")
                    })
                    .small()
                    .color(egui::Color32::GRAY),
                );
            }
        });
    }
    if let Some(pct) = tele.load_percent {
        ui.horizontal(|ui| {
            ui.set_min_width(64.0);
            ui.label("Load");
            ui.add(
                egui::ProgressBar::new(pct as f32 / 100.0)
                    .fill(bar_color(pct as f32 / 100.0, true))
                    .show_percentage()
                    .desired_width(220.0),
            );
        });
    }
    ui.add_space(6.0);
}

fn draw_telemetry_grid(ui: &mut egui::Ui, v: &View) {
    let tele = match &v.telemetry {
        Some(t) => t,
        None => return,
    };

    // Status bits — one wrapping row of indicators.
    let bits = [
        (tele.ac_present, "AC present"),
        (tele.discharging, "Discharging"),
        (tele.charging, "Charging"),
        (tele.fully_charged, "Fully charged"),
        (tele.below_capacity_limit, "Below capacity"),
        (tele.shutdown_imminent, "Shutdown imminent"),
        (tele.internal_failure, "Internal failure"),
        (tele.need_replacement, "Needs replacement"),
    ];
    ui.horizontal_wrapped(|ui| {
        for (on, label) in &bits {
            ui.label(status_bit(*on, label));
        }
        ui.label(optional_bit(tele.overload, "Overload"));
        ui.label(optional_bit(tele.over_temperature, "Over-temp"));
    });
    ui.add_space(4.0);

    // Analog values grid (2 columns: label, value).
    egui::Grid::new("telemetry_grid")
        .num_columns(2)
        .spacing([24.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            kv_row(ui, "Input voltage", opt_f32(tele.input_voltage, " V", 1));
            ui.end_row();
            kv_row(
                ui,
                "Input frequency",
                opt_f32(tele.input_frequency_hz, " Hz", 1),
            );
            ui.end_row();
            kv_row(ui, "Output voltage", opt_f32(tele.output_voltage, " V", 1));
            ui.end_row();
            kv_row(
                ui,
                "Output frequency",
                opt_f32(tele.output_frequency_hz, " Hz", 1),
            );
            ui.end_row();
            kv_row(
                ui,
                "Battery voltage",
                opt_f32(tele.battery_voltage, " V", 2),
            );
            ui.end_row();
            kv_row(ui, "Sample at", tele.timestamp_utc.clone());
            ui.end_row();
        });
}

fn draw_alerts(ui: &mut egui::Ui, v: &View) {
    ui.horizontal(|ui| {
        ui.label(format!("events fired: {}", v.events_fired));
        ui.separator();
        ui.label(format!("alerts ok: {}", v.alerts_ok));
        if v.alerts_failed > 0 {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                format!("failed: {}", v.alerts_failed),
            );
        } else {
            ui.label(format!("alerts failed: {}", v.alerts_failed));
        }
    });
}

fn draw_raw_disclosure(ui: &mut egui::Ui, v: &View) {
    egui::CollapsingHeader::new("raw JSON (debug)")
        .default_open(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    ui.monospace(&v.raw);
                });
        });
}

// ---------------------------------------------------------------------------
// eframe::App impl
// ---------------------------------------------------------------------------

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fetch();
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("PowerWatch");
            ui.separator();
            if let Some(e) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, e);
                ui.separator();
            }
            let v = &self.view;
            draw_status_banner(ui, v);
            ui.separator();
            draw_bars(ui, v);
            ui.separator();
            draw_telemetry_grid(ui, v);
            ui.separator();
            draw_alerts(ui, v);
            ui.separator();
            draw_raw_disclosure(ui, v);
        });
    }
}

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PowerWatch")
            .with_inner_size([560.0, 460.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PowerWatch",
        opts,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

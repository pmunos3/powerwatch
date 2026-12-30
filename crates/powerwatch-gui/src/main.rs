//! powerwatch-gui — v0.1 stub dashboard (egui/eframe).
//!
//! Connects to powerwatchd over the local IPC socket and renders the status
//! snapshot, refreshing every 2 s. Full dashboard (graphs, threshold editor,
//! tray integration) is Phase 3+ — see ROADMAP.md.

use std::time::Duration;

use powerwatch_core::ipc::{self, Request};

struct App {
    lines: Vec<String>,
    error: Option<String>,
}

impl Default for App {
    fn default() -> Self {
        Self {
            lines: vec!["connecting to powerwatchd...".to_string()],
            error: None,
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
                let data = r.data.unwrap_or_default();
                let tele = data
                    .get("telemetry")
                    .filter(|v| !v.is_null())
                    .map(|v| v.to_string())
                    .unwrap_or_else(|| "(no sample yet)".to_string());
                self.lines = vec![
                    format!("state:   {}", data["state"].as_str().unwrap_or("?")),
                    format!("polls:   {}", data["polls"].as_u64().unwrap_or(0)),
                    format!("last:    {}", data["last_poll_utc"].as_str().unwrap_or("-")),
                    format!("uptime:  {}s", data["uptime_secs"].as_u64().unwrap_or(0)),
                    format!(
                        "events:  {} (alerts ok {} / failed {})",
                        data["events_fired"].as_u64().unwrap_or(0),
                        data["alerts_ok"].as_u64().unwrap_or(0),
                        data["alerts_failed"].as_u64().unwrap_or(0)
                    ),
                    format!("sample:  {tele}"),
                ];
            }
            Ok(r) => self.error = Some(r.error.unwrap_or_else(|| "daemon error".into())),
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &eframe::egui::Context, _frame: &mut eframe::Frame) {
        self.fetch();
        ctx.request_repaint_after(Duration::from_secs(2));
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, _frame: &mut eframe::Frame) {
        eframe::egui::CentralPanel::default().show(ui, |ui| {
            ui.heading("PowerWatch");
            ui.separator();
            if let Some(e) = &self.error {
                ui.colored_label(eframe::egui::Color32::LIGHT_RED, e);
                ui.separator();
            }
            for line in &self.lines {
                ui.monospace(line);
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("PowerWatch")
            .with_inner_size([460.0, 340.0]),
        ..Default::default()
    };
    eframe::run_native(
        "PowerWatch",
        opts,
        Box::new(|_cc| Ok(Box::new(App::default()))),
    )
}

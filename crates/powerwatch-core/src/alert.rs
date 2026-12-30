//! Alert dispatch: zero-cost sinks (ntfy.sh, generic webhook, SMTP with
//! carrier email-to-SMS support) plus a Twilio trait stub for future paid SMS.
//!
//! Every sink implements [`AlertSink`]; [`Dispatcher`] fans one event out to
//! all enabled sinks and aggregates per-sink results without failing the
//! whole dispatch on a single sink error.

use lettre::message::Mailbox;
use lettre::Transport;

use crate::config::Config;
use crate::error::{Error, Result};
use crate::models::{PowerEvent, Severity};

pub trait AlertSink: Send + Sync {
    fn name(&self) -> &'static str;
    fn send(&self, event: &PowerEvent) -> Result<()>;
}

/// ntfy.sh publish (HTTP POST to `server/topic`).
pub struct NtfySink {
    pub url: String,
}

impl NtfySink {
    pub fn new(server: &str, topic: &str) -> Self {
        Self {
            url: format!("{}/{topic}", server.trim_end_matches('/')),
        }
    }
}

impl AlertSink for NtfySink {
    fn name(&self) -> &'static str {
        "ntfy"
    }
    fn send(&self, event: &PowerEvent) -> Result<()> {
        let priority = match event.kind.severity() {
            Severity::Critical => "5",
            Severity::Warning => "4",
            Severity::Info => "3",
        };
        let title = if event.kind == crate::models::EventKind::Test {
            format!("{} [powerwatch]", event.title)
        } else {
            format!("[powerwatch] {}", event.title)
        };
        let resp = ureq::post(&self.url)
            .set("Title", &title)
            .set("Priority", priority)
            .set("Tags", "electric_plug,battery")
            .timeout(std::time::Duration::from_secs(10))
            .send_string(&event.message)
            .map_err(|e| Error::Alert {
                sink: self.name().into(),
                message: e.to_string(),
            })?;
        log::debug!("ntfy -> {} ({})", resp.status(), self.url);
        Ok(())
    }
}

/// Generic webhook (Discord/Slack style `{"content": "..."}` POST).
pub struct WebhookSink {
    pub url: String,
}

impl AlertSink for WebhookSink {
    fn name(&self) -> &'static str {
        "webhook"
    }
    fn send(&self, event: &PowerEvent) -> Result<()> {
        let body = serde_json::json!({
            "content": format!("**{}** — {}", event.title, event.message),
        });
        let resp = ureq::post(&self.url)
            .set("Content-Type", "application/json")
            .timeout(std::time::Duration::from_secs(10))
            .send_string(&body.to_string())
            .map_err(|e| Error::Alert {
                sink: self.name().into(),
                message: e.to_string(),
            })?;
        log::debug!("webhook -> {}", resp.status());
        Ok(())
    }
}

/// SMTP sink. Works for plain email and US carrier email-to-SMS gateways
/// (`number@vtext.com`, `number@tmomail.net`, `number@txt.att.net`, ...).
/// Password is read from the env var named by `password_env` at send time —
/// never stored in the config file.
pub struct SmtpSink {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub password_env: String,
    pub from: String,
    pub to: Vec<String>,
}

impl AlertSink for SmtpSink {
    fn name(&self) -> &'static str {
        "smtp"
    }
    fn send(&self, event: &PowerEvent) -> Result<()> {
        use lettre::transport::smtp::authentication::Credentials;
        use lettre::SmtpTransport;

        let password = std::env::var(&self.password_env).map_err(|_| Error::Alert {
            sink: self.name().into(),
            message: format!("env var {} not set", self.password_env),
        })?;

        let from: Mailbox = self.from.parse().map_err(|e| Error::Alert {
            sink: "smtp".into(),
            message: format!("bad from address '{}': {e}", self.from),
        })?;
        let mut builder = lettre::Message::builder()
            .from(from)
            .subject(format!("[powerwatch] {}", event.title));
        for to in &self.to {
            let mb: Mailbox = to.parse().map_err(|e| Error::Alert {
                sink: "smtp".into(),
                message: format!("bad to address '{to}': {e}"),
            })?;
            builder = builder.to(mb);
        }
        let msg = builder
            .body(format!(
                "{}\n\n{}",
                event.message,
                event
                    .telemetry
                    .as_ref()
                    .map(|t| t.status_line())
                    .unwrap_or_default()
            ))
            .map_err(|e| Error::Alert {
                sink: "smtp".into(),
                message: e.to_string(),
            })?;

        let transport = SmtpTransport::starttls_relay(&self.host)
            .map_err(|e| Error::Alert {
                sink: "smtp".into(),
                message: e.to_string(),
            })?
            .port(self.port)
            .credentials(Credentials::new(self.username.clone(), password))
            .build();
        transport.send(&msg).map_err(|e| Error::Alert {
            sink: "smtp".into(),
            message: e.to_string(),
        })?;
        Ok(())
    }
}

/// Trait stub for paid SMS (Twilio). Phase 2+.
#[allow(unused)]
pub trait TwilioSink: AlertSink {
    fn account_sid(&self) -> &str;
    fn source_number(&self) -> &str;
}

/// Fan-out dispatcher built from config. Sinks are evaluated at construction;
/// disabled sinks are simply absent.
pub struct Dispatcher {
    sinks: Vec<Box<dyn AlertSink>>,
}

impl Dispatcher {
    pub fn from_config(cfg: &Config) -> Self {
        let mut sinks: Vec<Box<dyn AlertSink>> = Vec::new();
        if cfg.alerts.ntfy.enabled && !cfg.alerts.ntfy.topic.is_empty() {
            sinks.push(Box::new(NtfySink::new(
                &cfg.alerts.ntfy.server,
                &cfg.alerts.ntfy.topic,
            )));
        }
        if cfg.alerts.webhook.enabled && !cfg.alerts.webhook.url.is_empty() {
            sinks.push(Box::new(WebhookSink {
                url: cfg.alerts.webhook.url.clone(),
            }));
        }
        if cfg.alerts.smtp.enabled && !cfg.alerts.smtp.to.is_empty() {
            sinks.push(Box::new(SmtpSink {
                host: cfg.alerts.smtp.host.clone(),
                port: cfg.alerts.smtp.port,
                username: cfg.alerts.smtp.username.clone(),
                password_env: cfg.alerts.smtp.password_env.clone(),
                from: cfg.alerts.smtp.from.clone(),
                to: cfg.alerts.smtp.to.clone(),
            }));
        }
        if sinks.is_empty() {
            log::warn!("no alert sinks enabled — events will only be logged");
        }
        Self { sinks }
    }

    pub fn sink_count(&self) -> usize {
        self.sinks.len()
    }

    /// Dispatch to all sinks. Returns (succeeded, failed) counts; a failing
    /// sink never blocks the others.
    pub fn dispatch(&self, event: &PowerEvent) -> (usize, usize) {
        log::info!(
            target: "powerwatch::alert",
            "{}: {}{}",
            event.kind.severity(),
            event.title,
            event
                .telemetry
                .as_ref()
                .map(|t| format!(" [{}]", t.status_line()))
                .unwrap_or_default()
        );
        let (mut ok, mut fail) = (0, 0);
        for sink in &self.sinks {
            match sink.send(event) {
                Ok(()) => ok += 1,
                Err(e) => {
                    fail += 1;
                    log::warn!("sink '{}' failed: {e}", sink.name());
                }
            }
        }
        (ok, fail)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::EventKind;

    struct CountingSink {
        n: std::sync::atomic::AtomicUsize,
        fail: bool,
    }
    impl AlertSink for CountingSink {
        fn name(&self) -> &'static str {
            "counting"
        }
        fn send(&self, _e: &PowerEvent) -> Result<()> {
            self.n.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.fail {
                Err(Error::Alert {
                    sink: "counting".into(),
                    message: "boom".into(),
                })
            } else {
                Ok(())
            }
        }
    }

    #[test]
    fn dispatch_fans_out_and_isolates_failures() {
        let d = Dispatcher {
            sinks: vec![
                Box::new(CountingSink {
                    n: 0.into(),
                    fail: false,
                }),
                Box::new(CountingSink {
                    n: 0.into(),
                    fail: true,
                }),
            ],
        };
        let ev = PowerEvent::new(EventKind::Test, "hi", None);
        let (ok, fail) = d.dispatch(&ev);
        assert_eq!((ok, fail), (1, 1));
        assert_eq!(d.sink_count(), 2);
    }

    #[test]
    fn empty_config_yields_no_sinks() {
        let d = Dispatcher::from_config(&Config::default());
        assert_eq!(d.sink_count(), 0);
    }
}

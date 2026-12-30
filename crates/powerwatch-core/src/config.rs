//! TOML configuration for PowerWatch.
//!
//! Default path: `$XDG_CONFIG_HOME/powerwatch/config.toml`
//! (fallback `~/.config/powerwatch/config.toml`). Missing files yield
//! built-in defaults; unknown keys are rejected so typos surface early.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub polling: Polling,
    pub thresholds: Thresholds,
    pub alerts: Alerts,
    pub device: Device,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Polling {
    /// Seconds between telemetry polls.
    pub interval_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Thresholds {
    /// Fire `low_battery` when charge % drops to/below this.
    pub low_battery_percent: u8,
    /// Fire `critical_battery` at/below this.
    pub critical_battery_percent: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Alerts {
    /// Suppress repeats of the same event kind within this window (seconds).
    pub cooldown_secs: u64,
    pub ntfy: Ntfy,
    pub webhook: Webhook,
    pub smtp: Smtp,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ntfy {
    pub enabled: bool,
    /// Topic name (the secret URL path).
    pub topic: String,
    pub server: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Webhook {
    pub enabled: bool,
    /// Discord/Slack-style webhook URL; payload is `{"content": "..."}`.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Smtp {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    /// Name of the env var holding the password/app-password (never inline).
    pub password_env: String,
    pub from: String,
    pub to: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Device {
    /// USB vendor id, hex (e.g. "10af").
    pub vendor_id: String,
    /// USB product id, hex (e.g. "0002").
    pub product_id: String,
}

impl Default for Polling {
    fn default() -> Self {
        Self { interval_secs: 3 }
    }
}

impl Default for Thresholds {
    fn default() -> Self {
        Self {
            low_battery_percent: 30,
            critical_battery_percent: 15,
        }
    }
}

impl Default for Ntfy {
    fn default() -> Self {
        Self {
            enabled: false,
            topic: String::new(),
            server: "https://ntfy.sh".to_string(),
        }
    }
}

impl Default for Smtp {
    fn default() -> Self {
        Self {
            enabled: false,
            host: "smtp.gmail.com".to_string(),
            port: 587,
            username: String::new(),
            password_env: "POWERWATCH_SMTP_PASSWORD".to_string(),
            from: String::new(),
            to: Vec::new(),
        }
    }
}

impl Default for Device {
    fn default() -> Self {
        Self {
            vendor_id: "10af".to_string(),
            product_id: "0002".to_string(),
        }
    }
}

impl Default for Alerts {
    fn default() -> Self {
        Self {
            cooldown_secs: 300,
            ntfy: Ntfy::default(),
            webhook: Webhook::default(),
            smtp: Smtp::default(),
        }
    }
}

impl Config {
    /// Parse hex ids ("10af" or "0x10af") into u16s.
    pub fn device_ids(&self) -> Result<(u16, u16)> {
        let parse = |s: &str| -> Result<u16> {
            let s = s.trim();
            let s = s
                .strip_prefix("0x")
                .or_else(|| s.strip_prefix("0X"))
                .unwrap_or(s);
            u16::from_str_radix(s, 16).map_err(|e| Error::cfg(format!("bad hex id '{s}': {e}")))
        };
        Ok((
            parse(&self.device.vendor_id)?,
            parse(&self.device.product_id)?,
        ))
    }
}

/// XDG config path for `config.toml`.
pub fn default_path() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("powerwatch").join("config.toml"))
}

/// Load config from `path`, or defaults when `path` is None and no default
/// file exists. Explicit paths must exist.
pub fn load(path: Option<&Path>) -> Result<Config> {
    let p = match path {
        Some(p) => p.to_path_buf(),
        None => match default_path() {
            Some(p) => p,
            None => return Ok(Config::default()),
        },
    };
    if !p.exists() {
        if path.is_some() {
            return Err(Error::cfg(format!(
                "config file not found: {}",
                p.display()
            )));
        }
        return Ok(Config::default());
    }
    let text = std::fs::read_to_string(&p)
        .map_err(|e| Error::cfg(format!("read {}: {e}", p.display())))?;
    let cfg: Config = toml::from_str(&text)?;
    cfg.device_ids()?; // validate early
    Ok(cfg)
}

/// Write a default config file (creating parent dirs), refusing to clobber.
pub fn write_default(path: &Path) -> Result<()> {
    if path.exists() {
        return Err(Error::cfg(format!(
            "refusing to overwrite existing {}",
            path.display()
        )));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let cfg = Config::default();
    std::fs::write(path, toml::to_string_pretty(&cfg)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_roundtrips() {
        let cfg = Config::default();
        let text = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(cfg, back);
    }

    #[test]
    fn hex_ids_parse() {
        let mut cfg = Config::default();
        assert_eq!(cfg.device_ids().unwrap(), (0x10af, 0x0002));
        cfg.device.vendor_id = "0x10AF".into();
        assert_eq!(cfg.device_ids().unwrap(), (0x10af, 0x0002));
        cfg.device.product_id = "zz".into();
        assert!(cfg.device_ids().is_err());
    }

    #[test]
    fn unknown_key_rejected() {
        let err = toml::from_str::<Config>("[polling]\ninterval_secs = 3\nbogus = 1\n");
        assert!(err.is_err());
    }
}

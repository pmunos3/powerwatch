//! powerwatch — CLI client for the PowerWatch daemon.

use std::process::Command;

use clap::{Parser, Subcommand};

use powerwatch_core::config;
use powerwatch_core::ipc::{self, Request};

#[derive(Parser)]
#[command(name = "powerwatch", version, about = "PowerWatch UPS monitor CLI")]
struct Cli {
    /// Path to config file (default: $XDG_CONFIG_HOME/powerwatch/config.toml)
    #[arg(long, global = true)]
    config: Option<std::path::PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show live status reported by the daemon
    Status,
    /// Send a test alert through all enabled sinks (daemon must be running)
    TestAlert {
        /// Alert body text
        message: Option<String>,
    },
    /// Inspect or edit configuration
    Config {
        #[command(subcommand)]
        action: ConfigCmd,
    },
    /// Control the powerwatchd systemd user service
    Daemon {
        #[command(subcommand)]
        action: DaemonCmd,
    },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Print the config file path in use
    Path,
    /// Print the parsed config as TOML
    Show,
    /// Write a default config file (refuses to overwrite)
    Init,
    /// Open the config file in $EDITOR
    Edit,
}

#[derive(Subcommand, PartialEq)]
enum DaemonCmd {
    /// systemctl --user start powerwatchd
    Start,
    /// systemctl --user stop powerwatchd
    Stop,
    /// systemctl --user status powerwatchd
    Status,
    /// journalctl --user -u powerwatchd -f
    Logs,
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.cmd {
        Cmd::Status => cmd_status(),
        Cmd::TestAlert { message } => cmd_test_alert(message),
        Cmd::Config { action } => cmd_config(action, cli.config.as_deref()),
        Cmd::Daemon { action } => cmd_daemon(action),
    };
    std::process::exit(code);
}

fn cmd_status() -> i32 {
    let resp = ipc::request(&Request {
        cmd: "status".to_string(),
        message: None,
    });
    match resp {
        Ok(r) if r.ok => {
            let data = r.data.unwrap_or_default();
            println!(
                "{}",
                serde_json::to_string_pretty(&data).unwrap_or_default()
            );
            0
        }
        Ok(r) => {
            eprintln!("daemon error: {}", r.error.unwrap_or_default());
            1
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn cmd_test_alert(message: Option<String>) -> i32 {
    let resp = ipc::request(&Request {
        cmd: "test_alert".to_string(),
        message: message.or_else(|| Some("PowerWatch test alert".to_string())),
    });
    match resp {
        Ok(r) if r.ok => {
            println!(
                "test alert dispatched (sinks ok: {}, failed: {})",
                r.data
                    .as_ref()
                    .and_then(|d| d.get("sinks_ok"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
                r.data
                    .as_ref()
                    .and_then(|d| d.get("sinks_failed"))
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0)
            );
            0
        }
        Ok(r) => {
            eprintln!("daemon error: {}", r.error.unwrap_or_default());
            1
        }
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn cmd_config(action: ConfigCmd, path_override: Option<&std::path::Path>) -> i32 {
    match action {
        ConfigCmd::Path => {
            let p = path_override.map(|p| p.to_path_buf()).unwrap_or_else(|| {
                config::default_path().unwrap_or_else(|| std::path::PathBuf::from("(none)"))
            });
            println!("{}", p.display());
            0
        }
        ConfigCmd::Show => match config::load(path_override) {
            Ok(cfg) => {
                print!("{}", toml::to_string_pretty(&cfg).unwrap_or_default());
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        ConfigCmd::Init => {
            let p = path_override
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| config::default_path().expect("no XDG config dir resolvable"));
            match config::write_default(&p) {
                Ok(()) => {
                    println!("wrote {}", p.display());
                    0
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        ConfigCmd::Edit => {
            let p = path_override
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| config::default_path().expect("no XDG config dir resolvable"));
            if !p.exists() {
                if let Err(e) = config::write_default(&p) {
                    eprintln!("{e}");
                    return 1;
                }
            }
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_string());
            let status = Command::new(editor).arg(&p).status();
            match status {
                Ok(s) if s.success() => 0,
                _ => 1,
            }
        }
    }
}

fn cmd_daemon(action: DaemonCmd) -> i32 {
    let (op, extra): (&str, &[&str]) = match action {
        DaemonCmd::Start => ("start", &[]),
        DaemonCmd::Stop => ("stop", &[]),
        DaemonCmd::Status => ("status", &["--no-pager"]),
        DaemonCmd::Logs => ("logs", &[]),
    };
    let mut cmd = if action == DaemonCmd::Logs {
        let mut c = Command::new("journalctl");
        c.args(["--user", "-u", "powerwatchd", "-f"]);
        c
    } else {
        let mut c = Command::new("systemctl");
        c.args(["--user", op, "powerwatchd"]);
        c.args(extra);
        c
    };
    match cmd.status() {
        Ok(s) if s.success() => 0,
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("failed to run systemctl/journalctl: {e}");
            1
        }
    }
}

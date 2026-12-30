//! Error types shared across PowerWatch crates.

use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Error, Debug)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("config: {0}")]
    Config(String),

    #[error("toml: {0}")]
    Toml(#[from] toml::de::Error),

    #[error("toml serialize: {0}")]
    TomlSer(#[from] toml::ser::Error),

    #[error("json: {0}")]
    Json(#[from] serde_json::Error),

    #[error("usb: {0}")]
    Usb(String),

    #[error("hid report {report_id:#04x}: {message}")]
    Hid { report_id: u8, message: String },

    #[error("no supported UPS driver detected")]
    NotDetected,

    #[error("unsupported on this platform: {0}")]
    UnsupportedPlatform(String),

    #[error("alert sink '{sink}': {message}")]
    Alert { sink: String, message: String },

    #[error("ipc: {0}")]
    Ipc(String),
}

impl Error {
    pub fn cfg(msg: impl Into<String>) -> Self {
        Error::Config(msg.into())
    }
    pub fn usb(msg: impl Into<String>) -> Self {
        Error::Usb(msg.into())
    }
}

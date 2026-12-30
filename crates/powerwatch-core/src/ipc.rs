//! Local IPC between `powerwatchd` and clients (`powerwatch` CLI, GUI).
//!
//! Transport: Unix domain socket at `$XDG_RUNTIME_DIR/powerwatch/d.sock`
//! (fallback `~/.cache/powerwatch/d.sock`). Wire format: one length-prefixed
//! JSON request per connection, one length-prefixed JSON response.
//!
//! Requests: `{"cmd":"status"}`, `{"cmd":"test_alert","message":"..."}`,
//! `{"cmd":"ping"}`. Responses carry `{"ok":bool,"data":...}` or
//! `{"ok":false,"error":"..."}`.

use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::io::{BufReader, BufWriter};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub version: String,
    pub uptime_secs: u64,
    pub polls: u64,
    pub last_poll_utc: Option<String>,
    pub state: String,
    pub telemetry: Option<serde_json::Value>,
    pub events_fired: u64,
    pub alerts_ok: u64,
    pub alerts_failed: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub cmd: String,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Response {
    pub fn ok(data: serde_json::Value) -> Self {
        Self {
            ok: true,
            data: Some(data),
            error: None,
        }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            data: None,
            error: Some(msg.into()),
        }
    }
}

/// Resolve the socket path (creates parent dir).
pub fn socket_path() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            dirs::cache_dir()
                .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
                .join("powerwatch")
        });
    base.join("d.sock")
}

/// Write a 4-byte little-endian length prefix + payload.
fn write_frame<W: Write>(w: &mut W, payload: &[u8]) -> std::io::Result<()> {
    w.write_all(&(payload.len() as u32).to_le_bytes())?;
    w.write_all(payload)?;
    w.flush()
}

/// Read one framed message.
fn read_frame<R: Read>(r: &mut R) -> std::io::Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > 16 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

/// Client side: connect, send request, read response.
#[cfg(unix)]
pub fn request(req: &Request) -> Result<Response> {
    let path = socket_path();
    let mut stream = std::os::unix::net::UnixStream::connect(&path).map_err(|e| {
        Error::Ipc(format!(
            "connect {}: {e} — is powerwatchd running?",
            path.display()
        ))
    })?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    let payload = serde_json::to_vec(req)?;
    write_frame(&mut stream, &payload)?;
    let mut reader = BufReader::new(stream.try_clone()?);
    let bytes = read_frame(&mut reader)?;
    Ok(serde_json::from_slice::<Response>(&bytes)?)
}

/// Non-unix platforms: IPC lands with the Windows phase (named pipes).
#[cfg(not(unix))]
pub fn request(_req: &Request) -> Result<Response> {
    Err(Error::UnsupportedPlatform(
        "daemon IPC (unix socket) unavailable on this platform yet".into(),
    ))
}

/// Server side: bind (replacing a stale socket) and serve one request at a
/// time. The daemon calls `handle_connection` in a loop.
#[cfg(unix)]
pub struct IpcServer {
    listener: std::os::unix::net::UnixListener,
    pub path: std::path::PathBuf,
}

#[cfg(unix)]
impl IpcServer {
    pub fn bind() -> Result<Self> {
        let path = socket_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // Remove stale socket from a previous crashed daemon.
        if path.exists() {
            // Probe: connect fails fast if nothing listens.
            match std::os::unix::net::UnixStream::connect(&path) {
                Ok(_) => {
                    return Err(Error::Ipc(format!(
                        "another daemon already owns {}",
                        path.display()
                    )))
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        let listener = std::os::unix::net::UnixListener::bind(&path)?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Self { listener, path })
    }

    /// Block until a connection arrives; parse + handle it; write response.
    pub fn handle_connection<F>(&self, handler: F) -> Result<()>
    where
        F: FnOnce(&Request) -> Response,
    {
        let (stream, _) = self.listener.accept()?;
        stream.set_read_timeout(Some(std::time::Duration::from_secs(5)))?;
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut writer = BufWriter::new(stream);

        let response = match read_frame(&mut reader) {
            Ok(bytes) => match serde_json::from_slice::<Request>(&bytes) {
                Ok(req) => handler(&req),
                Err(e) => Response::err(format!("bad request json: {e}")),
            },
            Err(e) => Response::err(format!("read: {e}")),
        };
        let payload = serde_json::to_vec(&response)?;
        write_frame(&mut writer, &payload)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut buf: Vec<u8> = Vec::new();
        write_frame(&mut buf, b"hello").unwrap();
        let mut cur = std::io::BufReader::new(&buf[..]);
        assert_eq!(read_frame(&mut cur).unwrap(), b"hello");
    }

    #[test]
    fn request_response_serialize() {
        let req = Request {
            cmd: "ping".into(),
            message: None,
        };
        let resp = Response::ok(serde_json::json!({"pong": true}));
        let bytes = serde_json::to_vec(&resp).unwrap();
        let back: Response = serde_json::from_slice(&bytes).unwrap();
        assert!(back.ok);
        let req_json = serde_json::to_string(&req).unwrap();
        let _: Request = serde_json::from_str(&req_json).unwrap();
    }
}

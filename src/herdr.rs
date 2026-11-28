//! A tiny client for Herdr's socket API: one JSON request per line, one JSON
//! reply per line.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

/// The server socket: HERDR_SOCKET_PATH (Herdr sets it for plugin commands),
/// else `herdr.sock` next to the config file.
pub fn socket_path() -> PathBuf {
    if let Some(p) = std::env::var_os("HERDR_SOCKET_PATH").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    crate::config::config_path()
        .parent()
        .map(|d| d.join("herdr.sock"))
        .unwrap_or_else(|| PathBuf::from("herdr.sock"))
}

pub fn connect(timeout: Option<Duration>) -> Result<UnixStream, String> {
    let path = socket_path();
    let s = UnixStream::connect(&path).map_err(|e| format!("connect {}: {e}", path.display()))?;
    s.set_read_timeout(timeout).ok();
    s.set_write_timeout(Some(Duration::from_secs(4))).ok();
    Ok(s)
}

pub fn send(stream: &mut UnixStream, id: &str, method: &str, params: Value) -> Result<(), String> {
    let mut line = json!({ "id": id, "method": method, "params": params }).to_string();
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("{method}: write: {e}"))
}

/// Call one method and return its `result`.
pub fn call(method: &str, params: Value) -> Result<Value, String> {
    let mut s = connect(Some(Duration::from_secs(4)))?;
    send(&mut s, "herdr-groups", method, params)?;
    let mut line = String::new();
    BufReader::new(&s)
        .read_line(&mut line)
        .map_err(|e| format!("{method}: read: {e}"))?;
    let reply: Value =
        serde_json::from_str(line.trim()).map_err(|e| format!("{method}: bad reply: {e}"))?;
    if let Some(err) = reply.get("error") {
        return Err(format!("{method}: {err}"));
    }
    Ok(reply.get("result").cloned().unwrap_or(Value::Null))
}

/// `call` for list methods: the array under `key`, empty if missing.
pub fn list(method: &str, key: &str) -> Result<Vec<Value>, String> {
    let r = call(method, json!({}))?;
    Ok(r.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

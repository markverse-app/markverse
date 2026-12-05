//! Cross-process single-instance coordination over loopback TCP.
//!
//! Ensures double-clicking a `.md` file or launching MarkVerse a second time
//! forwards the request to the running primary instance instead of spawning a
//! competing process that races on `session.json` and `appearance.conf`.
//!
//! Skipped in `--preview` / `MARKVERSE_EPHEMERAL=1` mode.

use serde::{Deserialize, Serialize};
use std::{
    collections::hash_map::RandomState,
    fs,
    hash::{BuildHasher, Hasher},
    io::{BufRead, BufReader, Write},
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_MESSAGE_BYTES: usize = 64 * 1024;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct InstanceMessage {
    pub token: String,
    pub new_window: bool,
    pub paths: Vec<String>,
}

fn port_file_path() -> Option<PathBuf> {
    crate::preferences::path().and_then(|p| p.parent().map(|dir| dir.join("instance.port")))
}

fn generate_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    let mut h1 = RandomState::new().build_hasher();
    h1.write_u128(nanos);
    h1.write_u32(pid);
    let mut h2 = RandomState::new().build_hasher();
    h2.write_u32(pid);
    h2.write_u128(nanos.rotate_left(37));
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

/// Attempt to forward CLI launch arguments to an already-running MarkVerse
/// instance. Returns `true` if the existing instance acknowledged the request.
pub(super) fn try_forward_to_existing(new_window: bool, paths: &[PathBuf]) -> bool {
    let Some(port_file) = port_file_path() else {
        return false;
    };
    let Ok(contents) = fs::read_to_string(&port_file) else {
        return false;
    };
    let mut lines = contents.lines();
    let Some(port) = lines.next().and_then(|s| s.trim().parse::<u16>().ok()) else {
        return false;
    };
    let Some(token) = lines.next().map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(200)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    let canonical_paths: Vec<String> = paths
        .iter()
        .map(|p| {
            let abs = if p.is_absolute() {
                p.clone()
            } else {
                std::env::current_dir()
                    .map(|cwd| cwd.join(p))
                    .unwrap_or_else(|_| p.clone())
            };
            abs.to_string_lossy().into_owned()
        })
        .collect();
    let msg = InstanceMessage {
        token: token.to_owned(),
        new_window,
        paths: canonical_paths,
    };
    let Ok(mut payload) = serde_json::to_string(&msg) else {
        return false;
    };
    payload.push('\n');
    if stream.write_all(payload.as_bytes()).is_err() {
        return false;
    }
    let mut ack = String::new();
    let mut reader = BufReader::new(stream);
    reader.read_line(&mut ack).is_ok() && ack.trim() == "OK"
}

/// Start a background loopback listener for this primary instance, write its
/// port + per-launch token to `instance.port`, and return a channel receiving
/// `(new_window, paths)` requests from secondary launches.
pub(super) fn start_listener() -> Option<std::sync::mpsc::Receiver<(bool, Vec<PathBuf>)>> {
    let port_file = port_file_path()?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let addr = listener.local_addr().ok()?;
    let token = generate_token();
    if let Some(parent) = port_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = format!("{}\n{token}\n", addr.port());
    fs::write(&port_file, payload).ok()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("markverse-single-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let mut limited = std::io::Read::take(&stream, MAX_MESSAGE_BYTES as u64);
                let mut line = String::new();
                if BufReader::new(&mut limited).read_line(&mut line).is_err() {
                    continue;
                }
                let Ok(msg) = serde_json::from_str::<InstanceMessage>(line.trim()) else {
                    continue;
                };
                if msg.token != token {
                    continue;
                }
                let mut reply = stream;
                let _ = reply.write_all(b"OK\n");
                let paths = msg.paths.into_iter().map(PathBuf::from).collect();
                if tx.send((msg.new_window, paths)).is_err() {
                    break;
                }
            }
        })
        .ok()?;
    Some(rx)
}

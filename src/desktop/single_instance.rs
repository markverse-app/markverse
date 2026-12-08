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
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_MESSAGE_BYTES: usize = 64 * 1024;
const LOCK_STALE_AFTER: Duration = Duration::from_secs(10);
const LOCK_RETRY_ATTEMPTS: usize = 30;
const LOCK_RETRY_DELAY: Duration = Duration::from_millis(50);

#[derive(Debug, Serialize, Deserialize)]
struct InstanceMessage {
    token: String,
    new_window: bool,
    paths: Vec<String>,
}

/// Cleanup token that removes `instance.port` on graceful exit if it still
/// belongs to this primary instance.
pub(super) struct PortFileCleanup {
    port_file: PathBuf,
    expected_payload: String,
    cleaned: AtomicBool,
}

impl PortFileCleanup {
    pub(super) fn remove_if_owned(&self) {
        if self.cleaned.swap(true, Ordering::AcqRel) {
            return;
        }
        if fs::read_to_string(&self.port_file).is_ok_and(|cur| cur == self.expected_payload) {
            let _ = fs::remove_file(&self.port_file);
        }
    }
}

impl Drop for PortFileCleanup {
    fn drop(&mut self) {
        self.remove_if_owned();
    }
}

pub(super) struct InstanceGuard {
    pub rx: mpsc::Receiver<(bool, Vec<PathBuf>)>,
    pub cleanup: Arc<PortFileCleanup>,
}

pub(super) enum Election {
    /// Forwarded arguments to an already-running primary instance; exit now.
    Forwarded,
    /// Elected as the primary instance with an active listener and cleanup guard.
    Primary(InstanceGuard),
    /// Coordination unavailable (e.g. missing config dir); continue standalone.
    Standalone,
}

struct LockFileGuard {
    path: PathBuf,
}

impl Drop for LockFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn state_dir_path() -> Option<PathBuf> {
    crate::preferences::path().and_then(|p| p.parent().map(Path::to_path_buf))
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

fn is_lock_stale(lock_file: &Path, stale_after: Duration) -> bool {
    fs::metadata(lock_file)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|mtime| SystemTime::now().duration_since(mtime).ok())
        .is_some_and(|age| age >= stale_after)
}

fn create_lock_file(lock_file: &Path) -> std::io::Result<()> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(lock_file)?;
    let _ = writeln!(f, "{}", std::process::id());
    Ok(())
}

fn acquire_election_lock(
    lock_file: &Path,
    stale_after: Duration,
    max_attempts: usize,
) -> Option<LockFileGuard> {
    for attempt in 0..max_attempts {
        match create_lock_file(lock_file) {
            Ok(()) => {
                return Some(LockFileGuard {
                    path: lock_file.to_path_buf(),
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                if is_lock_stale(lock_file, stale_after) {
                    let _ = fs::remove_file(lock_file);
                    continue;
                }
                if attempt + 1 < max_attempts {
                    std::thread::sleep(LOCK_RETRY_DELAY);
                }
            }
            Err(_) => return None,
        }
    }
    None
}

fn try_forward_to_port_file(port_file: &Path, new_window: bool, paths: &[PathBuf]) -> bool {
    let Ok(contents) = fs::read_to_string(port_file) else {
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

fn start_listener_at(port_file: PathBuf) -> Option<InstanceGuard> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    let addr = listener.local_addr().ok()?;
    let token = generate_token();
    if let Some(parent) = port_file.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let payload = format!("{}\n{token}\n", addr.port());
    write_private_port_file(&port_file, &payload).ok()?;
    let (tx, rx) = mpsc::channel();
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
    let cleanup = Arc::new(PortFileCleanup {
        port_file,
        expected_payload: payload,
        cleaned: AtomicBool::new(false),
    });
    Some(InstanceGuard { rx, cleanup })
}

fn elect_or_forward_in_dir(dir: &Path, new_window: bool, paths: &[PathBuf]) -> Election {
    if fs::create_dir_all(dir).is_err() {
        return Election::Standalone;
    }
    let port_file = dir.join("instance.port");
    let lock_file = dir.join("instance.lock");
    let lock = acquire_election_lock(&lock_file, LOCK_STALE_AFTER, LOCK_RETRY_ATTEMPTS);

    if try_forward_to_port_file(&port_file, new_window, paths) {
        return Election::Forwarded;
    }
    if lock.is_none() {
        return Election::Standalone;
    }
    match start_listener_at(port_file) {
        Some(guard) => Election::Primary(guard),
        None => Election::Standalone,
    }
}

/// Atomically either forward CLI launch arguments to an already-running
/// MarkVerse instance or elect this process as the primary instance and start
/// its loopback IPC listener immediately (eliminating simultaneous multi-file
/// launch races).
pub(super) fn elect_or_forward(new_window: bool, paths: &[PathBuf]) -> Election {
    let Some(dir) = state_dir_path() else {
        return Election::Standalone;
    };
    elect_or_forward_in_dir(&dir, new_window, paths)
}

fn write_private_port_file(path: &Path, payload: &str) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(payload.as_bytes())
    }
    #[cfg(not(unix))]
    {
        fs::write(path, payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    fn unique_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "markverse-single-instance-{tag}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create test dir");
        dir
    }

    #[test]
    fn election_forwards_second_caller_and_cleans_port_file_on_drop() {
        let dir = unique_test_dir("forward");
        let guard = match elect_or_forward_in_dir(&dir, false, &[]) {
            Election::Primary(guard) => guard,
            Election::Forwarded => panic!("expected primary election, got Forwarded"),
            Election::Standalone => panic!("expected primary election, got Standalone"),
        };
        assert!(dir.join("instance.port").is_file());
        assert!(!dir.join("instance.lock").exists());

        let forwarded = elect_or_forward_in_dir(&dir, true, &[PathBuf::from("notes.md")]);
        assert!(matches!(forwarded, Election::Forwarded));

        let (new_window, paths) = guard
            .rx
            .recv_timeout(Duration::from_secs(2))
            .expect("primary should receive forwarded request");
        assert!(new_window);
        assert_eq!(paths.len(), 1);
        assert_eq!(
            paths[0].file_name().and_then(|n| n.to_str()),
            Some("notes.md")
        );

        drop(guard);
        assert!(
            !dir.join("instance.port").exists(),
            "instance.port should be removed when primary guard drops"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_elections_elect_single_primary_and_forward_others() {
        let dir = unique_test_dir("concurrent");
        let workers = 6usize;
        let barrier = Arc::new(Barrier::new(workers));
        let mut handles = Vec::with_capacity(workers);
        for i in 0..workers {
            let dir = dir.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                elect_or_forward_in_dir(&dir, false, &[PathBuf::from(format!("doc-{i}.md"))])
            }));
        }

        let mut primary: Option<InstanceGuard> = None;
        let mut forwarded_count = 0usize;
        for h in handles {
            match h.join().expect("worker panicked") {
                Election::Primary(guard) => {
                    assert!(primary.is_none(), "more than one primary elected");
                    primary = Some(guard);
                }
                Election::Forwarded => forwarded_count += 1,
                Election::Standalone => panic!("unexpected Standalone election"),
            }
        }
        let guard = primary.expect("one primary must be elected");
        assert_eq!(forwarded_count, workers - 1);

        let mut received = 0usize;
        for _ in 0..forwarded_count {
            let (new_win, paths) = guard
                .rx
                .recv_timeout(Duration::from_secs(2))
                .expect("expected forwarded file");
            assert!(!new_win);
            assert_eq!(paths.len(), 1);
            received += 1;
        }
        assert_eq!(received, workers - 1);

        drop(guard);
        assert!(!dir.join("instance.port").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_lock_file_is_recovered_automatically() {
        let dir = unique_test_dir("stale");
        let lock_file = dir.join("instance.lock");
        fs::write(&lock_file, "999999\n").expect("seed stale lock");

        let guard = acquire_election_lock(&lock_file, Duration::ZERO, 4)
            .expect("stale lock should be recovered");
        assert!(lock_file.is_file());
        drop(guard);
        assert!(!lock_file.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}

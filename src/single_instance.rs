use std::fs::{File, OpenOptions, TryLockError};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use interprocess::local_socket::{ListenerOptions, Name, Stream, prelude::*};
use serde::{Deserialize, Serialize};

use crate::desktop::{DataDir, fnv1a_64_hex};
use crate::wake_channel;

pub const APP_ID: &str = "com.chotamatter.desktop";
const LOCK_FILE_NAME: &str = "instance.lock";
const CONNECT_RETRY_TIMEOUT: Duration = Duration::from_secs(2);
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(unix)]
const SOCKET_FILE_NAME: &str = "instance.sock";
/// Conservative Unix `sun_path` limit accounting for NUL terminator and BSD/macOS 104-byte cap.
#[cfg(unix)]
const MAX_UNIX_SOCKET_PATH_BYTES: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstanceMessage {
    Activate,
    OpenDeepLink(String),
}

pub enum AcquireOutcome {
    Primary {
        guard: SingleInstanceGuard,
        rx: wake_channel::Receiver<InstanceMessage>,
    },
    SecondaryNotified,
}

#[derive(Debug, Clone)]
enum IpcEndpoint {
    #[cfg(unix)]
    UnixPath(PathBuf),
    #[cfg(windows)]
    NamedPipe(String),
}

impl IpcEndpoint {
    fn to_socket_name(&self) -> Result<Name<'_>, String> {
        match self {
            #[cfg(unix)]
            IpcEndpoint::UnixPath(path) => path
                .as_path()
                .to_fs_name::<interprocess::local_socket::GenericFilePath>()
                .map_err(|err| format!("invalid unix socket path {}: {err}", path.display())),
            #[cfg(windows)]
            IpcEndpoint::NamedPipe(pipe) => pipe
                .as_str()
                .to_ns_name::<interprocess::local_socket::GenericNamespaced>()
                .map_err(|err| format!("invalid named pipe {pipe}: {err}")),
        }
    }

    fn socket_path(&self) -> Option<&Path> {
        match self {
            #[cfg(unix)]
            IpcEndpoint::UnixPath(path) => Some(path.as_path()),
            #[cfg(windows)]
            IpcEndpoint::NamedPipe(_) => None,
        }
    }
}

pub struct SingleInstanceGuard {
    endpoint: IpcEndpoint,
    shutdown: Arc<AtomicBool>,
    listener_thread: Option<JoinHandle<()>>,
    // Dropped after listener joins and socket is removed so the OS lock guards cleanup.
    _lock_file: File,
}

impl SingleInstanceGuard {
    #[cfg(test)]
    pub fn socket_path(&self) -> Option<&Path> {
        self.endpoint.socket_path()
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        if let Ok(name) = self.endpoint.to_socket_name() {
            let _ = Stream::connect(name);
        }
        if let Some(handle) = self.listener_thread.take() {
            let _ = handle.join();
        }
        #[cfg(unix)]
        if let Some(path) = self.endpoint.socket_path() {
            let _ = remove_stale_socket_file(path);
        }
    }
}

pub fn message_for_deep_link(deep_link: Option<&str>) -> InstanceMessage {
    match deep_link {
        Some(url) if !url.is_empty() => InstanceMessage::OpenDeepLink(url.to_string()),
        _ => InstanceMessage::Activate,
    }
}

fn data_dir_hash(data_dir: &DataDir) -> String {
    data_dir
        .profile_hash()
        .map(str::to_owned)
        .unwrap_or_else(|| fnv1a_64_hex(data_dir.path().as_os_str().as_encoded_bytes()))
}

#[cfg(unix)]
fn resolve_unix_socket_path(data_dir: &DataDir) -> PathBuf {
    let direct = data_dir.path().join(SOCKET_FILE_NAME);
    if direct.as_os_str().as_encoded_bytes().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return direct;
    }

    let hash = data_dir_hash(data_dir);
    let temp_candidate = std::env::temp_dir().join(format!("chotamatter-{hash}.sock"));
    if temp_candidate.as_os_str().as_encoded_bytes().len() <= MAX_UNIX_SOCKET_PATH_BYTES {
        return temp_candidate;
    }

    PathBuf::from(format!("/tmp/cm-{hash}.sock"))
}

fn resolve_endpoint(data_dir: &DataDir) -> IpcEndpoint {
    #[cfg(unix)]
    {
        IpcEndpoint::UnixPath(resolve_unix_socket_path(data_dir))
    }
    #[cfg(windows)]
    {
        IpcEndpoint::NamedPipe(format!("chotamatter-{}.pipe", data_dir_hash(data_dir)))
    }
}

#[cfg(unix)]
fn remove_stale_socket_file(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!(
            "failed to remove stale socket {}: {err}",
            path.display()
        )),
    }
}

#[cfg(unix)]
fn restrict_socket_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
}

fn send_to_primary(endpoint: &IpcEndpoint, message: &InstanceMessage) -> Result<(), String> {
    let mut payload = serde_json::to_vec(message)
        .map_err(|err| format!("failed to serialize instance message: {err}"))?;
    payload.push(b'\n');

    let deadline = Instant::now() + CONNECT_RETRY_TIMEOUT;
    loop {
        let name = endpoint.to_socket_name()?;
        match Stream::connect(name) {
            Ok(mut stream) => {
                stream
                    .write_all(&payload)
                    .map_err(|err| format!("failed to send instance message: {err}"))?;
                stream
                    .flush()
                    .map_err(|err| format!("failed to flush instance message: {err}"))?;
                return Ok(());
            }
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                thread::sleep(CONNECT_RETRY_INTERVAL);
            }
            Err(err) => {
                return Err(format!("failed to connect to primary instance IPC: {err}"));
            }
        }
    }
}

pub fn acquire(data_dir: &DataDir, message: InstanceMessage) -> Result<AcquireOutcome, String> {
    std::fs::create_dir_all(data_dir.path()).map_err(|err| {
        format!(
            "failed to create data directory {}: {err}",
            data_dir.path().display()
        )
    })?;

    let lock_path = data_dir.path().join(LOCK_FILE_NAME);
    let lock_file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|err| format!("failed to open lock file {}: {err}", lock_path.display()))?;

    match lock_file.try_lock() {
        Ok(()) => {
            let endpoint = resolve_endpoint(data_dir);
            #[cfg(unix)]
            if let Some(path) = endpoint.socket_path() {
                remove_stale_socket_file(path)?;
            }

            let name = endpoint.to_socket_name()?;
            let listener = ListenerOptions::new()
                .name(name)
                .reclaim_name(true)
                .create_sync()
                .map_err(|err| format!("failed to bind local IPC listener: {err}"))?;

            #[cfg(unix)]
            if let Some(path) = endpoint.socket_path() {
                restrict_socket_permissions(path);
            }

            let (tx, rx) = wake_channel::channel::<InstanceMessage>();
            let shutdown = Arc::new(AtomicBool::new(false));
            let thread_shutdown = Arc::clone(&shutdown);
            let listener_thread = thread::Builder::new()
                .name("chotamatter-ipc-listener".to_string())
                .spawn(move || {
                    for conn in listener.incoming() {
                        if thread_shutdown.load(Ordering::Acquire) {
                            break;
                        }
                        let stream = match conn {
                            Ok(stream) => stream,
                            Err(_) => {
                                if thread_shutdown.load(Ordering::Acquire) {
                                    break;
                                }
                                continue;
                            }
                        };
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).is_ok() {
                            if thread_shutdown.load(Ordering::Acquire) {
                                break;
                            }
                            let trimmed = line.trim();
                            if trimmed.is_empty() {
                                continue;
                            }
                            if let Ok(msg) = serde_json::from_str::<InstanceMessage>(trimmed) {
                                let _ = tx.send(msg);
                            }
                        }
                    }
                })
                .map_err(|err| format!("failed to spawn IPC listener thread: {err}"))?;

            Ok(AcquireOutcome::Primary {
                guard: SingleInstanceGuard {
                    endpoint,
                    shutdown,
                    listener_thread: Some(listener_thread),
                    _lock_file: lock_file,
                },
                rx,
            })
        }
        Err(TryLockError::WouldBlock) => {
            let endpoint = resolve_endpoint(data_dir);
            send_to_primary(&endpoint, &message)?;
            Ok(AcquireOutcome::SecondaryNotified)
        }
        Err(TryLockError::Error(err)) => Err(format!(
            "failed to acquire lock {}: {err}",
            lock_path.display()
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_data_dir(label: &str) -> DataDir {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("cm-si-{label}-{}-{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        DataDir::from_custom(dir)
    }

    #[test]
    fn primary_acquires_lock_and_cleans_up_socket_on_drop() {
        let data_dir = temp_data_dir("primary");
        let outcome = acquire(&data_dir, InstanceMessage::Activate).expect("acquire primary");
        let (guard, _rx) = match outcome {
            AcquireOutcome::Primary { guard, rx } => (guard, rx),
            AcquireOutcome::SecondaryNotified => panic!("expected primary"),
        };

        assert!(data_dir.path().join("instance.lock").exists());
        #[cfg(unix)]
        let sock_path = guard.socket_path().expect("unix socket path").to_path_buf();
        #[cfg(unix)]
        assert!(
            sock_path.exists(),
            "socket file should exist while primary is alive"
        );

        drop(guard);

        #[cfg(unix)]
        assert!(
            !sock_path.exists(),
            "socket file should be removed when primary guard drops"
        );
        let _ = std::fs::remove_dir_all(data_dir.path());
    }

    #[test]
    fn secondary_forwards_activate_and_deep_link_to_primary() {
        use std::time::Duration;

        let data_dir = temp_data_dir("secondary");
        let (guard, rx) = match acquire(&data_dir, InstanceMessage::Activate).expect("primary") {
            AcquireOutcome::Primary { guard, rx } => (guard, rx),
            AcquireOutcome::SecondaryNotified => panic!("expected primary"),
        };

        let second = acquire(&data_dir, InstanceMessage::Activate).expect("secondary activate");
        assert!(matches!(second, AcquireOutcome::SecondaryNotified));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::Activate)
        );

        let url = "mattermost://acme/channels/town-square";
        let third =
            acquire(&data_dir, message_for_deep_link(Some(url))).expect("secondary deep link");
        assert!(matches!(third, AcquireOutcome::SecondaryNotified));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::OpenDeepLink(url.to_string()))
        );

        drop(guard);
        let _ = std::fs::remove_dir_all(data_dir.path());
    }

    #[test]
    fn distinct_data_dirs_acquire_concurrently_without_interfering() {
        let dir_a = temp_data_dir("iso-a");
        let dir_b = temp_data_dir("iso-b");

        let (guard_a, rx_a) = match acquire(&dir_a, InstanceMessage::Activate).expect("primary A") {
            AcquireOutcome::Primary { guard, rx } => (guard, rx),
            AcquireOutcome::SecondaryNotified => panic!("expected primary A"),
        };
        let (guard_b, rx_b) = match acquire(&dir_b, InstanceMessage::Activate).expect("primary B") {
            AcquireOutcome::Primary { guard, rx } => (guard, rx),
            AcquireOutcome::SecondaryNotified => panic!("expected primary B"),
        };

        let url_a = "mattermost://a/channels/one";
        let url_b = "mattermost://b/channels/two";
        assert!(matches!(
            acquire(&dir_a, InstanceMessage::OpenDeepLink(url_a.to_string())).expect("secondary A"),
            AcquireOutcome::SecondaryNotified
        ));
        assert!(matches!(
            acquire(&dir_b, InstanceMessage::OpenDeepLink(url_b.to_string())).expect("secondary B"),
            AcquireOutcome::SecondaryNotified
        ));

        assert_eq!(
            rx_a.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::OpenDeepLink(url_a.to_string()))
        );
        assert_eq!(
            rx_b.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::OpenDeepLink(url_b.to_string()))
        );

        drop(guard_a);
        drop(guard_b);
        let _ = std::fs::remove_dir_all(dir_a.path());
        let _ = std::fs::remove_dir_all(dir_b.path());
    }

    #[test]
    fn stale_socket_file_is_recovered_after_primary_drop_or_crash() {
        let data_dir = temp_data_dir("stale");
        let (guard_1, _rx_1) = match acquire(&data_dir, InstanceMessage::Activate).expect("first") {
            AcquireOutcome::Primary { guard, rx } => (guard, rx),
            AcquireOutcome::SecondaryNotified => panic!("expected first primary"),
        };
        #[cfg(unix)]
        let sock_path = guard_1
            .socket_path()
            .expect("unix socket path")
            .to_path_buf();
        drop(guard_1);

        // Simulate a crashed primary that left behind a stale socket file on disk.
        #[cfg(unix)]
        {
            std::fs::write(&sock_path, b"stale").expect("write stale socket placeholder");
            assert!(sock_path.exists());
        }

        let (guard_2, rx_2) =
            match acquire(&data_dir, InstanceMessage::Activate).expect("reacquire after stale") {
                AcquireOutcome::Primary { guard, rx } => (guard, rx),
                AcquireOutcome::SecondaryNotified => panic!("expected recovered primary"),
            };

        assert!(matches!(
            acquire(&data_dir, InstanceMessage::Activate).expect("notify recovered primary"),
            AcquireOutcome::SecondaryNotified
        ));
        assert_eq!(
            rx_2.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::Activate)
        );

        drop(guard_2);
        let _ = std::fs::remove_dir_all(data_dir.path());
    }

    #[cfg(unix)]
    #[test]
    fn long_unix_data_dir_falls_back_to_short_hashed_socket_path() {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("cm-si-long-{}-{seq}", std::process::id()));
        let deep = base
            .join("a_very_long_directory_segment_for_unix_sun_path_limit")
            .join("another_very_long_directory_segment_exceeding_104_bytes");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&deep).expect("create deep temp dir");
        let data_dir = DataDir::from_custom(&deep);

        let direct_len = data_dir
            .path()
            .join(SOCKET_FILE_NAME)
            .as_os_str()
            .as_encoded_bytes()
            .len();
        assert!(
            direct_len > MAX_UNIX_SOCKET_PATH_BYTES,
            "test path should exceed unix socket limit (got {direct_len})"
        );

        let (guard, rx) =
            match acquire(&data_dir, InstanceMessage::Activate).expect("acquire deep primary") {
                AcquireOutcome::Primary { guard, rx } => (guard, rx),
                AcquireOutcome::SecondaryNotified => panic!("expected primary"),
            };
        let sock_path = guard.socket_path().expect("socket path").to_path_buf();
        assert!(sock_path.as_os_str().as_encoded_bytes().len() <= MAX_UNIX_SOCKET_PATH_BYTES);
        assert!(sock_path.exists());

        assert!(matches!(
            acquire(
                &data_dir,
                InstanceMessage::OpenDeepLink("mattermost://deep/path".to_string())
            )
            .expect("secondary deep"),
            AcquireOutcome::SecondaryNotified
        ));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)),
            Ok(InstanceMessage::OpenDeepLink(
                "mattermost://deep/path".to_string()
            ))
        );

        drop(guard);
        assert!(!sock_path.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
